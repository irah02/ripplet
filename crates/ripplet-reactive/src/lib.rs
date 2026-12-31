//! # ripplet-reactive
//!
//! The fine-grained reactive core behind Ripplet, modelled on SolidJS:
//!
//! | Solid                | ripplet-reactive               |
//! |----------------------|-----------------------------|
//! | `createSignal`       | [`signal`] / [`create_signal`] |
//! | `createMemo`         | [`memo`] / [`derived`]      |
//! | `createEffect`       | [`effect`] / [`watch`]      |
//! | `createRoot`         | [`Root::new`]               |
//! | `onCleanup`          | [`on_cleanup`]              |
//! | `batch` / `untrack`  | [`batch`] / [`untrack`]     |
//! | context API          | [`provide_context`] / [`use_context`] |
//!
//! Everything is single-threaded (one runtime per thread), which matches
//! GPUI, where all UI state lives on the main thread. Signals, memos and scopes
//! are not `Send`, so using one on another thread doesn't compile. Send the
//! value there instead, and set the signal back on the UI thread:
//!
//! ```compile_fail,E0277
//! let count = ripplet_reactive::signal(0);
//! std::thread::spawn(move || count.set(1));
//! ```
//!
//! ```
//! # use ripplet_reactive::signal;
//! let count = signal(1);
//! let value = count.get_untracked();
//! let doubled = std::thread::spawn(move || value * 2).join().unwrap();
//! count.set(doubled);
//! ```
//!
//! The same goes for memos and scopes:
//!
//! ```compile_fail,E0277
//! let (_scope, twice) = ripplet_reactive::Root::new(|| ripplet_reactive::derived(|| 2));
//! std::thread::spawn(move || twice.get());
//! ```
//!
//! ```compile_fail,E0277
//! let (scope, _) = ripplet_reactive::Root::new(|| ());
//! std::thread::spawn(move || drop(scope));
//! ```
//!
//! ```
//! use std::cell::RefCell;
//! use std::rc::Rc;
//! use ripplet_reactive::{Root, batch, derived, effect, signal};
//!
//! let log = Rc::new(RefCell::new(Vec::new()));
//! let (_root, count) = Root::new(|| {
//!     let count = signal(1);
//!     // A memo recomputes only when a signal it read changes...
//!     let double = derived(move || count.get() * 2);
//!     // ...and an effect re-runs when a value it read changes.
//!     let log = log.clone();
//!     effect(move || log.borrow_mut().push(double.get()));
//!     count
//! });
//! count.set(2);
//! batch(|| {
//!     count.set(3);
//!     count.set(4); // one re-run for the whole batch
//! });
//! assert_eq!(*log.borrow(), [2, 4, 8]);
//! // Dropping the root disposes everything created inside it.
//! ```

#![warn(missing_docs)]
pub mod collections;
mod runtime;

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::fmt;
use std::marker::PhantomData;
use std::rc::Rc;

pub use collections::{SignalMap, signal_map};
pub use runtime::NodeId;
#[cfg(debug_assertions)]
pub use runtime::take_warnings;
use runtime::{Kind, try_with_runtime, with_runtime};

// ===========================================================================
// Signal
// ===========================================================================

/// A reactive, mutable value. `Copy`, so it can be moved into any number of
/// closures (event handlers, effects, child components) without cloning.
pub struct Signal<T> {
    id: NodeId,
    _ty: PhantomData<fn() -> T>,
}

impl<T> Clone for Signal<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Signal<T> {}
impl<T> PartialEq for Signal<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl<T> fmt::Debug for Signal<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Signal({:?})", self.id)
    }
}

/// Creates a signal owned by the current scope (component, effect, root...).
#[track_caller]
pub fn signal<T: 'static>(value: T) -> Signal<T> {
    let value: Box<dyn Any> = Box::new(value);
    let debug = runtime::Debug::of::<T>();
    let id = with_runtime(|rt| rt.create(Kind::Signal, Some(Rc::new(RefCell::new(value))), false, debug));
    Signal { id, _ty: PhantomData }
}

/// A signal as two halves, one to read and one to write:
/// `let (count, set_count) = create_signal(0);`
///
/// Use it to hand out only one of them. Otherwise take [`signal`], which does
/// both. The name is the one Solid and Leptos have.
#[track_caller]
pub fn create_signal<T: 'static>(value: T) -> (ReadSignal<T>, WriteSignal<T>) {
    signal(value).split()
}

