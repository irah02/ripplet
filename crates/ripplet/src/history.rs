//! Undo and redo for app state.
//!
//! Track the signals that make up your document, then make each change
//! inside [`UndoHistory::transact`]. The history snapshots the tracked
//! signals around the change and records the ones that changed as one step:
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # #[derive(Clone, Default, PartialEq)]
//! # struct Doc;
//! # impl Doc {
//! #     fn add_layer(&mut self) {}
//! # }
//! # fn main() {
//! let history = UndoHistory::new();
//! let doc = history.track(signal(Doc::default()));
//! history.transact("Add layer", || doc.update(|d| d.add_layer()));
//! history.undo(); // doc is back to before
//! history.commands(); // Undo/Redo commands on mod-z / mod-shift-z
//! # }
//! ```
//!
//! For a stream of edits that should be one step, such as dragging a
//! slider, use [`UndoHistory::transact_merging`] with the same key.
//! [`Command::undoable`](crate::Command::undoable) wraps a command's runs.
//! For state you can't snapshot cheaply, record your own inverse operations
//! with [`UndoHistory::push`] or [`UndoHistory::push_step`].
//!
//! Tracked values are cloned once when a step starts, before its first
//! change: keep big documents in `Rc`/`Arc`-shared structures so that
//! snapshot is cheap. Consecutive changes merging into the same step keep
//! only that first before snapshot; the after snapshot is taken lazily when
//! the step is sealed (by [`UndoHistory::seal`], a transaction that doesn't
//! merge, undo/redo, or reading the history). Between merged changes no
//! extra clone of the current value is held, so `Rc::make_mut` edits mutate
//! in place after the first change instead of deep-copying the document on
//! every change.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{Div, MouseButton, SharedString, div};
use ripplet_reactive::{Signal, batch, on_cleanup, signal, untrack};

use crate::command::{self, Command};
use crate::i18n::{tr, tr_with};
use crate::icons::Icon;

type Op = Rc<dyn Fn()>;

fn combine(ops: Vec<Op>) -> Op {
    let ops = Rc::new(ops);
    Rc::new(move || ops.iter().for_each(|op| op()))
}

trait Tracked {
    fn id(&self) -> u64;
    /// Captures the current value for a change that may follow, or `None` if
    /// the signal is gone. Comparing against the captured value and building
    /// restore operations later clone nothing until the step is sealed.
    fn snapshot(&self) -> Option<Box<dyn Snapshot>>;
}

trait Snapshot {
    fn id(&self) -> u64;
    /// Whether the signal is still alive and now differs from the captured
    /// value, without cloning it.
    fn changed(&self) -> bool;
    /// Captures the current value as a redo operation, or `None` if the
    /// signal was disposed.
    fn redo_op(&self) -> Option<Op>;
    /// Builds the undo operation restoring the captured value.
    fn into_undo(self: Box<Self>) -> Op;
}

struct TrackedSignal<T: 'static> {
    id: u64,
    signal: Signal<T>,
}

impl<T: Clone + PartialEq + 'static> Tracked for TrackedSignal<T> {
    fn id(&self) -> u64 {
        self.id
    }

    fn snapshot(&self) -> Option<Box<dyn Snapshot>> {
        let signal = self.signal;
        if !signal.is_alive() {
            return None;
        }
        let before = signal.get_untracked();
        Some(Box::new(SignalSnapshot { id: self.id, signal, before }))
    }
}

struct SignalSnapshot<T: 'static> {
    id: u64,
    signal: Signal<T>,
    before: T,
}

impl<T: Clone + PartialEq + 'static> Snapshot for SignalSnapshot<T> {
    fn id(&self) -> u64 {
        self.id
    }

    fn changed(&self) -> bool {
        self.signal.is_alive() && self.signal.with_untracked(|after| after != &self.before)
    }

    fn redo_op(&self) -> Option<Op> {
        if !self.signal.is_alive() {
            return None;
        }
        let signal = self.signal;
        let after = signal.get_untracked();
        Some(Rc::new(move || signal.set(after.clone())))
    }

    fn into_undo(self: Box<Self>) -> Op {
        let SignalSnapshot { id: _, signal, before } = *self;
        Rc::new(move || signal.set(before.clone()))
    }
}

