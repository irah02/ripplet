//! The reactive graph.
//!
//! A single thread-local [`Runtime`] owns every reactive node (signals, memos,
//! effects, observers and roots). Public handles (`Signal<T>`, `Memo<T>`, ...)
//! are `Copy` ids into this arena, which is what makes them pleasant to move
//! into GPUI event-handler closures.
//!
//! Propagation uses the "colouring" algorithm popularised by Reactively/Solid:
//! a write marks direct subscribers `Dirty` and transitive ones `Check`;
//! effects are queued and, on flush, pull their sources so that memos whose
//! value did not actually change stop the propagation.

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::Rc;

/// Identifies one node in the reactive graph. Stale ids (of disposed nodes)
/// are detected through the generation counter.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct NodeId {
    idx: u32,
    generation: u32,
    /// Not `Send` or `Sync`: an id means nothing on another thread, so moving
    /// a signal, memo or scope there doesn't compile.
    _here: PhantomData<*const ()>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum State {
    Clean,
    Check,
    Dirty,
}

pub(crate) type Value = Rc<RefCell<Box<dyn Any>>>;
/// Recomputes a memo in place; returns whether the value changed.
pub(crate) type Recompute = Rc<dyn Fn(&RefCell<Box<dyn Any>>) -> bool>;

#[derive(Clone)]
pub(crate) enum Kind {
    Root,
    Signal,
    Memo(Recompute),
    Effect(Rc<RefCell<dyn FnMut()>>),
    Observer(Rc<dyn Fn()>),
}

impl Kind {
    fn is_reactive_consumer(&self) -> bool {
        matches!(self, Kind::Effect(_) | Kind::Observer(_))
    }

    fn public(&self) -> crate::NodeKind {
        match self {
            Kind::Root => crate::NodeKind::Scope,
            Kind::Signal => crate::NodeKind::Signal,
            Kind::Memo(_) => crate::NodeKind::Memo,
            Kind::Effect(_) => crate::NodeKind::Effect,
            Kind::Observer(_) => crate::NodeKind::Render,
        }
    }
}

pub(crate) struct Node {
    generation: u32,
    alive: bool,
    kind: Kind,
    value: Option<Value>,
    state: State,
    /// The last run (or the check whether to run) panicked, or was cut short:
    /// what it holds can't be trusted, so it runs again when next asked. Not
    /// the same as `Dirty`: a write must still pass through it to its
    /// subscribers.
    stale: bool,
    /// Being checked by `update_if_necessary`, further up.
    checking: bool,
    sources: Vec<NodeId>,
    /// `sources` again, once there are too many to search one by one.
    /// Boxed, as hardly any node has one and every node has the field.
    #[allow(clippy::box_collection)]
    source_set: Option<Box<HashSet<NodeId>>>,
    /// In the order they subscribed, which is the order they run in.
    subscribers: VecDeque<NodeId>,
    /// Context parent. Also the disposal owner unless `detached`.
    parent: Option<NodeId>,
    owned: Vec<NodeId>,
    cleanups: Vec<Box<dyn FnOnce()>>,
    /// Hardly any node has one, and none has many: a list, searched through.
    contexts: Vec<(TypeId, Rc<dyn Any>)>,
    /// For devtools: where it was created, its value type, and how often
    /// it changed (signals: writes; memos, effects, observers: runs).
    pub(crate) debug: Debug,
    /// The signal or memo whose change made this need to run, while traced.
    cause: Option<NodeId>,
}

/// Debug information about a node, kept for devtools.
#[derive(Clone, Copy, Default)]
pub(crate) struct Debug {
    pub(crate) location: Option<&'static std::panic::Location<'static>>,
    pub(crate) type_name: &'static str,
    pub(crate) changes: u64,
}

impl Debug {
    #[track_caller]
    pub(crate) fn here(type_name: &'static str) -> Self {
        Debug { location: Some(std::panic::Location::caller()), type_name, changes: 0 }
    }

    #[track_caller]
    pub(crate) fn of<T>() -> Self {
        Self::here(std::any::type_name::<T>())
    }
}

impl Node {
    /// Removes a subscriber. Those of a signal run, and are disposed, one
    /// after the other: the one to remove is nearly always at an end.
    fn unsubscribe(&mut self, id: NodeId) {
        if self.subscribers.front() == Some(&id) {
            self.subscribers.pop_front();
        } else if let Some(at) = self.subscribers.iter().rposition(|s| *s == id) {
            self.subscribers.remove(at);
        }
    }