impl<T: 'static> Signal<T> {
    /// Reads the value by reference and subscribes the current observer.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        with_runtime(|rt| rt.track(self.id));
        self.with_untracked(f)
    }

    /// Reads the value by reference without subscribing.
    pub fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let value = with_runtime(|rt| rt.value(self.id));
        let value = value.borrow();
        f(value.downcast_ref::<T>().expect("ripplet: signal type mismatch"))
    }

    /// Replaces the value and notifies subscribers, even if it is equal to
    /// the old one. For types that aren't `PartialEq`, and for the rare write
    /// meant to re-run readers with an unchanged value. Prefer [`Signal::set`],
    /// which skips equal values: an effect that writes a signal it reads, with
    /// an unchanged value, re-runs itself forever with `set_always`.
    #[track_caller]
    pub fn set_always(&self, value: T) {
        self.replace(value, |_, _| true, std::panic::Location::caller());
    }

    /// Mutates the value in place and notifies subscribers.
    /// Writing to a disposed signal is a silent no-op (like a late async reply).
    #[track_caller]
    pub fn update(&self, f: impl FnOnce(&mut T)) {
        self.update_if(|v| {
            f(v);
            true
        });
    }

    /// Mutates in place; notifies only if `f` returns `true`.
    #[track_caller]
    pub fn update_if(&self, f: impl FnOnce(&mut T) -> bool) {
        let caller = std::panic::Location::caller();
        let Some(value) = with_runtime(|rt| rt.try_value(self.id)) else { return };
        let changed = f(self.write(&value).downcast_mut::<T>().expect("ripplet: signal type mismatch"));
        if changed {
            self.changed(caller);
        }
    }

    fn write<'a>(&self, value: &'a RefCell<Box<dyn Any>>) -> std::cell::RefMut<'a, Box<dyn Any>> {
        value.try_borrow_mut().unwrap_or_else(|_| {
            let made = with_runtime(|rt| rt.trace_node(self.id)).and_then(|n| n.location);
            let made = made.map_or_else(String::new, |at| format!(" (made at {at})"));
            panic!(
                "ripplet: wrote a signal{made} inside its own `with` or `update` closure. Write it after \
                 the closure has returned"
            )
        })
    }

    /// Stores `new` and notifies if `changed(old, new)`. Nothing is borrowed
    /// mutably while the caller's `==` runs, nor while the old value is
    /// dropped: either may read this signal.
    fn replace(
        &self,
        new: T,
        changed: impl FnOnce(&T, &T) -> bool,
        caller: &'static std::panic::Location<'static>,
    ) {
        let Some(value) = with_runtime(|rt| rt.try_value(self.id)) else { return };
        let mismatch = "ripplet: signal type mismatch";
        let changed =
            value.try_borrow().map_or(true, |old| changed(old.downcast_ref::<T>().expect(mismatch), &new));
        let old = std::mem::replace(self.write(&value).downcast_mut::<T>().expect(mismatch), new);
        drop(old);
        if changed {
            self.changed(caller);
        }
    }

    fn changed(&self, caller: &'static std::panic::Location<'static>) {
        with_runtime(|rt| {
            #[cfg(debug_assertions)]
            rt.check_write_during_render(self.id, caller);
            rt.notify(self.id, caller)
        });
    }

    /// Subscribes without reading (useful to re-run on any change).
    pub fn track(&self) {
        with_runtime(|rt| rt.track(self.id));
    }

    /// This signal's node id: the same for every copy of the handle.
    pub fn node_id(&self) -> NodeId {
        self.id
    }

    /// `true` until the owning scope is disposed.
    pub fn is_alive(&self) -> bool {
        with_runtime(|rt| rt.is_alive(self.id))
    }

    /// Read-only view of this signal, for handing to code that must not write it.
    pub fn read_only(&self) -> ReadSignal<T> {
        ReadSignal(*self)
    }

    /// Write-only view of this signal, for handing to code that must not read it.
    pub fn write_only(&self) -> WriteSignal<T> {
        WriteSignal(*self)
    }

    /// Splits the signal into its read and write halves (Solid's `createSignal` shape).
    pub fn split(self) -> (ReadSignal<T>, WriteSignal<T>) {
        (self.read_only(), self.write_only())
    }
}

