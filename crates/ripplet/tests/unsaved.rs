//! `unsaved::guard`: nothing unsaved is lost without asking.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{Task, TestAppContext, VisualTestContext};
use ripplet::prelude::*;
use ripplet::testing::{click, exists, mount, press, settle};
use ripplet::unsaved::{Documents, Guard, Saved, guard};

#[derive(Clone, Copy)]
struct Docs {
    open: Signal<Vec<u32>>,
    unsaved: Signal<Vec<u32>>,
    log: Signal<Vec<String>>,
    /// What saving gives. None: it waits.
    saves: Signal<Option<Saved>>,
    writing: Signal<bool>,
    stuck: Signal<Option<u32>>,
}

impl Docs {
    fn say(&self, what: &str, id: &u32) {
        self.log.update(|l| l.push(format!("{what} {id}")));
    }
    fn took(&self) -> String {
        let mut took = String::new();
        self.log.update(|l| took = std::mem::take(l).join(", "));
        took
    }
}

async fn until(ready: impl Fn() -> bool) {
    while !ready() {
        sleep(std::time::Duration::from_millis(1)).await;
    }
}

impl Documents for Docs {
    type Id = u32;
    fn open(&self) -> Vec<u32> {
        self.open.get()
    }
    fn name(&self, id: &u32) -> String {
        format!("doc {id}")
    }
    fn is_unsaved(&self, id: &u32) -> bool {
        self.unsaved.with(|u| u.contains(id))
    }
    fn save(&self, id: &u32) -> Task<Saved> {
        let (docs, id) = (*self, *id);
        docs.say("save", &id);
        spawn_local(async move {
            until(|| docs.saves.with_untracked(|s| s.is_some())).await;
            let saved = docs.saves.get_untracked().unwrap();
            if saved == Saved::Yes {
                docs.unsaved.update(|u| u.retain(|d| *d != id));
            }
            saved
        })
    }
    fn close(&self, id: &u32) {
        self.say("close", id);
        self.open.update(|o| o.retain(|d| d != id));
    }
    fn finish_typing(&self, id: &u32) -> bool {
        self.stuck.get() != Some(*id)
    }
    fn show(&self, id: &u32) {
        self.say("show", id);
    }
    fn discarded(&self, id: &u32) {
        self.say("discarded", id);
    }
    fn busy(&self) -> Option<Task<()>> {
        let writing = self.writing;
        writing.get().then(|| spawn_local(until(move || !writing.get_untracked())))
    }
}

/// Documents 1 to 4; 2 and 3 are unsaved.
fn setup(cx: &mut TestAppContext) -> (&mut VisualTestContext, Docs, Guard<Docs>) {
    let slot = Rc::new(RefCell::new(None));
    let out = slot.clone();
    let cx = mount(cx, move || {
        component_with(move |window, cx| {
            let docs = Docs {
                open: signal(vec![1, 2, 3, 4]),
                unsaved: signal(vec![2, 3]),
                log: signal(vec![]),
                saves: signal(Some(Saved::Yes)),
                writing: signal(false),
                stuck: signal(None),
            };
            let guard = guard(docs);
            guard.watch(window, cx);
            *out.borrow_mut() = Some((docs, guard));
            move |_, _| div().size_full().child(guard.dialog())
        })
    });
    let (docs, guard) = slot.borrow().unwrap();
    (cx, docs, guard)
}

/// `leave`, and whether it was let go.
fn leave(guard: Guard<Docs>) -> Rc<Cell<u32>> {
    let left = Rc::new(Cell::new(0));
    let l = left.clone();
    guard.leave(move |_| l.set(l.get() + 1));
    left
}

#[gpui::test]
fn closing_asks_about_each_unsaved_document(cx: &mut TestAppContext) {
    let (cx, docs, guard) = setup(cx);
    guard.close(1);
    assert_eq!((docs.took().as_str(), guard.is_asking()), ("close 1", false));
    guard.close_all([1, 2, 3, 4]);
    settle(cx);
    assert_eq!(docs.took(), "show 2");
    click(cx, "unsaved-save");
    settle(cx);
    assert_eq!(docs.took(), "save 2, close 2, show 3");
    click(cx, "unsaved-discard");
    settle(cx);
    assert_eq!(docs.took(), "discarded 3, close 3, close 4");
    assert!(!guard.is_asking() && !exists(cx, "unsaved-save"));
}