    fn vacant(generation: u32) -> Self {
        Node {
            generation,
            alive: false,
            kind: Kind::Root,
            value: None,
            state: State::Clean,
            stale: false,
            checking: false,
            sources: Vec::new(),
            source_set: None,
            subscribers: VecDeque::new(),
            parent: None,
            owned: Vec::new(),
            cleanups: Vec::new(),
            contexts: Vec::new(),
            debug: Debug::default(),
            cause: None,
        }
    }
}

pub(crate) struct Runtime {
    nodes: RefCell<Vec<Node>>,
    free: RefCell<Vec<u32>>,
    observer: Cell<Option<NodeId>>,
    owner: Cell<Option<NodeId>>,
    batch_depth: Cell<u32>,
    pending: RefCell<Vec<NodeId>>,
    /// The stack of `mark`, kept for its memory.
    marking: RefCell<Vec<(NodeId, State)>>,
    flushing: Cell<bool>,
    /// Scopes to dispose once what is queued has run: it may still read them.
    leaving: RefCell<Vec<crate::Root>>,
    /// Made by a computation that had already disposed itself: freed when its
    /// run ends.
    orphans: RefCell<Vec<NodeId>>,
    /// The memos and effects running now, innermost last. What one of these
    /// makes after disposing itself is freed; for any other dead scope,
    /// nothing will.
    #[cfg(debug_assertions)]
    running: RefCell<Vec<NodeId>>,
}

thread_local! {
    static RUNTIME: Runtime = const {
        Runtime {
            nodes: RefCell::new(Vec::new()),
            free: RefCell::new(Vec::new()),
            observer: Cell::new(None),
            owner: Cell::new(None),
            batch_depth: Cell::new(0),
            pending: RefCell::new(Vec::new()),
            marking: RefCell::new(Vec::new()),
            flushing: Cell::new(false),
            leaving: RefCell::new(Vec::new()),
            orphans: RefCell::new(Vec::new()),
            #[cfg(debug_assertions)]
            running: RefCell::new(Vec::new()),
        }
    };
}

pub(crate) fn with_runtime<R>(f: impl FnOnce(&Runtime) -> R) -> R {
    RUNTIME.with(f)
}

/// Like [`with_runtime`] but silently does nothing during thread teardown
/// (handles may be dropped after the thread-local is gone).
pub(crate) fn try_with_runtime(f: impl FnOnce(&Runtime)) {
    let _ = RUNTIME.try_with(f);
}

const DISPOSED: &str = "ripplet: accessed a reactive value after its owner was disposed";
/// From this many sources on, a computation finds them in a set.
const MANY_SOURCES: usize = 256;

/// The first panic of several steps that must all be taken.
#[derive(Default)]
#[must_use = "raise the panic once the work is finished"]
struct Caught(Option<Box<dyn Any + Send>>);

impl Caught {
    fn step(&mut self, f: impl FnOnce()) {
        if let Err(panic) = catch_unwind(AssertUnwindSafe(f)) {
            self.0.get_or_insert(panic);
        }
    }

    /// Goes on panicking, unless a panic is already on its way.
    fn raise(self) {
        if let Some(panic) = self.0
            && !std::thread::panicking()
        {
            resume_unwind(panic);
        }
    }
}

impl Runtime {
    // ----- node storage ---------------------------------------------------

    pub(crate) fn node_stats(&self) -> crate::NodeStats {
        let mut stats = crate::NodeStats::default();
        for n in self.nodes.borrow().iter().filter(|n| n.alive) {
            match n.kind {
                Kind::Root => stats.scopes += 1,
                Kind::Signal => stats.signals += 1,
                Kind::Memo(_) => stats.memos += 1,
                Kind::Effect(_) => stats.effects += 1,
                Kind::Observer(_) => stats.renders += 1,
            }
        }
        stats
    }

