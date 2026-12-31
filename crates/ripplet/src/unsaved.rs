//! Asking before unsaved work is lost: "Save, Don't save, Cancel", when a
//! document or a window closes, or the app quits or restarts.
//!
//! An app says what its documents are ([`Documents`]) and mounts the
//! question once. Everything that could lose work then goes through the
//! guard:
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # use std::path::PathBuf;
//! use ripplet::gpui::Task;
//! use ripplet::unsaved::{self, Documents, Saved};
//!
//! #[derive(Clone, Copy)]
//! struct Notes {
//!     open: SignalMap<u32, String>,
//!     changed: SignalMap<u32, bool>,
//! }
//!
//! impl Documents for Notes {
//!     type Id = u32;
//!     fn open(&self) -> Vec<u32> {
//!         self.open.keys()
//!     }
//!     fn name(&self, id: &u32) -> String {
//!         format!("Note {id}")
//!     }
//!     fn is_unsaved(&self, id: &u32) -> bool {
//!         self.changed.get(id).unwrap_or(false)
//!     }
//!     fn save(&self, id: &u32) -> Task<Saved> {
//!         let (notes, id, text) = (*self, *id, self.open.get(id));
//!         spawn_ui(async move {
//!             let Some(path) = ripplet::dialogs::save(PathBuf::from("."), None).await else {
//!                 return Saved::Cancelled;
//!             };
//!             match std::fs::write(path, text.unwrap_or_default()) {
//!                 Ok(()) => {
//!                     notes.changed.insert(id, false);
//!                     Saved::Yes
//!                 }
//!                 Err(e) => Saved::Failed(e.to_string()),
//!             }
//!         })
//!     }
//!     fn close(&self, id: &u32) {
//!         self.open.remove(id);
//!     }
//! }
//!
//! fn root() -> Component {
//!     component_with(|window, cx| {
//!         let guard = unsaved::guard(Notes { open: signal_map(), changed: signal_map() });
//!         guard.watch(window, cx); // closing the window asks first
//!         command::register(Command::new("app.quit", "Quit").run(move || guard.quit()));
//!         move |_, _| div().size_full().child(guard.dialog())
//!     })
//! }
//! # fn main() {}
//! ```
//!
//! It can't ask when the system ends the app without asking: quitting from
//! the Mac's Dock, logging out, or a signal. Keep backups for those with
//! [`crash_recovery`](crate::crash_recovery), which writes a last one on the way out.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{App, FontWeight, Task, Window, div, px};

use crate::scheduler::with_app_later;
use crate::ui::{Variant, button, use_theme};
use crate::{Component, Signal, batch, modal, signal, spawn_ui, toast, untrack};

/// How saving went.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Saved {
    /// It is on disk: go on.
    Yes,
    /// The user cancelled, such as in the file dialog. The question stays.
    Cancelled,
    /// It didn't work, and why. Shown as a toast; the question stays.
    Failed(String),
}

/// An app's open documents, for [`guard`].
pub trait Documents: 'static {
    /// Tells documents apart.
    type Id: Clone + PartialEq + 'static;

    /// Every open document.
    fn open(&self) -> Vec<Self::Id>;

    /// What the question calls it.
    fn name(&self, id: &Self::Id) -> String;

    /// Whether closing it now would lose something.
    fn is_unsaved(&self, id: &Self::Id) -> bool;

    /// Saves it, asking where if need be. `Task::ready` if that is done at
    /// once, or a [`spawn_ui`].
    fn save(&self, id: &Self::Id) -> Task<Saved>;

    /// Closes it, whatever is unsaved in it: the user has decided.
    fn close(&self, id: &Self::Id);

    /// Brings it to the front, as the question is about it.
    fn show(&self, _id: &Self::Id) {}

    /// Puts what is still being typed into the document, so it counts as
    /// unsaved. False if that can't be done; tell the user why. The document
    /// is then shown and stays open.
    fn finish_typing(&self, _id: &Self::Id) -> bool {
        true
    }

    /// The user chose "Don't save", and it is final: the document closes or
    /// the app quits now. A backup made by [`crash_recovery`](crate::crash_recovery) is
    /// deleted without this.
    fn discarded(&self, _id: &Self::Id) {}

    /// Work that has to end first, such as files being written: until then
    /// nobody knows what is saved, and quitting would stop it.
    fn busy(&self) -> Option<Task<()>> {
        None
    }
}

type Leave = Rc<dyn Fn(&mut App)>;

/// What happens once the documents are dealt with.
enum Goal<Id> {
    /// These close, one after the other.
    Close(Vec<Id>),
    /// Every document is asked about, and then this runs. Those the user gave
    /// up on stay open until then: a later Cancel loses nothing.
    Leave { given_up: Vec<Id>, then: Leave },
}