impl<T: Clone + 'static> Signal<T> {
    /// Clones the current value and subscribes the current observer.
    pub fn get(&self) -> T {
        self.with(T::clone)
    }

    /// Clones the current value without subscribing the current observer.
    pub fn get_untracked(&self) -> T {
        self.with_untracked(T::clone)
    }
}

impl<T: PartialEq + 'static> Signal<T> {
    /// Replaces the value and notifies subscribers, unless it is equal to the
    /// old one (`==`): then the new value is still stored but nothing is
    /// notified, as in Solid. Setting what is already there never re-runs
    /// anything, so an effect may write a signal it reads without re-triggering
    /// itself. For types that aren't `PartialEq`, use [`Signal::set_always`]
    /// or [`Signal::update`].
    #[track_caller]
    pub fn set(&self, value: T) {
        // Stored either way, so a hand-written `==` that ignores some fields
        // never leaves stale data behind.
        self.replace(value, |old, new| old != new, std::panic::Location::caller());
    }
}

/// The read half of a split signal.
pub struct ReadSignal<T>(Signal<T>);
impl<T> Clone for ReadSignal<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for ReadSignal<T> {}

impl<T: 'static> ReadSignal<T> {
    /// Reads the value by reference and subscribes the current observer.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.0.with(f)
    }
    /// Reads the value by reference without subscribing.
    pub fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.0.with_untracked(f)
    }
}
impl<T: Clone + 'static> ReadSignal<T> {
    /// Clones the current value and subscribes the current observer.
    pub fn get(&self) -> T {
        self.0.get()
    }
    /// Clones the current value without subscribing.
    pub fn get_untracked(&self) -> T {
        self.0.get_untracked()
    }
}

/// The write half of a split signal.
pub struct WriteSignal<T>(Signal<T>);
impl<T> Clone for WriteSignal<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for WriteSignal<T> {}

impl<T: PartialEq + 'static> WriteSignal<T> {
    #[track_caller]
    /// Replaces the value and notifies readers, unless it is equal to the old
    /// one. See [`Signal::set`].
    pub fn set(&self, value: T) {
        self.0.set(value)
    }
}

impl<T: 'static> WriteSignal<T> {
    #[track_caller]
    /// Replaces the value and notifies readers even if it is unchanged. See
    /// [`Signal::set_always`].
    pub fn set_always(&self, value: T) {
        self.0.set_always(value)
    }
    #[track_caller]
    /// Changes the value in place and notifies readers.
    pub fn update(&self, f: impl FnOnce(&mut T)) {
        self.0.update(f)
    }
}

// ===========================================================================
// Memo
// ===========================================================================

/// A cached derived value. Recomputes lazily, and only notifies dependents
/// when the new value is `!=` the old one.
pub struct Memo<T> {
    id: NodeId,
    _ty: PhantomData<fn() -> T>,
}
impl<T> Clone for Memo<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Memo<T> {}

/// Like [`derived`], and `f` is also given the value it returned last time
/// (`None` at first): to count up, or to keep what hasn't changed. Take
/// `derived` if you don't need that.
///
/// ```
/// # use ripplet_reactive::*;
/// # let _root = Root::new(|| {
/// let level = signal(3);
/// let highest = memo(move |last: Option<&i32>| level.get().max(*last.unwrap_or(&0)));
/// assert_eq!(highest.get(), 3);
/// level.set(1);
/// assert_eq!(highest.get(), 3);
/// # });
/// ```
#[track_caller]
pub fn memo<T: PartialEq + 'static>(f: impl Fn(Option<&T>) -> T + 'static) -> Memo<T> {
    let made = std::panic::Location::caller();
    let recompute: runtime::Recompute = Rc::new(move |cell: &RefCell<Box<dyn Any>>| {
        let mismatch = "ripplet: memo type mismatch";
        let (next, changed) = {
            let slot = cell.borrow();
            let previous = slot.downcast_ref::<Option<T>>().expect(mismatch).as_ref();
            let next = f(previous);
            let changed = previous != Some(&next);
            (next, changed)
        };
        let mut slot = cell.try_borrow_mut().unwrap_or_else(|_| {
            panic!(
                "ripplet: wrote a signal that the memo made at {made} reads, inside that memo's own `with` \
                 closure. Write it after the closure has returned"
            )
        });
        let old = slot.downcast_mut::<Option<T>>().expect(mismatch).replace(next);
        drop(slot);
        drop(old);
        changed
    });
    let initial: Box<dyn Any> = Box::new(None::<T>);
    let debug = runtime::Debug::of::<T>();
    let id = with_runtime(|rt| {
        rt.create(Kind::Memo(recompute), Some(Rc::new(RefCell::new(initial))), false, debug)
    });
    Memo { id, _ty: PhantomData }
}

