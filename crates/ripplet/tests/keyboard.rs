//! Keyboard access: Tab order, activation keys, arrow keys and dialog focus.

use std::cell::Cell;
use std::rc::Rc;

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{exists, mount_app, press};

type Slot<T> = Rc<Cell<Option<T>>>;

/// Shares a value created inside a component with the test.
fn slot<T: Copy + 'static>() -> (Slot<T>, Slot<T>) {
    let a: Rc<Cell<Option<T>>> = Rc::default();
    (a.clone(), a)
}

#[gpui::test]
fn tab_reaches_each_control_and_space_or_enter_activates_it(cx: &mut TestAppContext) {
    let (state, state2) = slot::<(Signal<bool>, Signal<bool>, Signal<u32>)>();
    let cx = mount_app(cx, move || {
        component(move || {
            let agree = signal(false);
            let on = signal(false);
            let clicks = signal(0u32);
            state2.set(Some((agree, on, clicks)));
            move |_, _| {
                div().size_full().child(checkbox("agree", agree, "Agree")).child(switch("on", on)).child(
                    ui::button("go", "Go", Variant::Primary)
                        .on_click(move |_, _, _| clicks.update(|n| *n += 1)),
                )
            }
        })
    });
    let (agree, on, clicks) = state.get().unwrap();

    press(cx, "tab space");
    assert!(agree.get_untracked(), "first Tab focuses the checkbox; Space toggles it");
    press(cx, "tab enter");
    assert!(on.get_untracked(), "second Tab focuses the switch; Enter toggles it");
    press(cx, "tab space space");
    assert_eq!(clicks.get_untracked(), 2, "third Tab focuses the button");
    press(cx, "shift-tab shift-tab space");
    assert!(!agree.get_untracked(), "Shift-Tab goes back to the checkbox");
}

#[gpui::test]
fn segmented_is_one_tab_stop_moved_by_arrows(cx: &mut TestAppContext) {
    let (state, state2) = slot::<(Signal<u8>, Signal<bool>)>();
    let cx = mount_app(cx, move || {
        component(move || {
            let size = signal(1u8);
            let after = signal(false);
            state2.set(Some((size, after)));
            move |_, _| {
                div()
                    .size_full()
                    .child(segmented("size", size, [(0u8, "S"), (1, "M"), (2, "L")]))
                    .child(checkbox("after", after, "After"))
            }
        })
    });
    let (size, after) = state.get().unwrap();

    press(cx, "tab right");
    assert_eq!(size.get_untracked(), 2);
    press(cx, "right");
    assert_eq!(size.get_untracked(), 2, "stops at the last option");
    press(cx, "home");
    assert_eq!(size.get_untracked(), 0);
    press(cx, "tab space");
    assert!(after.get_untracked(), "the options aren't Tab stops of their own");
}

#[gpui::test]
fn select_steps_while_closed_and_picks_while_open(cx: &mut TestAppContext) {
    let (state, state2) = slot::<Signal<u8>>();
    let cx = mount_app(cx, move || {
        component(move || {
            let plan = signal(0u8);
            state2.set(Some(plan));
            move |_, _| {
                div().size_full().child(select(
                    "plan",
                    plan,
                    vec![(0u8, "Hobby".into()), (1, "Pro".into()), (2, "Team".into())],
                ))
            }
        })
    });
    let plan = state.get().unwrap();

    press(cx, "tab down");
    assert_eq!(plan.get_untracked(), 1, "Down steps the value while closed");
    assert!(!exists(cx, "plan-item-0"), "stepping doesn't open the list");

    press(cx, "space");
    assert!(exists(cx, "plan-item-0"), "Space opens the list");
    press(cx, "up up");
    assert_eq!(plan.get_untracked(), 1, "arrows move the highlight, not the value, while open");
    press(cx, "enter");
    assert_eq!(plan.get_untracked(), 0, "Enter picks the highlighted option");
    assert!(!exists(cx, "plan-item-0"), "and closes the list");

    press(cx, "space down escape");
    assert_eq!(plan.get_untracked(), 0, "Escape closes without picking");
    assert!(!exists(cx, "plan-item-0"));
}