impl<Id: Clone> Clone for Goal<Id> {
    fn clone(&self) -> Self {
        match self {
            Goal::Close(ids) => Goal::Close(ids.clone()),
            Goal::Leave { given_up, then } => Goal::Leave { given_up: given_up.clone(), then: then.clone() },
        }
    }
}

struct Question<Id> {
    about: Id,
    name: String,
    goal: Goal<Id>,
}

impl<Id: Clone> Clone for Question<Id> {
    fn clone(&self) -> Self {
        Question { about: self.about.clone(), name: self.name.clone(), goal: self.goal.clone() }
    }
}

/// Guards an app's documents, for the scope that is running. See the
/// [module docs](self).
#[track_caller]
pub fn guard<D: Documents>(documents: D) -> Guard<D> {
    Guard {
        documents: signal(Rc::new(documents)),
        open: signal(false),
        question: signal(None),
        round: signal(0),
        saving: signal(false),
    }
}

fn gave_up<D: Documents>(docs: &D, id: &D::Id) {
    docs.discarded(id);
    crate::crash_recovery::gave_up::<D>(id);
}

/// Asks before unsaved work is lost; made by [`guard`]. `Copy`.
pub struct Guard<D: Documents> {
    documents: Signal<Rc<D>>,
    open: Signal<bool>,
    question: Signal<Option<Question<D::Id>>>,
    /// Counts what was asked for. An answer that arrives after a Cancel, or
    /// after something else was asked for, is about an earlier round.
    round: Signal<u64>,
    saving: Signal<bool>,
}

impl<D: Documents> Clone for Guard<D> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<D: Documents> Copy for Guard<D> {}

impl<D: Documents> std::fmt::Debug for Guard<D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Guard").finish_non_exhaustive()
    }
}

impl<D: Documents> Guard<D> {
    /// Closes a document, asking first if it has unsaved changes.
    pub fn close(&self, id: D::Id) {
        self.close_all([id]);
    }

    /// Closes these documents in order, asking about each unsaved one. A
    /// Cancel keeps that one and those after it.
    pub fn close_all(&self, ids: impl IntoIterator<Item = D::Id>) {
        self.start(Goal::Close(ids.into_iter().collect()));
    }

    /// Quits the app, asking about each unsaved document first.
    pub fn quit(&self) {
        self.leave(|cx| cx.quit());
    }

    /// Like [`quit`](Self::quit), but runs `then`, which ends the app its own
    /// way: starts it again after an update, say. It isn't called if the user
    /// cancels.
    pub fn leave(&self, then: impl Fn(&mut App) + 'static) {
        self.start(Goal::Leave { given_up: Vec::new(), then: Rc::new(then) });
    }

    /// Asks before `window` closes, when it is the app's main one: about every
    /// document, as closing it ends the app. Call it once, where the window's
    /// content is set up.
    pub fn watch(&self, window: &mut Window, cx: &mut App) {
        let guard = *self;
        window.on_window_should_close(cx, move |window, _| guard.may_close(window));
    }

    /// Whether `window` may close now. If not, asks, and closes it when
    /// everything is dealt with. [`watch`](Self::watch) calls this.
    pub fn may_close(&self, window: &mut Window) -> bool {
        if !self.open.is_alive() {
            return true;
        }
        if self.is_asking() {
            return false;
        }
        if untrack(|| self.docs().busy().is_none()) {
            match untrack(|| self.next_unsaved(&[])) {
                Ok(None) => return true,
                // Its typing has to be finished first, and the user was told.
                Err(()) => return false,
                Ok(Some(_)) => {}
            }
        }
        let window = window.window_handle();
        self.leave(move |cx| _ = window.update(cx, |_, window, _| window.remove_window()));
        false
    }

    /// Whether the question is on screen.
    pub fn is_asking(&self) -> bool {
        self.open.get_untracked()
    }

    /// Answers the question on screen with "Save".
    pub fn save(&self) {
        let guard = *self;
        let Some(q) = self.asked().filter(|_| !self.saving.get_untracked()) else { return };
        let round = self.round.get_untracked();
        let saving = untrack(|| self.docs().save(&q.about));
        self.saving.set(true);
        spawn_ui(async move {
            let saved = saving.await;
            if !guard.is_current(round) {
                return;
            }
            guard.saving.set(false);
            match saved {
                // Asks again about what was typed while it was saving.
                Saved::Yes => guard.go_on(match q.goal {
                    Goal::Close(rest) => Goal::Close([q.about].into_iter().chain(rest).collect()),
                    leave => leave,
                }),
                Saved::Cancelled => {}
                Saved::Failed(why) => _ = toast::error(why),
            }
        })
        .detach();
    }