/// A value worked out from signals: cached, and worked out again only when one
/// that it read has changed. [`memo`] is the same with the previous value.
#[track_caller]
pub fn derived<T: PartialEq + 'static>(f: impl Fn() -> T + 'static) -> Memo<T> {
    memo(move |_| f())
}

impl<T: 'static> Memo<T> {
    /// Reads the memo's value by reference, recomputing it first if a source
    /// changed, and subscribes the current observer.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        with_runtime(|rt| rt.track(self.id));
        self.with_untracked(f)
    }

    /// Reads the memo's value by reference (recomputing if needed) without subscribing.
    pub fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let value = with_runtime(|rt| {
            rt.update_if_necessary(self.id);
            rt.value(self.id)
        });
        let value = value.borrow();
        let value = value.downcast_ref::<Option<T>>().expect("ripplet: memo type mismatch");
        f(value.as_ref().expect("ripplet: memo read while it was computing (cycle?)"))
    }
}

impl<T: Clone + 'static> Memo<T> {
    /// Clones the memo's current value and subscribes the current observer.
    pub fn get(&self) -> T {
        self.with(T::clone)
    }
    /// Clones the memo's current value without subscribing.
    pub fn get_untracked(&self) -> T {
        self.with_untracked(T::clone)
    }
}

// ===========================================================================
// Effects, scopes, utilities
// ===========================================================================

/// Handle to an effect; dispose it early with [`Effect::dispose`], otherwise
/// it lives as long as its owner.
#[derive(Clone, Copy, Debug)]
pub struct Effect {
    id: NodeId,
}

impl Effect {
    /// Stops the effect now and runs its cleanups, before its owner is disposed.
    pub fn dispose(self) {
        with_runtime(|rt| rt.dispose(self.id));
    }
}

/// Runs `f` now and again whenever anything it read changes.
#[track_caller]
pub fn effect(f: impl FnMut() + 'static) -> Effect {
    let f: Rc<RefCell<dyn FnMut()>> = Rc::new(RefCell::new(f));
    let debug = runtime::Debug::here("");
    let id = with_runtime(|rt| {
        let id = rt.create(Kind::Effect(f), None, false, debug);
        rt.schedule(id);
        id
    });
    Effect { id }
}

/// Runs `f` whenever `deps()` changes, with the new and previous values.
/// `f` itself is untracked (Solid's `on(...)`). With `immediate`, also runs
/// once right away.
#[track_caller]
pub fn watch<D: Clone + PartialEq + 'static>(
    deps: impl Fn() -> D + 'static,
    mut f: impl FnMut(&D, Option<&D>) + 'static,
    immediate: bool,
) -> Effect {
    let mut previous: Option<D> = None;
    effect(move || {
        let next = deps();
        if previous.as_ref() == Some(&next) {
            return;
        }
        if previous.is_some() || immediate {
            untrack(|| f(&next, previous.as_ref()));
        }
        previous = Some(next);
    })
}

/// Registers `f` to run when the current scope re-runs or is disposed.
#[track_caller]
pub fn on_cleanup(f: impl FnOnce() + 'static) {
    let debug = runtime::Debug::here("");
    with_runtime(|rt| rt.on_cleanup(Box::new(f), debug));
}

/// Groups writes so dependents run once, after `f` returns. If `f` panics,
/// they run for what it had written, and then the panic goes on.
pub fn batch<R>(f: impl FnOnce() -> R) -> R {
    with_runtime(|rt| rt.batch(f))
}

