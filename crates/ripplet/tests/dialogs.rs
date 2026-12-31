//! Dialogs that close with what they are about and fit the window, the window
//! of a running job, and what is said about mistakes in a layout.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{
    check_layout, click, exists, mount, mount_app, press, screen_reader, settle, type_text, warnings,
};
use ripplet::{Cancelled, JobError};

#[gpui::test]
fn a_dialog_closes_with_what_it_is_about(cx: &mut TestAppContext) {
    let (open, about, active) = (signal(false), signal(None), signal(Some(1)));
    let cx = mount_app(cx, move || {
        component(move || {
            close_when(open, move || about.get() != active.get());
            move |_, _| div().size_full().child(modal(open, "Rename", || div().child("…")))
        })
    });
    about.set(Some(1));
    open.set(true);
    assert!(exists(cx, "modal"));
    active.set(Some(2));
    assert!(!exists(cx, "modal"), "another one is in front");
    active.set(Some(1));
    assert!(!exists(cx, "modal"), "it doesn't come back by itself");
    open.set(true);
    assert!(exists(cx, "modal"));
    active.set(None);
    assert!(!exists(cx, "modal"));
}

#[gpui::test]
fn a_tall_dialog_scrolls_inside_a_small_window(cx: &mut TestAppContext) {
    let (open, pressed) = (signal(true), signal(false));
    let cx = mount_app(cx, move || {
        component(move || {
            move |_, _| {
                div().size_full().child(wide_modal(open, "Settings", 900., move || {
                    div().flex().flex_col().child(div().h(px(700.)).w(px(800.)).flex_none()).child(
                        ui::button("ok", "OK", Variant::Primary).on_click(move |_, _, _| pressed.set(true)),
                    )
                }))
            }
        })
    });
    let sizes = [(1280., 1000.), (640., 480.), (400., 300.)];
    assert_eq!(check_layout(cx, &sizes, &[]), [], "the dialog is inside each");
    cx.simulate_resize(gpui::size(px(1280.), px(1000.)));
    settle(cx);
    assert_eq!(check_layout(cx, &[(1280., 1000.)], &["ok"]), [], "with room, all of it shows");
    cx.simulate_resize(gpui::size(px(640.), px(480.)));
    settle(cx);
    assert!(cx.debug_bounds("ok").unwrap().top() > px(480.));
    let over = cx.debug_bounds("modal").unwrap().center();
    cx.simulate_event(gpui::ScrollEvent {
        position: over,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-2000.))),
        ..Default::default()
    });
    settle(cx);
    let (button, card) = (cx.debug_bounds("ok").unwrap(), cx.debug_bounds("modal").unwrap());
    assert!(button.bottom() < card.bottom() && button.top() > card.top(), "{button:?} in {card:?}");
    click(cx, "ok");
    assert!(pressed.get_untracked());
}

#[gpui::test]
fn a_dialog_may_close_while_one_of_its_fields_is_in_use(cx: &mut TestAppContext) {
    let (open, color, size) = (signal(false), signal(hsla(0., 1., 0.5, 1.)), signal(4f32));
    let cx = mount_app(cx, move || {
        component(move || {
            move |_, _| {
                div().size_full().child(ui::button("page", "Page", Variant::Ghost)).child(modal(
                    open,
                    "Look",
                    move || {
                        div()
                            .w(px(300.))
                            .child(color_picker("brush", color))
                            .child(number_field("size", size))
                    },
                ))
            }
        })
    });
    // Only the window in front tells of focus that comes and goes.
    cx.update(|window, _| window.activate_window());
    // Something on the page has the focus, and gets it back.
    press(cx, "tab");
    for tabs in 0..9 {
        open.set(true);
        settle(cx);
        for _ in 0..tabs {
            press(cx, "tab");
        }
        type_text(cx, "7");
        press(cx, "escape escape");
        settle(cx);
        assert!(!exists(cx, "modal"), "after {tabs} tabs");
    }
}

type Ended = Rc<RefCell<Vec<Result<u32, JobError>>>>;

fn with_job(cx: &mut TestAppContext) -> (&mut gpui::VisualTestContext, Job, Ended) {
    let slot: Rc<RefCell<Option<Job>>> = Rc::default();
    let give = slot.clone();
    let cx = mount_app(cx, move || {
        component(move || {
            let job = job();
            *give.borrow_mut() = Some(job);
            move |_, _| div().size_full().child(job.dialog())
        })
    });
    let job = slot.borrow().unwrap();
    (cx, job, Ended::default())
}

fn note(ended: &Ended) -> impl FnOnce(Result<u32, JobError>) + 'static {
    let ended = ended.clone();
    move |result| ended.borrow_mut().push(result)
}