struct OpenStep {
    entries: Vec<Box<dyn Snapshot>>,
    /// The redo (after) operation once the current value has been captured
    /// for inspection or sealing. Cleared before a merged change runs so the
    /// signal keeps sole ownership while the app mutates its value.
    after: Option<Op>,
}

impl OpenStep {
    fn ensure_after(&mut self) {
        if self.after.is_none() {
            self.after = Some(combine(self.entries.iter().filter_map(|entry| entry.redo_op()).collect()));
        }
    }

    fn into_ops(mut self) -> (Op, Op) {
        let redo = self
            .after
            .take()
            .unwrap_or_else(|| combine(self.entries.iter().filter_map(|entry| entry.redo_op()).collect()));
        let undo = combine(self.entries.into_iter().map(|entry| entry.into_undo()).collect());
        (undo, redo)
    }
}

enum StepState {
    Open(OpenStep),
    Sealed { undo: Op, redo: Op },
}

struct Step {
    label: SharedString,
    merge: RefCell<Option<SharedString>>,
    state: RefCell<StepState>,
}

impl Step {
    fn sealed(label: SharedString, merge: Option<SharedString>, undo: Op, redo: Op) -> Self {
        Step { label, merge: RefCell::new(merge), state: RefCell::new(StepState::Sealed { undo, redo }) }
    }

    fn open(label: SharedString, merge: Option<SharedString>, entries: Vec<Box<dyn Snapshot>>) -> Self {
        Step {
            label,
            merge: RefCell::new(merge),
            state: RefCell::new(StepState::Open(OpenStep { entries, after: None })),
        }
    }

    fn matches_merge(&self, key: &SharedString) -> bool {
        self.merge.borrow().as_ref() == Some(key) && matches!(*self.state.borrow(), StepState::Open(_))
    }

    fn snapshot_ids(&self) -> Vec<u64> {
        match &*self.state.borrow() {
            StepState::Open(open) => open.entries.iter().map(|entry| entry.id()).collect(),
            StepState::Sealed { .. } => Vec::new(),
        }
    }

    fn clear_after(&self) {
        if let StepState::Open(open) = &mut *self.state.borrow_mut() {
            open.after = None;
        }
    }

    fn ensure_after(&self) {
        if let StepState::Open(open) = &mut *self.state.borrow_mut() {
            open.ensure_after();
        }
    }

    fn add_snapshot(&self, snapshot: Box<dyn Snapshot>) {
        if let StepState::Open(open) = &mut *self.state.borrow_mut() {
            open.after = None;
            if !open.entries.iter().any(|entry| entry.id() == snapshot.id()) {
                open.entries.push(snapshot);
            }
        }
    }

    /// Captures the after snapshot (if not captured yet) and ends merging.
    fn close(&self) {
        self.ensure_after();
        *self.merge.borrow_mut() = None;
    }

    fn into_ops(self) -> (Op, Op) {
        let Step { label: _, merge: _, state } = self;
        match state.into_inner() {
            StepState::Open(open) => open.into_ops(),
            StepState::Sealed { undo, redo } => (undo, redo),
        }
    }
}

#[derive(Default)]
struct State {
    undo: Vec<Step>,
    redo: Vec<Step>,
    tracked: Vec<Rc<dyn Tracked>>,
    next_id: u64,
    depth: usize,
    replaying: bool,
}

/// An undo/redo history. `Copy`; create one per document.
pub struct UndoHistory {
    state: Signal<State>,
    limit: Signal<usize>,
}

impl Clone for UndoHistory {
    fn clone(&self) -> Self {
        *self
    }
}
impl Copy for UndoHistory {}

impl Default for UndoHistory {
    fn default() -> Self {
        Self::new()
    }
}

impl UndoHistory {
    /// An empty history keeping the last 200 steps, owned by the current scope.
    pub fn new() -> Self {
        UndoHistory { state: signal(State::default()), limit: signal(200) }
    }

    /// Keeps at most `limit` steps (oldest are dropped first).
    pub fn with_limit(self, limit: usize) -> Self {
        self.limit.set(limit.max(1));
        self
    }