/// Runs `f` without subscribing to anything it reads.
pub fn untrack<R>(f: impl FnOnce() -> R) -> R {
    with_runtime(|rt| rt.untracked(f))
}

/// An ownership scope. Everything created inside it is disposed together
/// with it, when the `Root` is dropped.
pub struct Root {
    id: NodeId,
}

impl Root {
    /// A root whose context parent is the current scope.
    #[track_caller]
    pub fn new<R>(f: impl FnOnce() -> R) -> (Root, R) {
        Self::with_parent(current_owner(), f)
    }

    /// A root that inherits context from `parent` but is only disposed when
    /// dropped (not when `parent` re-runs).
    #[track_caller]
    pub fn with_parent<R>(parent: Option<NodeId>, f: impl FnOnce() -> R) -> (Root, R) {
        let debug = runtime::Debug::here("");
        with_runtime(|rt| {
            let id = rt.scoped(None, parent, || rt.create(Kind::Root, None, true, debug));
            let root = Root { id };
            let result = rt.scoped(None, Some(id), f);
            (root, result)
        })
    }

    /// Runs `f` inside this root (to create more owned state later).
    pub fn run<R>(&self, f: impl FnOnce() -> R) -> R {
        with_runtime(|rt| rt.scoped(None, Some(self.id), f))
    }

    /// This scope's node id: pass it to [`with_owner`] or [`Root::with_parent`]
    /// to create more state in it later.
    pub fn id(&self) -> NodeId {
        self.id
    }

    /// A guard that disposes this root's scope when it is dropped, even if
    /// the `Root` itself lives on (dropping the root later is then a no-op).
    /// Lets a host dispose a scope as soon as it knows the UI is gone, while
    /// the object owning the `Root` is freed later.
    pub fn dispose_guard(&self) -> DisposeGuard {
        DisposeGuard(self.id)
    }
}

/// See [`Root::dispose_guard`].
#[must_use = "the scope is disposed when the guard is dropped"]
pub struct DisposeGuard(NodeId);

impl fmt::Debug for DisposeGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("DisposeGuard").finish()
    }
}

impl Drop for DisposeGuard {
    fn drop(&mut self) {
        let id = self.0;
        try_with_runtime(|rt| rt.dispose(id));
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let id = self.id;
        try_with_runtime(|rt| rt.dispose(id));
    }
}

/// The current owner. Capture it and pass it to [`Root::with_parent`] when
/// a scope must be created later, e.g. a child component that GPUI mounts
/// after its parent's render already returned.
pub fn current_owner() -> Option<NodeId> {
    with_runtime(|rt| rt.current_owner())
}

macro_rules! node_of {
    ($($handle:ident => $id:expr),* $(,)?) => {$(
        impl<T> From<$handle<T>> for NodeId {
            /// The node behind the handle, for [`owner_alive`] and work that
            /// should run only as long as it lives.
            fn from(handle: $handle<T>) -> NodeId {
                let id: fn($handle<T>) -> NodeId = $id;
                id(handle)
            }
        }
    )*};
}
node_of!(
    Signal => |s| s.id,
    ReadSignal => |s| s.0.id,
    WriteSignal => |s| s.0.id,
    Memo => |m| m.id,
);

/// Whether `owner` (a scope from [`current_owner`], or a signal or memo turned
/// into its [`NodeId`]) and the scopes around it still exist. Reading what a
/// disposed scope owned panics, so check before running code later on its
/// behalf.
pub fn owner_alive(owner: NodeId) -> bool {
    with_runtime(|rt| rt.scopes_alive(owner))
}

/// Runs `f` with `owner` (from [`current_owner`]) as the current owner and
/// nothing tracking. Use it for code that runs later on behalf of a scope,
/// such as rows a virtual list builds during layout: they see the scope's
/// context, and what they create is owned by it.
pub fn with_owner<R>(owner: Option<NodeId>, f: impl FnOnce() -> R) -> R {
    with_runtime(|rt| rt.scoped(None, owner, f))
}

/// A tracking scope driven from outside (e.g. a GPUI view's `render`).
/// Each [`Observer::track`] call replaces the dependency set; when any
/// dependency changes, `on_invalidate` is called.
pub struct Observer {
    id: NodeId,
}