    /// Every live node, for devtools.
    pub(crate) fn graph(&self) -> Vec<crate::GraphNode> {
        let nodes = self.nodes.borrow();
        let id_of =
            |idx: usize| NodeId { idx: idx as u32, generation: nodes[idx].generation, _here: PhantomData };
        nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.alive)
            .map(|(i, n)| crate::GraphNode {
                id: id_of(i),
                kind: n.kind.public(),
                parent: n.parent,
                sources: n.sources.clone(),
                subscribers: n.subscribers.iter().copied().collect(),
                location: n.debug.location,
                type_name: n.debug.type_name,
                changes: n.debug.changes,
            })
            .collect()
    }

    pub(crate) fn set_debug_location(&self, id: NodeId, location: &'static std::panic::Location<'static>) {
        self.with_node(id, |n| n.debug.location = Some(location));
    }

    pub(crate) fn live_nodes(&self) -> usize {
        self.nodes.borrow().len() - self.free.borrow().len()
    }

    pub(crate) fn create(&self, kind: Kind, value: Option<Value>, detached: bool, debug: Debug) -> NodeId {
        let owner = self.owner.get();
        let parent = owner.filter(|p| self.is_alive(*p));
        let id = {
            let mut nodes = self.nodes.borrow_mut();
            let idx = match self.free.borrow_mut().pop() {
                Some(idx) => idx,
                None => {
                    nodes.push(Node::vacant(0));
                    (nodes.len() - 1) as u32
                }
            };
            // Vacant ones have every other field empty.
            let node = &mut nodes[idx as usize];
            node.state =
                if matches!(kind, Kind::Memo(_) | Kind::Effect(_)) { State::Dirty } else { State::Clean };
            (node.alive, node.kind, node.value, node.debug) = (true, kind, value, debug);
            node.parent = parent;
            NodeId { idx, generation: node.generation, _here: PhantomData }
        };
        if let (Some(parent), false) = (parent, detached) {
            self.with_node(parent, |p| p.owned.push(id));
        }
        if owner.is_some() && parent.is_none() && !detached {
            #[cfg(debug_assertions)]
            self.check_owner_gone(owner, debug.location);
            self.orphans.borrow_mut().push(id);
        }
        id
    }

    /// Debug builds: state made for a scope that is gone is never freed, and
    /// an effect made for one runs for as long as the app does.
    #[cfg(debug_assertions)]
    fn check_owner_gone(&self, owner: Option<NodeId>, at: Option<&'static std::panic::Location<'static>>) {
        let (Some(owner), Some(at)) = (owner, at) else { return };
        if !self.running.borrow().contains(&owner) {
            warn_once(
                at,
                format!(
                    "ripplet: a signal, memo, effect or cleanup was made for a scope that is already gone ({at}). \
                     Nothing will ever free it. Check `owner_alive` before running code later for a scope, \
                     or make it in a `Root` of its own."
                ),
            );
        }
    }

    fn with_node<R>(&self, id: NodeId, f: impl FnOnce(&mut Node) -> R) -> Option<R> {
        let mut nodes = self.nodes.borrow_mut();
        match nodes.get_mut(id.idx as usize) {
            Some(node) if node.alive && node.generation == id.generation => Some(f(node)),
            _ => None,
        }
    }

    pub(crate) fn is_alive(&self, id: NodeId) -> bool {
        self.with_node(id, |_| ()).is_some()
    }

    /// Whether `id` and every scope around it are alive.
    pub(crate) fn scopes_alive(&self, id: NodeId) -> bool {
        let mut next = Some(id);
        while let Some(id) = next {
            let Some(parent) = self.with_node(id, |n| n.parent) else { return false };
            next = parent;
        }
        true
    }

    fn state(&self, id: NodeId) -> State {
        self.with_node(id, |n| n.state).unwrap_or(State::Clean)
    }

    pub(crate) fn value(&self, id: NodeId) -> Value {
        self.try_value(id).expect(DISPOSED)
    }

    pub(crate) fn try_value(&self, id: NodeId) -> Option<Value> {
        self.with_node(id, |n| n.value.clone()).flatten()
    }

    // ----- scopes -----------------------------------------------------------

    pub(crate) fn current_owner(&self) -> Option<NodeId> {
        self.owner.get()
    }

    pub(crate) fn scoped<R>(
        &self,
        observer: Option<NodeId>,
        owner: Option<NodeId>,
        f: impl FnOnce() -> R,
    ) -> R {
        struct Restore<'a>(&'a Runtime, Option<NodeId>, Option<NodeId>);
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                self.0.observer.set(self.1);
                self.0.owner.set(self.2);
            }
        }
        let _restore = Restore(self, self.observer.replace(observer), self.owner.replace(owner));
        f()
    }

    pub(crate) fn untracked<R>(&self, f: impl FnOnce() -> R) -> R {
        self.scoped(None, self.owner.get(), f)
    }

    // ----- dependency tracking -------------------------------------------

    /// Whether what is read now subscribes something.
    pub(crate) fn is_tracking(&self) -> bool {
        self.observer.get().is_some()
    }

    pub(crate) fn has_subscribers(&self, id: NodeId) -> bool {
        self.with_node(id, |n| !n.subscribers.is_empty()).unwrap_or(false)
    }

    /// Records that the running observer (if any) read `source`.
    pub(crate) fn track(&self, source: NodeId) {
        let Some(observer) = self.observer.get() else { return };
        if observer == source {
            return;
        }
        // Whether it is new is mostly told by the source's end, without a
        // search: nothing subscribes to it yet, or this did just now.
        let is_new = self.with_node(source, |n| match n.subscribers.back() {
            None => Some(true),
            Some(last) if *last == observer => Some(false),
            Some(_) => None,
        });
        let is_new = is_new.flatten();
        if is_new == Some(false) {
            return;
        }
        let added = self
            .with_node(observer, |n| {
                let new = match &mut n.source_set {
                    Some(set) => set.insert(source),
                    None => is_new.unwrap_or_else(|| !n.sources.contains(&source)),
                };
                if new {
                    n.sources.push(source);
                    if n.source_set.is_none() && n.sources.len() >= MANY_SOURCES {
                        n.source_set = Some(Box::new(n.sources.iter().copied().collect()));
                    }
                }
                new
            })
            .unwrap_or(false);
        if added {
            self.with_node(source, |n| n.subscribers.push_back(observer));
        }
    }

    /// Debug builds: a render that reads a signal and then writes it schedules
    /// itself again, forever. Warn once per call site.
    #[cfg(debug_assertions)]
    pub(crate) fn check_write_during_render(
        &self,
        source: NodeId,
        caller: &'static std::panic::Location<'static>,
    ) {
        let Some(observer) = self.observer.get() else { return };
        let is_render = self.with_node(observer, |n| matches!(n.kind, Kind::Observer(_))).unwrap_or(false);
        let read_it = self.with_node(source, |n| n.subscribers.contains(&observer)).unwrap_or(false);
        if is_render && read_it {
            warn_once(
                caller,
                format!(
                    "ripplet: a component wrote a signal it read during the same render ({caller}). \
                     This re-renders it forever. Move the write into an event handler or `effect`, \
                     or derive the value with `derived`/`memo` instead."
                ),
            );
        }
    }

    /// Called after a signal's value was replaced, by the code at `at`.
    pub(crate) fn notify(&self, source: NodeId, at: &'static std::panic::Location<'static>) {
        let mut stack = self.marking.borrow_mut();
        self.with_node(source, |n| {
            n.debug.changes += 1;
            stack.extend(n.subscribers.iter().rev().map(|sub| (*sub, State::Dirty)));
        });
        if tracing()
            && let Some(node) = self.trace_node(source)
        {
            // The tracer is code of its own: nothing is borrowed meanwhile.
            let subscribers = std::mem::take(&mut *stack);
            drop(stack);
            emit(crate::TraceEvent::Written { node, at });
            for (sub, _) in &subscribers {
                self.with_node(*sub, |n| {
                    // Already waiting to run: the first change stays the cause.
                    if n.state != State::Dirty {
                        n.cause = Some(source);
                    }
                });
            }
            stack = self.marking.borrow_mut();
            *stack = subscribers;
        }
        self.mark(&mut stack);
        drop(stack);
        if self.batch_depth.get() == 0 {
            self.flush();
        }
    }

    /// Marks the nodes on `stack`, last first, and what depends on them as
    /// `Check`. No recursion: a chain may be longer than the thread's stack
    /// is deep.
    fn mark(&self, stack: &mut Vec<(NodeId, State)>) {
        if stack.is_empty() {
            return;
        }
        let mut nodes = self.nodes.borrow_mut();
        let mut pending = self.pending.borrow_mut();
        while let Some((id, state)) = stack.pop() {
            let Some(n) = nodes.get_mut(id.idx as usize) else { continue };
            if !n.alive || n.generation != id.generation || n.state >= state {
                continue;
            }
            if n.state == State::Clean && n.kind.is_reactive_consumer() {
                pending.push(id);
            }
            n.state = state;
            stack.extend(n.subscribers.iter().rev().map(|sub| (*sub, State::Check)));
        }
    }

    /// Brings `id` up to date, re-running it only if one of its sources
    /// really changed. Like `mark`, without recursion.
    pub(crate) fn update_if_necessary(&self, id: NodeId) {
        // Most are up to date, or known to be out of date: nothing to check.
        let known = self.with_node(id, |n| match n.state {
            State::Clean if !n.stale => Some(false),
            State::Check if !n.stale => None,
            _ => {
                (n.state, n.stale) = (State::Clean, false);
                Some(true)
            }
        });
        match known {
            None | Some(Some(false)) => return,
            Some(Some(true)) => return self.run(id),
            Some(None) => {}
        }
        /// The nodes being checked, each with its sources still to look at
        /// (last first). If one panics, those waiting for it are left stale.
        struct Checks<'a>(&'a Runtime, Vec<(NodeId, Option<Vec<NodeId>>)>);
        impl Drop for Checks<'_> {
            fn drop(&mut self) {
                for (id, _) in self.1.drain(..) {
                    self.0.with_node(id, |n| (n.state, n.stale, n.checking) = (State::Clean, true, false));
                }
            }
        }
        let mut checks = Checks(self, vec![(id, None)]);
        while let Some((id, sources)) = checks.1.last_mut() {
            let id = *id;
            if self.state(id) == State::Check {
                let sources = sources.get_or_insert_with(|| {
                    self.with_node(id, |n| {
                        n.checking = true;
                        n.sources.iter().rev().copied().collect()
                    })
                    .unwrap_or_default()
                });
                let next = std::iter::from_fn(|| sources.pop()).find(|source| {
                    self.with_node(*source, |n| {
                        matches!(n.kind, Kind::Memo(_)) && (n.state != State::Clean || n.stale) && !n.checking
                    })
                    .unwrap_or(false)
                });
                if let Some(source) = next {
                    checks.1.push((source, None));
                    continue;
                }
            }
            checks.1.pop();
            // Clean *before* running, so writes made while running re-dirty us.
            let run = self.with_node(id, |n| {
                let run = n.state == State::Dirty || n.stale;
                (n.state, n.stale, n.checking) = (State::Clean, false, false);
                run
            });
            if run == Some(true) {
                self.run(id);
            }
        }
    }

    /// Calls `f`, the run of `id`. If it panics, `id` is left stale.
    fn attempt<R>(&self, id: NodeId, f: impl FnOnce() -> R) -> R {
        struct Attempt<'a>(&'a Runtime, NodeId);
        impl Drop for Attempt<'_> {
            fn drop(&mut self) {
                if std::thread::panicking() {
                    self.0.with_node(self.1, |n| n.stale = true);
                }
            }
        }
        let _attempt = Attempt(self, id);
        f()
    }

    /// Runs the body of a memo or effect as `id`. What it creates after
    /// disposing itself has no owner left, and is freed at the end.
    fn compute<R>(&self, id: NodeId, f: impl FnOnce() -> R) -> R {
        struct Orphans<'a>(&'a Runtime, NodeId, usize);
        impl Drop for Orphans<'_> {
            fn drop(&mut self) {
                if self.0.is_alive(self.1) {
                    return;
                }
                let mut caught = Caught::default();
                loop {
                    let last = {
                        let mut orphans = self.0.orphans.borrow_mut();
                        if orphans.len() > self.2 { orphans.pop() } else { None }
                    };
                    let Some(orphan) = last else { break };
                    caught.step(|| self.0.dispose(orphan));
                }
                caught.raise();
            }
        }
        let _orphans = Orphans(self, id, self.orphans.borrow().len());
        #[cfg(debug_assertions)]
        let _running = {
            struct Running<'a>(&'a Runtime);
            impl Drop for Running<'_> {
                fn drop(&mut self) {
                    self.0.running.borrow_mut().pop();
                }
            }
            self.running.borrow_mut().push(id);
            Running(self)
        };
        self.attempt(id, || self.scoped(Some(id), Some(id), f))
    }

    fn run(&self, id: NodeId) {
        let Some(kind) = self.with_node(id, |n| {
            n.debug.changes += 1;
            n.kind.clone()
        }) else {
            return;
        };
        match kind {
            Kind::Root | Kind::Signal => {}
            Kind::Observer(on_invalidate) => on_invalidate(),
            Kind::Effect(f) => {
                let _span = Span::start(self, id);
                let caught = self.reset(id);
                self.compute(id, || (f.borrow_mut())());
                caught.raise();
            }
            Kind::Memo(recompute) => {
                let mut span = Span::start(self, id);
                let caught = self.reset(id);
                let value = self.value(id);
                let changed = self.compute(id, || recompute(&value));
                span.changed = changed;
                drop(span);
                if changed {
                    let subscribers = self.with_node(id, |n| n.subscribers.clone()).unwrap_or_default();
                    // Only subscribers waiting for verification are affected; a
                    // `Clean` subscriber is the one currently reading us.
                    for sub in subscribers {
                        self.with_node(sub, |n| {
                            if n.state == State::Check {
                                n.state = State::Dirty;
                                n.cause = Some(id);
                            }
                        });
                    }
                }
                caught.raise();
            }
        }
    }

    pub(crate) fn trace_node(&self, id: NodeId) -> Option<crate::TraceNode> {
        self.with_node(id, |n| crate::TraceNode {
            id,
            kind: n.kind.public(),
            location: n.debug.location,
            type_name: n.debug.type_name,
            cause: n.cause,
        })
    }

    pub(crate) fn flush(&self) {
        if self.flushing.replace(true) {
            return;
        }
        struct Done<'a>(&'a Cell<bool>);
        impl Drop for Done<'_> {
            fn drop(&mut self) {
                self.0.set(false);
            }
        }
        let done = Done(&self.flushing);
        let mut caught = Caught::default();
        let mut rounds = 0u32;
        // What ran in the last rounds before the limit: that is what repeats.
        // Anything else waiting then has done nothing wrong.
        let mut repeating = HashSet::new();
        loop {
            let mut batch = std::mem::take(&mut *self.pending.borrow_mut());
            if batch.is_empty() {
                break;
            }
            rounds += 1;
            if rounds > RUNAWAY_ROUNDS {
                // Still re-queuing after this many rounds: something re-triggers
                // itself (an effect writing a signal it reads, on every run).
                // Drop what is left of this update instead of freezing the
                // app; the next change runs these nodes again.
                let endless = rounds > 2 * RUNAWAY_ROUNDS;
                batch.retain(|id| {
                    if !endless && !repeating.contains(id) {
                        return true;
                    }
                    self.report_runaway(*id);
                    // Clean, so the next change queues it again: stopped for
                    // this update, not dead for good.
                    self.with_node(*id, |n| (n.state, n.stale) = (State::Clean, true));
                    false
                });
            }
            if rounds > RUNAWAY_ROUNDS - 100 {
                repeating.extend(batch.iter().copied());
            }
            // If a node panics (an error boundary may catch it), the others
            // still run: they have nothing to do with it.
            for id in batch {
                let Some(redraw) = self.observer_of(id) else {
                    caught.step(|| self.update_if_necessary(id));
                    continue;
                };
                // A memo this render reads panicked. It is out of date now, so
                // rendering again runs it again, where an error boundary can
                // catch the panic; here it would end up with whoever wrote the
                // signal.
                if catch_unwind(AssertUnwindSafe(|| self.update_if_necessary(id))).is_err() {
                    caught.step(|| redraw());
                }
            }
        }
        drop(done);
        let leaving = std::mem::take(&mut *self.leaving.borrow_mut());
        drop(leaving);
        caught.raise();
    }

    /// What `id` calls when it is out of date, if it is an observer.
    fn observer_of(&self, id: NodeId) -> Option<Rc<dyn Fn()>> {
        self.with_node(id, |n| match &n.kind {
            Kind::Observer(on_invalidate) => Some(on_invalidate.clone()),
            _ => None,
        })
        .flatten()
    }

    /// Disposes `roots`, after the current batch or flush if there is one.
    pub(crate) fn dispose_later(&self, roots: impl IntoIterator<Item = crate::Root>) {
        if self.batch_depth.get() == 0 && !self.flushing.get() {
            return roots.into_iter().for_each(drop);
        }
        self.leaving.borrow_mut().extend(roots);
    }

    /// Reports a node dropped from a runaway update, once per creation site.
    fn report_runaway(&self, id: NodeId) {
        let location = self.with_node(id, |n| n.debug.location).flatten();
        let at = location.map_or_else(|| "an unknown place".to_string(), |l| l.to_string());
        let message = format!(
            "an effect or memo created at {at} re-ran {RUNAWAY_ROUNDS} times in one update and was stopped; \
             it probably writes a signal it also reads on every run (write only when the value changes)"
        );
        let first = RUNAWAYS.with(|r| r.borrow_mut().insert(at));
        if first {
            eprintln!("\x1b[31merror\x1b[0m {message}");
            #[cfg(debug_assertions)]
            WARNINGS.with(|w| w.borrow_mut().push(message));
        }
    }

    /// Queues a freshly created effect; it runs now unless we are inside a
    /// batch or a flush, in which case it runs when that completes.
    pub(crate) fn schedule(&self, id: NodeId) {
        self.pending.borrow_mut().push(id);
        if self.batch_depth.get() == 0 {
            self.flush();
        }
    }

    pub(crate) fn batch<R>(&self, f: impl FnOnce() -> R) -> R {
        /// Leaves the batch even when `f` panics: a depth left raised would
        /// stop every later update.
        struct Leave<'a>(&'a Cell<u32>);
        impl Drop for Leave<'_> {
            fn drop(&mut self) {
                self.0.set(self.0.get() - 1);
            }
        }
        self.batch_depth.set(self.batch_depth.get() + 1);
        let leave = Leave(&self.batch_depth);
        let result = catch_unwind(AssertUnwindSafe(f));
        drop(leave);
        let mut caught = Caught::default();
        if self.batch_depth.get() == 0 {
            // Also when `f` panicked: what it wrote before that is written,
            // and shows now instead of with some later update.
            caught.step(|| self.flush());
        }
        match result {
            Ok(result) => {
                caught.raise();
                result
            }
            Err(panic) => resume_unwind(panic),
        }
    }

    // ----- observers (render tracking) ------------------------------------

    /// Runs `f` as the body of `observer`, replacing its previous dependencies.
    pub(crate) fn run_tracked<R>(&self, observer: NodeId, f: impl FnOnce() -> R) -> R {
        let caught = self.reset(observer);
        self.with_node(observer, |n| (n.state, n.stale) = (State::Clean, false));
        let result = self.attempt(observer, || self.scoped(Some(observer), Some(observer), f));
        caught.raise();
        result
    }

    // ----- ownership & disposal ------------------------------------------

    /// Drops everything a computation created/subscribed during its last run.
    /// All of it, even if a cleanup panics: the caller raises that panic
    /// once its own work is done.
    fn reset(&self, id: NodeId) -> Caught {
        let mut caught = Caught::default();
        let taken = self.with_node(id, |n| {
            n.source_set = None;
            (std::mem::take(&mut n.owned), std::mem::take(&mut n.cleanups), std::mem::take(&mut n.sources))
        });
        let Some((owned, cleanups, sources)) = taken else { return caught };
        // First of all: a cleanup that writes one of them must not run it again.
        for source in sources {
            self.with_node(source, |n| n.unsubscribe(id));
        }
        // Then the cleanups, while they can still read the signals of their scope.
        for cleanup in cleanups.into_iter().rev() {
            caught.step(|| self.untracked(cleanup));
        }
        for child in owned.into_iter().rev() {
            caught.step(|| self.dispose(child));
        }
        caught
    }

    pub(crate) fn dispose(&self, id: NodeId) {
        // Most are signals, with nothing of their own to clean up.
        let bare = |n: &mut Node| n.owned.is_empty() && n.cleanups.is_empty() && n.sources.is_empty();
        let mut caught = match self.with_node(id, bare) {
            None => return,
            Some(true) => Caught::default(),
            Some(false) => self.reset(id),
        };
        let vacated = self.with_node(id, |n| {
            let generation = n.generation.wrapping_add(1);
            // Dropping the value may run user `Drop` impls: do it outside the borrow.
            std::mem::replace(n, Node::vacant(generation))
        });
        if let Some(old) = vacated {
            self.free.borrow_mut().push(id.idx);
            for sub in &old.subscribers {
                self.with_node(*sub, |n| n.sources.retain(|s| *s != id));
            }
            if let Some(parent) = old.parent {
                self.with_node(parent, |n| n.owned.retain(|c| *c != id));
            }
            if old.kind.is_reactive_consumer() || matches!(old.kind, Kind::Memo(_)) {
                self.pending.borrow_mut().retain(|p| *p != id);
            }
            caught.step(|| drop(old));
        }
        caught.raise();
    }

    pub(crate) fn on_cleanup(&self, f: Box<dyn FnOnce()>, debug: Debug) {
        let Some(owner) = self.owner.get() else {
            // No owner: nothing will ever dispose this, mirror Solid and ignore.
            return;
        };
        let owner = if self.is_alive(owner) {
            owner
        } else {
            // Disposed itself while running: cleaned up when the run ends.
            self.create(Kind::Root, None, false, debug)
        };
        self.with_node(owner, |n| n.cleanups.push(f));
    }

    // ----- context --------------------------------------------------------

    pub(crate) fn provide_context(&self, key: TypeId, value: Rc<dyn Any>) {
        let owner =
            self.owner.get().expect("ripplet: provide_context must be called inside a component or root");
        let _old = self.with_node(owner, |n| match n.contexts.iter_mut().find(|(k, _)| *k == key) {
            Some((_, old)) => Some(std::mem::replace(old, value)),
            None => {
                n.contexts.push((key, value));
                None
            }
        });
    }

    pub(crate) fn use_context(&self, key: TypeId) -> Option<Rc<dyn Any>> {
        let mut current = self.owner.get();
        while let Some(id) = current {
            let (found, parent) = self.with_node(id, |n| {
                let found = n.contexts.iter().find(|(k, _)| *k == key).map(|(_, value)| value.clone());
                (found, n.parent)
            })?;
            if found.is_some() {
                return found;
            }
            current = parent;
        }
        None
    }
}