    /// Includes `signal` in this history's snapshots, for the lifetime of
    /// the current scope. Returns it, for `let doc = history.track(signal(..))`.
    pub fn track<T: Clone + PartialEq + 'static>(&self, signal: Signal<T>) -> Signal<T> {
        let state = self.state;
        let id = untrack(|| {
            let mut id = 0;
            state.update(|s| {
                s.next_id += 1;
                id = s.next_id;
                s.tracked.push(Rc::new(TrackedSignal { id, signal }));
            });
            id
        });
        on_cleanup(move || {
            if state.is_alive() {
                untrack(|| state.update(|s| s.tracked.retain(|t| t.id() != id)));
            }
        });
        signal
    }

    /// Runs `change` and records what it did to the tracked signals as one
    /// undo step. Nested transactions fold into the outermost one; a change
    /// that leaves everything as it was records nothing.
    ///
    /// Tracked values are snapshotted before `change`; the step's after
    /// snapshot is taken when the step is sealed or read (see the
    /// [module docs](self)).
    pub fn transact<R>(&self, label: impl Into<SharedString>, change: impl FnOnce() -> R) -> R {
        self.record(label.into(), None, change)
    }

    /// Like [`transact`](Self::transact), but merges into the previous step
    /// when that step has the same `key`: a slider drag, typing
    /// into a field, nudging with arrow keys. Undo then reverts the whole run.
    ///
    /// Only the first change of a run snapshots a tracked value; further
    /// changes reuse that snapshot and don't clone the current value. The
    /// after snapshot is taken lazily when the step is sealed or read.
    pub fn transact_merging<R>(
        &self,
        key: impl Into<SharedString>,
        label: impl Into<SharedString>,
        change: impl FnOnce() -> R,
    ) -> R {
        self.record(label.into(), Some(key.into()), change)
    }

    fn record<R>(&self, label: SharedString, merge: Option<SharedString>, change: impl FnOnce() -> R) -> R {
        let state = self.state;
        let mut tracked = Vec::new();
        let mut existing = Vec::new();
        let mut outer = false;
        let mut merging = false;
        // Without telling anyone: what a listener reads now would be taken for
        // the state after the change.
        untrack(|| {
            state.update_if(|s| {
                if s.depth > 0 || s.replaying {
                    s.depth += 1;
                    return false;
                }
                outer = true;
                s.depth += 1;
                if let (Some(key), Some(top)) = (merge.as_ref(), s.undo.last())
                    && top.matches_merge(key)
                {
                    top.clear_after();
                    existing = top.snapshot_ids();
                    merging = true;
                    tracked = s.tracked.clone();
                    return false;
                }
                if let Some(top) = s.undo.last() {
                    top.close();
                }
                tracked = s.tracked.clone();
                false
            });
        });
        let snapshots: Vec<Box<dyn Snapshot>> = if outer {
            tracked
                .iter()
                .filter(|tracked| !merging || !existing.contains(&tracked.id()))
                .filter_map(|tracked| tracked.snapshot())
                .collect()
        } else {
            Vec::new()
        };
        /// Leaves the change if it panics: a depth left raised would make
        /// every later change look nested, and record nothing.
        struct Unwind(Signal<State>);
        impl Drop for Unwind {
            fn drop(&mut self) {
                self.0.update_if(|s| {
                    s.depth -= 1;
                    false
                });
            }
        }
        let unwind = Unwind(state);
        let result = batch(change);
        drop(unwind);
        if !outer {
            return result;
        }
        if merging {
            // It may have been read during the change too.
            untrack(|| state.with_untracked(|s| s.undo.last().inspect(|top| top.clear_after()).is_some()));
            let changed: Vec<_> = snapshots.into_iter().filter(|snapshot| snapshot.changed()).collect();
            if !changed.is_empty() {
                untrack(|| {
                    state.with_untracked(|s| {
                        if let Some(top) = s.undo.last() {
                            for snapshot in changed {
                                top.add_snapshot(snapshot);
                            }
                        }
                    });
                });
            }
        } else {
            let changed: Vec<_> = snapshots.into_iter().filter(|snapshot| snapshot.changed()).collect();
            if !changed.is_empty() {
                self.add(Step::open(label, merge, changed));
            }
        }
        result
    }

    /// Records a step whose undo and redo you supply, for changes outside
    /// tracked signals. `redo` is not run now: make the change yourself.
    /// No tracked values are snapshotted.
    pub fn push(&self, label: impl Into<SharedString>, undo: impl Fn() + 'static, redo: impl Fn() + 'static) {
        if untrack(|| self.state.with_untracked(|s| s.replaying)) {
            return;
        }
        self.add(Step::sealed(label.into(), None, Rc::new(undo), Rc::new(redo)));
    }

    /// Records a custom step like [`push`](Self::push). `undo` reverts the
    /// change and `redo` re-applies it; neither is run now.
    pub fn push_step(
        &self,
        label: impl Into<SharedString>,
        undo: impl Fn() + 'static,
        redo: impl Fn() + 'static,
    ) {
        self.push(label, undo, redo);
    }

    fn add(&self, step: Step) {
        let limit = untrack(|| self.limit.get());
        untrack(|| {
            self.state.update(|s| {
                if let Some(top) = s.undo.last() {
                    top.close();
                }
                s.redo.clear();
                s.undo.push(step);
                let excess = s.undo.len().saturating_sub(limit);
                s.undo.drain(..excess);
            })
        });
    }

    /// Ends merging and captures the step's after snapshot: the next
    /// [`transact_merging`](Self::transact_merging) starts a new step even with
    /// the same key (call it when a drag ends).
    pub fn seal(&self) {
        untrack(|| {
            self.state.with_untracked(|s| {
                if let Some(top) = s.undo.last() {
                    top.close();
                }
            });
        });
    }

    /// Reverts the last step. Returns false if there was none.
    pub fn undo(&self) -> bool {
        self.replay(true)
    }

    /// Re-applies the last undone step. Returns false if there was none.
    pub fn redo(&self) -> bool {
        self.replay(false)
    }

    fn replay(&self, undo: bool) -> bool {
        let state = self.state;
        let step = untrack(|| {
            let mut step = None;
            state.update(|s| {
                if undo && let Some(top) = s.undo.last() {
                    top.ensure_after();
                }
                step = if undo { s.undo.pop() } else { s.redo.pop() };
                s.replaying = step.is_some();
            });
            step
        });
        let Some(step) = step else { return false };
        let label = step.label.clone();
        let (undo_op, redo_op) = step.into_ops();
        // Puts the step where it belongs, also when replaying it panics: then
        // back where it was, so that it can be tried again.
        struct Finish {
            state: Signal<State>,
            step: Option<Step>,
            to_redo: bool,
        }
        impl Drop for Finish {
            fn drop(&mut self) {
                let (step, to_redo) = (self.step.take(), self.to_redo);
                untrack(|| {
                    self.state.update(|s| {
                        s.replaying = false;
                        if to_redo { s.redo.extend(step) } else { s.undo.extend(step) }
                    })
                });
            }
        }
        let op = if undo { undo_op.clone() } else { redo_op.clone() };
        let step = Some(Step::sealed(label, None, undo_op, redo_op));
        let mut finish = Finish { state, step, to_redo: !undo };
        batch(|| op());
        finish.to_redo = undo;
        true
    }

    /// Forgets every step (after saving, or loading another document).
    pub fn clear(&self) {
        untrack(|| {
            self.state.update(|s| {
                s.undo.clear();
                s.redo.clear();
            })
        });
    }

    fn finalize_top(&self) {
        untrack(|| {
            self.state.with_untracked(|s| {
                if let Some(top) = s.undo.last() {
                    top.ensure_after();
                }
            });
        });
    }

    /// Whether there is a step to undo. Reactive.
    pub fn can_undo(&self) -> bool {
        self.finalize_top();
        self.state.with(|s| !s.undo.is_empty())
    }

    /// Whether there is a step to redo. Reactive.
    pub fn can_redo(&self) -> bool {
        self.finalize_top();
        self.state.with(|s| !s.redo.is_empty())
    }

    /// The label of the step [`undo`](Self::undo) would revert. Reactive.
    pub fn undo_label(&self) -> Option<SharedString> {
        self.finalize_top();
        self.state.with(|s| s.undo.last().map(|step| step.label.clone()))
    }

    /// The label of the step [`redo`](Self::redo) would re-apply. Reactive.
    pub fn redo_label(&self) -> Option<SharedString> {
        self.finalize_top();
        self.state.with(|s| s.redo.last().map(|step| step.label.clone()))
    }

    /// Labels of the undoable steps, oldest first. Reactive; for a history panel.
    pub fn steps(&self) -> Vec<SharedString> {
        self.finalize_top();
        self.state.with(|s| s.undo.iter().map(|step| step.label.clone()).collect())
    }

    /// Registers `edit.undo` (mod-z) and `edit.redo` (mod-shift-z, and
    /// ctrl-y off macOS) for this history. While a text field has focus the
    /// keys undo typing in the field instead.
    pub fn commands(&self) {
        let h = *self;
        command::register(
            Command::new("edit.undo", "Undo")
                .category("Edit")
                .keys("mod-z")
                .yield_to_text_input()
                .enabled_when(move || h.can_undo())
                .run(move || _ = h.undo()),
        );
        command::register(
            Command::new("edit.redo", "Redo")
                .category("Edit")
                .keys("mod-shift-z")
                .yield_to_text_input()
                .enabled_when(move || h.can_redo())
                .run(move || _ = h.redo()),
        );
        if !cfg!(target_os = "macos") {
            command::register(
                Command::new("edit.redo-alt", "Redo")
                    .keys("ctrl-y")
                    .yield_to_text_input()
                    .hide_from_palette()
                    .no_automation()
                    .enabled_when(move || h.can_redo())
                    .run(move || _ = h.redo()),
            );
        }
    }

    /// An Undo and a Redo button for a toolbar, named after the step they
    /// would undo or redo. Their ids are `<id>-undo` and `<id>-redo`.
    ///
    /// Both are always there, faded while there is nothing to do, so a second
    /// press on Undo never lands on Redo. A click leaves the keyboard focus
    /// where it was: the keys of a canvas go on working.
    pub fn buttons(&self, id: impl Into<SharedString>) -> Div {
        let (h, id) = (*self, id.into());
        let button =
            |name: &str, icon: Icon, verb: &str, step: Option<SharedString>, run: fn(&Self) -> bool| {
                let label = match &step {
                    Some(step) => tr_with(&format!("{verb} {{step}}"), &[("step", step)]),
                    None => tr(verb.to_owned()),
                };
                crate::ui::icon_button(SharedString::from(format!("{id}-{name}")), icon, label, false)
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .map(|b| match step {
                        Some(_) => b.on_click(move |_, _, _| _ = run(&h)),
                        None => b.opacity(0.35).cursor_default(),
                    })
            };
        div()
            .flex()
            .flex_none()
            .gap_1()
            .child(button("undo", Icon::Undo2, "Undo", self.undo_label(), Self::undo))
            .child(button("redo", Icon::Redo2, "Redo", self.redo_label(), Self::redo))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[test]
    fn a_panic_while_undoing_keeps_the_step() {
        let (_root, (history, n)) = ripplet_reactive::Root::new(|| (UndoHistory::new(), signal(0)));
        let fail = Rc::new(Cell::new(true));
        let failing = fail.clone();
        n.set(1);
        history.push(
            "Set",
            move || {
                assert!(!failing.get(), "on purpose");
                n.set(0)
            },
            move || n.set(1),
        );
        assert!(catch_unwind(AssertUnwindSafe(|| history.undo())).is_err());
        fail.set(false);
        assert!(history.undo(), "it can be tried again");
        assert_eq!(n.get_untracked(), 0);
        assert!(history.redo());
        history.push("More", || {}, || {});
        assert!(history.undo() && history.undo(), "and new steps are recorded");
        assert!(!history.undo());
    }

    #[test]
    fn reading_a_step_while_it_grows_does_not_cut_it_short() {
        let (_root, (history, x)) = ripplet_reactive::Root::new(|| (UndoHistory::new(), signal(0)));
        history.track(x);
        let (_shown, told) = ripplet_reactive::Root::new(|| {
            let told = Rc::new(Cell::new(0));
            let count = told.clone();
            ripplet_reactive::effect(move || {
                history.can_undo();
                count.set(count.get() + 1);
            });
            told
        });
        for to in 1..=3 {
            history.transact_merging("drag", "Drag", || x.set(to));
        }
        assert_eq!(told.get(), 2, "told once, of the new step");
        history.transact("Nothing", || {});
        assert_eq!(told.get(), 2);
        assert!(history.undo());
        assert_eq!(x.get_untracked(), 0);
        assert!(history.redo());
        assert_eq!(x.get_untracked(), 3, "all of the drag");
    }
}