impl Observer {
    /// Creates an observer whose context parent is the current owner.
    #[track_caller]
    pub fn new(on_invalidate: impl Fn() + 'static) -> Self {
        let debug = runtime::Debug::here("");
        let id = with_runtime(|rt| rt.create(Kind::Observer(Rc::new(on_invalidate)), None, true, debug));
        Observer { id }
    }

    /// Runs `f`, recording what it reads as this observer's dependencies (replacing
    /// the previous set). A later change to any of them calls `on_invalidate`.
    pub fn track<R>(&self, f: impl FnOnce() -> R) -> R {
        with_runtime(|rt| rt.run_tracked(self.id, f))
    }

    /// The signal or memo whose change last called `on_invalidate`, while
    /// a [tracer](set_tracer) is on.
    pub fn cause(&self) -> Option<NodeId> {
        with_runtime(|rt| rt.trace_node(self.id)).and_then(|n| n.cause)
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        let id = self.id;
        try_with_runtime(|rt| rt.dispose(id));
    }
}

// ===========================================================================
// Context
// ===========================================================================

/// How many reactive nodes (signals, memos, effects, owners) are alive on
/// this thread. For leak tests: it should return to its old value once the
/// roots created since are disposed.
pub fn live_nodes() -> usize {
    with_runtime(|rt| rt.live_nodes())
}

/// Live reactive nodes on this thread, by kind. For devtools.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct NodeStats {
    /// Scopes: component and `Root` owners.
    pub scopes: usize,
    /// Signals created with [`signal`] (including store and map entries).
    pub signals: usize,
    /// Memos created with [`memo`] or [`derived`].
    pub memos: usize,
    /// Effects created with [`effect`] or [`watch`].
    pub effects: usize,
    /// Render observers, one per mounted component.
    pub renders: usize,
}

/// Counts this thread's live reactive nodes by kind. Cheap enough for a
/// devtools panel; see [`live_nodes`] for a single total.
pub fn node_stats() -> NodeStats {
    with_runtime(|rt| rt.node_stats())
}

/// What a reactive node is, in a [`graph`] snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NodeKind {
    /// An ownership scope: a component or a `Root`.
    Scope,
    /// A writable value: [`signal`].
    Signal,
    /// A cached derived value: [`memo`] or [`derived`].
    Memo,
    /// A side effect that re-runs on change: [`effect`] or [`watch`].
    Effect,
    /// A component's render observer.
    Render,
}

/// One live node of the reactive graph, for devtools.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct GraphNode {
    /// This node's id, stable while it lives.
    pub id: NodeId,
    /// What kind of node this is.
    pub kind: NodeKind,
    /// The owner (context parent), if any.
    pub parent: Option<NodeId>,
    /// What it read the last time it ran (memos, effects, renders).
    pub sources: Vec<NodeId>,
    /// What reads it.
    pub subscribers: Vec<NodeId>,
    /// Where it was created.
    pub location: Option<&'static std::panic::Location<'static>>,
    /// The value's type (signals and memos), as `std::any::type_name`.
    pub type_name: &'static str,
    /// Signals: times written. Memos, effects, renders: times run.
    pub changes: u64,
}

/// Every live node on this thread: the whole reactive graph, for devtools.
/// Costs a walk over all nodes; don't call it per frame in production.
pub fn graph() -> Vec<GraphNode> {
    with_runtime(|rt| rt.graph())
}

/// The node a [`TraceEvent`] is about.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct TraceNode {
    /// This node's id, as in [`graph`].
    pub id: NodeId,
    /// What kind of node this is.
    pub kind: NodeKind,
    /// Where it was created.
    pub location: Option<&'static std::panic::Location<'static>>,
    /// The value's type (signals and memos), as `std::any::type_name`.
    pub type_name: &'static str,
    /// The signal or memo whose change made this run. `None` for a first run,
    /// for signals, and for a change from before tracing began.
    pub cause: Option<NodeId>,
}