#[gpui::test]
fn cancel_keeps_everything_even_what_was_given_up(cx: &mut TestAppContext) {
    let (cx, docs, guard) = setup(cx);
    for escape in [false, true] {
        let left = leave(guard);
        settle(cx);
        click(cx, "unsaved-discard");
        settle(cx);
        assert_eq!(docs.took(), "show 2, show 3");
        if escape {
            press(cx, "escape")
        } else {
            click(cx, "unsaved-cancel")
        }
        settle(cx);
        assert_eq!((left.get(), docs.took().as_str(), guard.is_asking()), (0, "", false));
        assert_eq!(docs.open.get_untracked(), [1, 2, 3, 4]);
    }
    let left = leave(guard);
    settle(cx);
    click(cx, "unsaved-discard");
    settle(cx);
    click(cx, "unsaved-save");
    settle(cx);
    assert_eq!((left.get(), docs.took().as_str()), (1, "show 2, show 3, save 3, discarded 2"));
}

#[gpui::test]
fn a_save_that_does_not_happen_keeps_the_question(cx: &mut TestAppContext) {
    let (cx, docs, guard) = setup(cx);
    let left = leave(guard);
    for saved in [Saved::Cancelled, Saved::Failed("disk full".into())] {
        docs.saves.set(Some(saved));
        settle(cx);
        click(cx, "unsaved-save");
        settle(cx);
        assert!(guard.is_asking() && left.get() == 0);
    }
    assert_eq!(docs.took(), "show 2, save 2, save 2");
}

#[gpui::test]
fn an_answer_that_comes_after_cancel_does_nothing(cx: &mut TestAppContext) {
    let (cx, docs, guard) = setup(cx);
    docs.saves.set(None);
    let left = leave(guard);
    settle(cx);
    click(cx, "unsaved-save");
    click(cx, "unsaved-save");
    settle(cx);
    assert_eq!(docs.took(), "show 2, save 2", "it is being saved once");
    click(cx, "unsaved-cancel");
    settle(cx);
    guard.close(3); // another question, which the old answer isn't for
    docs.saves.set(Some(Saved::Yes));
    cx.executor().advance_clock(std::time::Duration::from_millis(5));
    settle(cx);
    assert_eq!((left.get(), docs.took().as_str(), guard.is_asking()), (0, "show 3", true));
}

#[gpui::test]
fn typing_that_cannot_be_finished_keeps_the_app_open(cx: &mut TestAppContext) {
    let (cx, docs, guard) = setup(cx);
    docs.stuck.set(Some(4));
    let left = leave(guard);
    guard.close(4);
    settle(cx);
    assert_eq!((left.get(), docs.took().as_str(), guard.is_asking()), (0, "show 4, show 4", false));
}

#[gpui::test]
fn quitting_waits_for_files_being_written(cx: &mut TestAppContext) {
    let (cx, docs, guard) = setup(cx);
    docs.unsaved.set(vec![]);
    docs.writing.set(true);
    let left = leave(guard);
    settle(cx);
    assert_eq!(left.get(), 0);
    docs.writing.set(false);
    cx.executor().advance_clock(std::time::Duration::from_millis(5));
    settle(cx);
    assert_eq!(left.get(), 1);
}

#[gpui::test]
fn closing_the_window_asks_first(cx: &mut TestAppContext) {
    let (cx, docs, guard) = setup(cx);
    assert!(!cx.simulate_close());
    settle(cx);
    assert!(guard.is_asking() && !cx.simulate_close());
    click(cx, "unsaved-save");
    settle(cx);
    assert_eq!(cx.windows().len(), 1);
    assert_eq!(docs.took(), "show 2, save 2, show 3");
    guard.discard();
    assert_eq!(docs.took(), "discarded 3");
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 0);
}

#[gpui::test]
fn a_screen_reader_says_the_question(cx: &mut TestAppContext) {
    let (cx, _, guard) = setup(cx);
    guard.close(2);
    settle(cx);
    let all = ripplet::testing::screen_reader(cx);
    let says = |text: &str| all.iter().any(|s| s.value == text);
    assert!(
        says("Save changes to “doc 2”?") && says("They will be lost if you close it without saving."),
        "{all:#?}"
    );
}

#[gpui::test]
fn enter_at_once_saves(cx: &mut TestAppContext) {
    let (cx, docs, guard) = setup(cx);
    guard.close(2);
    settle(cx);
    press(cx, "enter");
    settle(cx);
    assert_eq!(docs.took(), "show 2, save 2, close 2");
}
