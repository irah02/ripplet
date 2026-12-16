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
//! with [`UndoHistory::push`].
//!
//! Tracked values are cloned on each transaction: keep big documents in
//! `Rc`/`Arc`-shared structures so clones are cheap.

use std::rc::Rc;

use gpui::SharedString;
use ripplet_reactive::{Signal, batch, on_cleanup, signal, untrack};

use crate::command::{self, Command};

type Op = Rc<dyn Fn()>;

struct Step {
    label: SharedString,
    merge: Option<SharedString>,
    undo: Op,
    redo: Op,
}

trait Tracked {
    fn id(&self) -> u64;
    /// Captures the current value; the returned closure reports the change
    /// since then, as (restore before, restore after), if any.
    fn snapshot(&self) -> Box<dyn FnOnce() -> Option<(Op, Op)>>;
}

struct TrackedSignal<T: 'static> {
    id: u64,
    signal: Signal<T>,
}

impl<T: Clone + PartialEq + 'static> Tracked for TrackedSignal<T> {
    fn id(&self) -> u64 {
        self.id
    }

    fn snapshot(&self) -> Box<dyn FnOnce() -> Option<(Op, Op)>> {
        let s = self.signal;
        let before = s.is_alive().then(|| s.get_untracked());
        Box::new(move || {
            let before = before?;
            if !s.is_alive() {
                return None;
            }
            let after = s.get_untracked();
            (before != after).then(|| {
                let restore = |v: T| -> Op { Rc::new(move || s.set(v.clone())) };
                (restore(before), restore(after))
            })
        })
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
    pub fn transact<R>(&self, label: impl Into<SharedString>, change: impl FnOnce() -> R) -> R {
        self.record(label.into(), None, change)
    }

    /// Like [`transact`](Self::transact), but merges into the previous step
    /// when that step has the same `key`: a slider drag, typing into a
    /// field, nudging with arrow keys. Undo then reverts the whole run.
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
        let (outer, tracked) = untrack(|| {
            let mut out = (false, Vec::new());
            state.update(|s| {
                out.0 = s.depth == 0 && !s.replaying;
                s.depth += 1;
                if out.0 {
                    out.1 = s.tracked.clone();
                }
            });
            out
        });
        let snapshots: Vec<_> = tracked.iter().map(|t| t.snapshot()).collect();
        let result = batch(change);
        untrack(|| state.update(|s| s.depth -= 1));
        if outer {
            let changes: Vec<(Op, Op)> = snapshots.into_iter().filter_map(|finish| finish()).collect();
            if !changes.is_empty() {
                let changes = Rc::new(changes);
                let (u, r) = (changes.clone(), changes);
                let undo: Op = Rc::new(move || u.iter().for_each(|(before, _)| before()));
                let redo: Op = Rc::new(move || r.iter().for_each(|(_, after)| after()));
                self.add(Step { label, merge, undo, redo });
            }
        }
        result
    }

    /// Records a step whose undo and redo you supply, for changes outside
    /// tracked signals. `redo` is not run now: make the change yourself.
    pub fn push(&self, label: impl Into<SharedString>, undo: impl Fn() + 'static, redo: impl Fn() + 'static) {
        if untrack(|| self.state.with(|s| s.replaying)) {
            return;
        }
        self.add(Step { label: label.into(), merge: None, undo: Rc::new(undo), redo: Rc::new(redo) });
    }

    fn add(&self, step: Step) {
        let limit = untrack(|| self.limit.get());
        untrack(|| {
            self.state.update(|s| {
                s.redo.clear();
                let mergeable =
                    step.merge.is_some() && s.undo.last().is_some_and(|top| top.merge == step.merge);
                if mergeable {
                    let top = s.undo.pop().expect("checked");
                    let (top_undo, new_undo) = (top.undo, step.undo);
                    let (top_redo, new_redo) = (top.redo, step.redo);
                    s.undo.push(Step {
                        label: step.label,
                        merge: step.merge,
                        // Undo the newer change first, then the older one.
                        undo: Rc::new(move || {
                            new_undo();
                            top_undo();
                        }),
                        redo: Rc::new(move || {
                            top_redo();
                            new_redo();
                        }),
                    });
                } else {
                    s.undo.push(step);
                }
                let excess = s.undo.len().saturating_sub(limit);
                s.undo.drain(..excess);
            })
        });
    }

    /// Ends merging: the next [`transact_merging`](Self::transact_merging)
    /// starts a new step even with the same key (call it when a drag ends).
    pub fn seal(&self) {
        untrack(|| self.state.update(|s| s.undo.last_mut().into_iter().for_each(|top| top.merge = None)));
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
                step = if undo { s.undo.pop() } else { s.redo.pop() };
                s.replaying = step.is_some();
            });
            step
        });
        let Some(mut step) = step else { return false };
        batch(|| if undo { (step.undo)() } else { (step.redo)() });
        step.merge = None;
        untrack(|| {
            state.update(|s| {
                s.replaying = false;
                if undo { s.redo.push(step) } else { s.undo.push(step) }
            })
        });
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

    /// Whether there is a step to undo. Reactive.
    pub fn can_undo(&self) -> bool {
        self.state.with(|s| !s.undo.is_empty())
    }

    /// Whether there is a step to redo. Reactive.
    pub fn can_redo(&self) -> bool {
        self.state.with(|s| !s.redo.is_empty())
    }

    /// The label of the step [`undo`](Self::undo) would revert. Reactive.
    pub fn undo_label(&self) -> Option<SharedString> {
        self.state.with(|s| s.undo.last().map(|step| step.label.clone()))
    }

    /// The label of the step [`redo`](Self::redo) would re-apply. Reactive.
    pub fn redo_label(&self) -> Option<SharedString> {
        self.state.with(|s| s.redo.last().map(|step| step.label.clone()))
    }

    /// Labels of the undoable steps, oldest first. Reactive; for a history panel.
    pub fn steps(&self) -> Vec<SharedString> {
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
}