#[gpui::test]
fn a_job_shows_itself_and_hands_over_its_result(cx: &mut TestAppContext) {
    let (cx, job, ended) = with_job(cx);
    assert!(job.run(
        "Counting",
        |ctx| {
            ctx.progress(0.5);
            Ok(3)
        },
        note(&ended)
    ));
    assert!(job.running());
    assert!(!job.run("Another", |_| Ok(4), note(&ended)), "one at a time");
    // Drawn before the test lets anything run in the background.
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("modal").is_some());
    settle(cx);
    assert_eq!(*ended.borrow(), [Ok(3)]);
    assert!(!job.running() && !exists(cx, "modal"));

    ended.borrow_mut().clear();
    job.run("Failing", |_| Err("The disk is full".into()), note(&ended));
    settle(cx);
    assert_eq!(*ended.borrow(), [Err(JobError::Failed("The disk is full".into()))]);
}

#[gpui::test]
fn cancelling_a_job_ends_it_once(cx: &mut TestAppContext) {
    let (cx, job, ended) = with_job(cx);
    let seen = Arc::new(AtomicBool::new(false));
    for press_escape in [false, true] {
        let seen = seen.clone();
        job.run(
            "Counting",
            move |ctx| {
                seen.store(!ctx.cancelled(), Ordering::SeqCst);
                Ok(1)
            },
            note(&ended),
        );
        if press_escape {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.simulate_keystrokes("escape");
        } else {
            job.cancel();
        }
        settle(cx);
        assert!(!job.running() && !exists(cx, "modal"));
    }
    assert_eq!(*ended.borrow(), [Err(JobError::Cancelled), Err(JobError::Cancelled)]);
    assert!(!seen.load(Ordering::SeqCst), "cancelled work doesn't go on");
}

#[gpui::test]
fn work_may_say_it_is_past_cancelling(cx: &mut TestAppContext) {
    cx.update(ripplet::init);
    let handle = task(|ctx: TaskCtx| {
        ctx.commit().ok()?;
        ctx.commit().expect("again is no mistake");
        Some(ctx.cancelled())
    });
    cx.run_until_parked();
    assert_eq!(handle.result(), Some(false));

    assert_eq!(String::from(Cancelled), "Cancelled");
}

#[gpui::test]
fn a_component_that_goes_takes_its_job_along(cx: &mut TestAppContext) {
    let shown = signal(true);
    let ended = Ended::default();
    let slot: Rc<RefCell<Option<Job>>> = Rc::default();
    let give = slot.clone();
    let cx = mount_app(cx, move || {
        component(move || {
            move |_, _| {
                let give = give.clone();
                div().size_full().children(shown.get().then(|| {
                    component(move || {
                        let job = job();
                        *give.borrow_mut() = Some(job);
                        move |_, _| div().child(job.dialog())
                    })
                }))
            }
        })
    });
    let job = slot.borrow().unwrap();
    job.run("Counting", |_| Ok(1), note(&ended));
    shown.set(false);
    // Gone before the work begins.
    cx.update(|window, cx| window.draw(cx).clear(cx));
    settle(cx);
    assert_eq!(*ended.borrow(), []);
}

fn field_of(name: &'static str) -> Component {
    component(move || {
        let text = signal(String::new());
        move |_, _| div().w(px(100.)).child(text_input(text).aria_label(name))
    })
}

#[gpui::test]
fn two_components_with_one_key_are_told_of(cx: &mut TestAppContext) {
    let same = signal(false);
    let cx = mount(cx, move || {
        component(move || {
            move |_, _| {
                let twin = if same.get() { 1u64 } else { 2 };
                div()
                    .size_full()
                    .child(field_of("a").key(("row", 1u64)))
                    .child(field_of("b").key(("row", twin)))
                    // The same key elsewhere is fine.
                    .child(div().id("other").child(field_of("c").key(("row", 1u64))))
            }
        })
    });
    settle(cx);
    assert_eq!(warnings(), Vec::<String>::new());
    same.set(true);
    settle(cx);
    let told = warnings();
    assert_eq!(told.len(), 1, "{told:#?}");
    assert!(told[0].contains("row-1") && told[0].contains("dialogs.rs"), "{told:#?}");
}

#[gpui::test]
fn a_layout_that_does_not_fit_is_told_of(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        component(|| {
            |_, _| {
                div().size_full().child(ui::button("wide", "Wide", Variant::Ghost).w(px(500.))).child(
                    div()
                        .id("bare")
                        .debug_selector(|| "bare".into())
                        .w(px(20.))
                        .h(px(20.))
                        .role(gpui::Role::Button)
                        .on_click(|_, _, _| {}),
                )
            }
        })
    });
    let size = cx.update(|window, _| window.viewport_size());
    let said: Vec<_> = check_layout(cx, &[(800., 600.), (400., 600.)], &["wide", "bare", "gone"])
        .iter()
        .map(|p| p.to_string())
        .collect();
    assert_eq!(said.iter().filter(|s| s.contains("`gone` isn't there")).count(), 2, "{said:#?}");
    assert_eq!(said.iter().filter(|s| s.contains("clickable Button has no name")).count(), 2, "{said:#?}");
    let out: Vec<_> = said.iter().filter(|s| s.contains("`wide`")).collect();
    assert_eq!(out, ["at 400×600: `wide` reaches 100 pixels out at the right"]);
    assert_eq!(said.len(), 5);
    assert_eq!(cx.update(|window, _| window.viewport_size()), size);
    assert!(!screen_reader(cx).is_empty());
}