#[gpui::test]
fn dialog_takes_focus_traps_tab_and_gives_focus_back(cx: &mut TestAppContext) {
    let (state, state2) = slot::<(Signal<bool>, Signal<u32>, Signal<u32>)>();
    let cx = mount_app(cx, move || {
        component(move || {
            let open = signal(false);
            let first = signal(0u32);
            let second = signal(0u32);
            state2.set(Some((open, first, second)));
            move |_, _| {
                div()
                    .size_full()
                    .child(ui::button("open", "Open", Variant::Ghost).on_click(move |_, _, _| open.set(true)))
                    .child(modal(open, "Dialog", move || {
                        div()
                            .child(
                                ui::button("one", "One", Variant::Ghost)
                                    .on_click(move |_, _, _| first.update(|n| *n += 1)),
                            )
                            .child(
                                ui::button("two", "Two", Variant::Ghost)
                                    .on_click(move |_, _, _| second.update(|n| *n += 1)),
                            )
                    }))
            }
        })
    });
    let (open, first, second) = state.get().unwrap();

    press(cx, "tab enter");
    assert!(open.get_untracked() && exists(cx, "modal"), "Enter on the page button opens the dialog");

    press(cx, "space");
    assert_eq!(first.get_untracked(), 1, "focus moved to the dialog's first button");
    press(cx, "tab space");
    assert_eq!(second.get_untracked(), 1);
    press(cx, "tab space");
    assert_eq!(first.get_untracked(), 2, "Tab wraps inside the dialog");
    press(cx, "shift-tab space");
    assert_eq!(second.get_untracked(), 2, "Shift-Tab wraps backwards");

    press(cx, "escape");
    assert!(!open.get_untracked());
    press(cx, "space");
    assert!(open.get_untracked(), "focus returned to the button that opened the dialog");
}

#[gpui::test]
fn a_failed_submit_focuses_the_first_invalid_field(cx: &mut TestAppContext) {
    let (name, email, age) = (signal("Ada".to_string()), signal(String::new()), signal(String::new()));
    let sent = signal(0);
    let cx = ripplet::testing::mount(cx, move || {
        component(move || {
            let form = form();
            let name = form.field(name, [rules::required("Name?")]);
            let email = form.field(email, [rules::required("Email?")]);
            let age = form.field(age, [rules::required("Age?")]);
            move |_, _| {
                div()
                    .child(text_input(name.value))
                    .child(text_input(email.value))
                    .child(text_input(age.value))
                    .child(
                        div()
                            .id("send")
                            .debug_selector(|| "send".into())
                            .size(px(20.))
                            .on_click(move |_, _, _| form.submit(|| sent.update(|n| *n += 1))),
                    )
            }
        })
    });
    ripplet::testing::click(cx, "send");
    ripplet::testing::type_text(cx, "a@b.c");
    assert_eq!(email.get_untracked(), "a@b.c", "the first empty one, not the first");
    ripplet::testing::click(cx, "send");
    ripplet::testing::type_text(cx, "36");
    assert_eq!((age.get_untracked().as_str(), sent.get_untracked()), ("36", 0));
    ripplet::testing::click(cx, "send");
    assert_eq!(sent.get_untracked(), 1);
}

#[gpui::test]
fn a_dialog_that_opens_as_another_closes_gets_the_keyboard(cx: &mut TestAppContext) {
    for closing_first in [true, false] {
        let slot = std::rc::Rc::new(std::cell::Cell::new(None));
        let out = slot.clone();
        let cx = ripplet::testing::mount(cx, move || {
            component(move || {
                let (first, second, text) = (signal(false), signal(false), signal(String::new()));
                let page = signal(String::new());
                out.set(Some((first, second, text, page)));
                move |_, _| {
                    let one = modal(first, "Working", || div().child("…"));
                    let two = modal(second, "Password", move || text_input(text).autofocus());
                    let (a, b) = if closing_first { (one, two) } else { (two, one) };
                    div().size_full().child(text_input(page).key("page").autofocus()).child(a).child(b)
                }
            })
        });
        let (first, second, text, page) = slot.get().unwrap();
        ripplet::testing::type_text(cx, "on the page");
        assert_eq!(page.get_untracked(), "on the page", "the page has the keyboard to give back");
        first.set(true);
        ripplet::testing::settle(cx);
        batch(|| {
            first.set(false);
            second.set(true);
        });
        ripplet::testing::settle(cx);
        ripplet::testing::type_text(cx, "sesame");
        assert_eq!(text.get_untracked(), "sesame", "closing first: {closing_first}");
    }
}