/// Something the reactive graph did, as reported to [`set_tracer`].
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub enum TraceEvent {
    /// A signal was written and its readers were notified.
    #[non_exhaustive]
    Written {
        /// The signal.
        node: TraceNode,
        /// The code that wrote it.
        at: &'static std::panic::Location<'static>,
    },
    /// A memo or effect starts to run. What happens until its `Finished`
    /// happens inside it.
    Started(TraceNode),
    /// The innermost memo or effect running has finished, or panicked.
    #[non_exhaustive]
    Finished {
        /// What ran.
        node: TraceNode,
        /// Memos: whether the value changed. Always true for effects.
        changed: bool,
        /// How long it took, what ran inside it included.
        duration: std::time::Duration,
    },
}

/// Calls `tracer` with everything this thread's reactive graph does from now
/// on, or stops with `None`. For dev tools: it must not write signals. Costs a
/// flag check per write and run while off.
pub fn set_tracer(tracer: Option<Rc<dyn Fn(TraceEvent)>>) {
    runtime::set_tracer(tracer);
}

/// Records where `id` was created, for [`graph`]. For frameworks whose
/// scopes are created on behalf of user code (e.g. a component).
pub fn set_debug_location(id: NodeId, location: &'static std::panic::Location<'static>) {
    with_runtime(|rt| rt.set_debug_location(id, location));
}

/// Makes `value` available to this scope and every descendant scope.
pub fn provide_context<T: 'static>(value: T) {
    with_runtime(|rt| rt.provide_context(TypeId::of::<T>(), Rc::new(value)));
}

/// Looks `T` up through the chain of parent scopes.
pub fn use_context<T: Clone + 'static>() -> Option<T> {
    with_runtime(|rt| rt.use_context(TypeId::of::<T>())).and_then(|any| any.downcast_ref::<T>().cloned())
}

/// Like [`use_context`] but panics with a helpful message when missing.
#[track_caller]
pub fn expect_context<T: Clone + 'static>() -> T {
    use_context::<T>().unwrap_or_else(|| {
        panic!(
            "ripplet: no context of type `{}` was provided above this component",
            std::any::type_name::<T>()
        )
    })
}

// ===========================================================================
// Prop: "maybe reactive" component inputs
// ===========================================================================

/// A component input that may be static or reactive. Components that read a
/// prop with [`Prop::get`] inside their render closure stay up to date.
#[non_exhaustive]
pub enum Prop<T: 'static> {
    /// A plain value that never changes.
    Static(T),
    /// A signal, read (and tracked) on each [`Prop::get`].
    Signal(Signal<T>),
    /// A memo, read (and tracked) on each [`Prop::get`].
    Memo(Memo<T>),
    /// A closure computed on each [`Prop::get`]; it may read signals.
    Derived(Rc<dyn Fn() -> T>),
}

impl<T: Clone + 'static> Clone for Prop<T> {
    fn clone(&self) -> Self {
        match self {
            Prop::Static(v) => Prop::Static(v.clone()),
            Prop::Signal(s) => Prop::Signal(*s),
            Prop::Memo(m) => Prop::Memo(*m),
            Prop::Derived(f) => Prop::Derived(f.clone()),
        }
    }
}

impl<T: Clone + 'static> Prop<T> {
    /// A prop computed by `f` each time it is read: `Prop::derive(move || count.get() * 2)`.
    pub fn derive(f: impl Fn() -> T + 'static) -> Self {
        Prop::Derived(Rc::new(f))
    }

    /// The current value. Inside a render or effect, reactive props are tracked.
    pub fn get(&self) -> T {
        match self {
            Prop::Static(v) => v.clone(),
            Prop::Signal(s) => s.get(),
            Prop::Memo(m) => m.get(),
            Prop::Derived(f) => f(),
        }
    }
}

impl<T> From<T> for Prop<T> {
    fn from(value: T) -> Self {
        Prop::Static(value)
    }
}
impl<T> From<Signal<T>> for Prop<T> {
    fn from(value: Signal<T>) -> Self {
        Prop::Signal(value)
    }
}
impl<T> From<ReadSignal<T>> for Prop<T> {
    fn from(value: ReadSignal<T>) -> Self {
        Prop::Signal(value.0)
    }
}
impl<T> From<Memo<T>> for Prop<T> {
    fn from(value: Memo<T>) -> Self {
        Prop::Memo(value)
    }
}
impl From<&str> for Prop<String> {
    fn from(value: &str) -> Self {
        Prop::Static(value.to_owned())
    }
}

#[cfg(test)]
mod tests;