    /// Answers the question on screen with "Don't save".
    pub fn discard(&self) {
        let Some(q) = self.asked() else { return };
        let goal = match q.goal {
            Goal::Close(ids) => {
                let docs = self.docs();
                untrack(|| {
                    gave_up(&*docs, &q.about);
                    docs.close(&q.about);
                });
                Goal::Close(ids)
            }
            Goal::Leave { mut given_up, then } => {
                given_up.push(q.about);
                Goal::Leave { given_up, then }
            }
        };
        self.go_on(goal);
    }

    /// Answers the question on screen with "Cancel": nothing closes.
    pub fn cancel(&self) {
        batch(|| {
            self.next_round();
            self.open.set(false);
            self.question.set_always(None);
        });
    }

    /// The question. Mount it once, at the root.
    #[track_caller]
    pub fn dialog(&self) -> Component {
        let guard = *self;
        modal(self.open, "Unsaved changes", move || {
            let t = use_theme();
            let Some(q) = guard.question.get() else { return div() };
            let how = if matches!(q.goal, Goal::Close(_)) { "close it" } else { "quit" };
            let saving = guard.saving.get();
            div()
                .w(px(400.))
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(gpui::text!(format!("Save changes to “{}”?", q.name))),
                )
                .child(
                    div()
                        .text_color(t.muted)
                        .child(gpui::text!(format!("They will be lost if you {how} without saving."))),
                )
                .child(
                    div()
                        .flex()
                        // Drawn from the right: Tab, and Enter at once, start at the answer that
                        // loses nothing.
                        .flex_row_reverse()
                        .gap_2()
                        .pt_2()
                        .child(
                            button("unsaved-save", if saving { "Saving…" } else { "Save" }, Variant::Primary)
                                .on_click(move |_, _, _| guard.save()),
                        )
                        .child(
                            button("unsaved-cancel", "Cancel", Variant::Ghost)
                                .on_click(move |_, _, _| guard.cancel()),
                        )
                        .child(
                            button("unsaved-discard", "Don't save", Variant::Danger)
                                .on_click(move |_, _, _| guard.discard()),
                        ),
                )
        })
    }

    fn docs(&self) -> Rc<D> {
        self.documents.get_untracked()
    }

    /// The question, unless Escape or a click beside it closed it.
    fn asked(&self) -> Option<Question<D::Id>> {
        self.question.get_untracked().filter(|_| self.is_asking())
    }

    fn next_round(&self) {
        self.round.update(|n| *n += 1);
        self.saving.set(false);
    }

    /// Whether the answer to `round` still counts.
    fn is_current(&self, round: u64) -> bool {
        self.round.is_alive() && self.round.get_untracked() == round && self.is_asking()
    }

    fn start(&self, goal: Goal<D::Id>) {
        self.next_round();
        let Some(busy) = untrack(|| self.docs().busy()) else { return self.go_on(goal) };
        let (guard, round) = (*self, self.round.get_untracked());
        spawn_ui(async move {
            busy.await;
            // Unless something else was asked for meanwhile.
            if guard.round.is_alive() && guard.round.get_untracked() == round {
                guard.start(goal);
            }
        })
        .detach();
    }

    /// The first unsaved document that isn't in `given_up`. Err if one has
    /// typing that can't be finished: it is shown, and nothing closes.
    fn next_unsaved(&self, given_up: &[D::Id]) -> Result<Option<D::Id>, ()> {
        let docs = self.docs();
        let ids: Vec<_> = docs.open().into_iter().filter(|id| !given_up.contains(id)).collect();
        if let Some(stuck) = ids.iter().find(|id| !docs.finish_typing(id)) {
            docs.show(stuck);
            return Err(());
        }
        Ok(ids.into_iter().find(|id| docs.is_unsaved(id)))
    }

    /// Does what can be done without asking, and asks if there is more.
    fn go_on(&self, goal: Goal<D::Id>) {
        let docs = self.docs();
        let ask = untrack(|| match goal {
            Goal::Close(ids) => {
                let mut ids = ids.into_iter();
                while let Some(id) = ids.next() {
                    if !docs.open().contains(&id) {
                        continue;
                    }
                    if !docs.finish_typing(&id) {
                        docs.show(&id);
                        return None;
                    }
                    if docs.is_unsaved(&id) {
                        return Some((id, Goal::Close(ids.collect())));
                    }
                    docs.close(&id);
                }
                None
            }
            Goal::Leave { given_up, then } => match self.next_unsaved(&given_up) {
                Ok(Some(id)) => Some((id, Goal::Leave { given_up, then })),
                Ok(None) => {
                    given_up.iter().for_each(|id| gave_up(&*docs, id));
                    // The app is busy running whatever called this.
                    with_app_later(move |cx| then(cx));
                    None
                }
                Err(()) => None,
            },
        });
        let Some((about, goal)) = ask else { return self.cancel() };
        batch(|| {
            self.next_round();
            untrack(|| docs.show(&about));
            let name = untrack(|| docs.name(&about));
            self.question.set_always(Some(Question { about, name, goal }));
            self.open.set(true);
        });
    }
}