type Tracer = Rc<dyn Fn(crate::TraceEvent)>;

thread_local! {
    static TRACER: RefCell<Option<Tracer>> = const { RefCell::new(None) };
    static TRACING: Cell<bool> = const { Cell::new(false) };
}

fn tracing() -> bool {
    TRACING.with(|t| t.get())
}

pub(crate) fn set_tracer(tracer: Option<Tracer>) {
    TRACING.with(|t| t.set(tracer.is_some()));
    let old = TRACER.with(|t| std::mem::replace(&mut *t.borrow_mut(), tracer));
    drop(old);
}

/// Calls the tracer, with nothing borrowed meanwhile.
fn emit(event: crate::TraceEvent) {
    let tracer = TRACER.try_with(|t| t.borrow().clone()).ok().flatten();
    if let Some(tracer) = tracer {
        tracer(event);
    }
}

/// One traced run of a memo or effect. Reports its end when dropped, so also
/// when it panics or disposes itself.
struct Span {
    run: Option<(crate::TraceNode, std::time::Instant)>,
    changed: bool,
}

impl Span {
    fn start(runtime: &Runtime, id: NodeId) -> Self {
        let node = if tracing() { runtime.trace_node(id) } else { None };
        let run = node.map(|node| {
            emit(crate::TraceEvent::Started(node));
            (node, std::time::Instant::now())
        });
        Span { run, changed: true }
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        if let Some((node, started)) = self.run {
            let duration = started.elapsed();
            emit(crate::TraceEvent::Finished { node, changed: self.changed, duration });
        }
    }
}

/// Rounds one flush may take before what still re-queues is treated as
/// runaway and dropped. An ordinary update settles in a handful of rounds.
pub(crate) const RUNAWAY_ROUNDS: u32 = 10_000;

thread_local! {
    /// Creation sites already reported as runaway (in every build: a runaway
    /// effect would otherwise freeze a release app with no trace).
    static RUNAWAYS: RefCell<HashSet<String>> = RefCell::default();
}

#[cfg(debug_assertions)]
thread_local! {
    static WARNED: RefCell<HashSet<&'static std::panic::Location<'static>>> = RefCell::default();
    static WARNINGS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Prints a development warning once per call site.
#[cfg(debug_assertions)]
pub(crate) fn warn_once(site: &'static std::panic::Location<'static>, message: String) {
    if WARNED.with(|w| w.borrow_mut().insert(site)) {
        eprintln!("\x1b[33mwarning\x1b[0m {message}");
        WARNINGS.with(|w| w.borrow_mut().push(message));
    }
}

/// Development warnings emitted so far on this thread (for tests and dev tools).
#[cfg(debug_assertions)]
pub fn take_warnings() -> Vec<String> {
    WARNINGS.with(|w| std::mem::take(&mut *w.borrow_mut()))
}
