//! Keyboard access: Tab order, activation keys, arrow keys and dialog focus.

use std::cell::Cell;
use std::rc::Rc;

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{click, exists, mount_app, press, settle};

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
fn tab_goes_on_when_what_was_focused_is_gone(cx: &mut TestAppContext) {
    let (state, state2) = slot::<(Signal<bool>, Signal<bool>)>();
    let cx = mount_app(cx, move || {
        component(move || {
            let (shown, agree) = (signal(true), signal(false));
            state2.set(Some((shown, agree)));
            move |_, _| {
                div()
                    .size_full()
                    .when(shown.get(), |d| d.child(ui::button("page", "Page", Variant::Ghost)))
                    .child(checkbox("agree", agree, "Agree"))
            }
        })
    });
    let (shown, agree) = state.get().unwrap();
    cx.update(|window, _| window.activate_window());
    press(cx, "tab");
    shown.set(false);
    settle(cx);
    press(cx, "tab space");
    assert!(agree.get_untracked());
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

#[gpui::test]
fn a_field_that_disappears_gives_the_keyboard_back(cx: &mut TestAppContext) {
    let (state, out) = slot::<(Signal<bool>, Signal<u32>, Signal<u32>)>();
    let cx = mount_app(cx, move || {
        component_with(move |_, cx| {
            let (writing, keys, others) = (signal(false), signal(0u32), signal(0u32));
            out.set(Some((writing, keys, others)));
            let (canvas, other) = (cx.focus_handle(), cx.focus_handle());
            let draft = signal(String::new());
            move |_, _| {
                div()
                    .size_full()
                    .child(
                        div()
                            .debug_selector(|| "canvas".into())
                            .size(px(100.))
                            .track_focus(&canvas)
                            .on_key_down(move |_, _, _| keys.update(|n| *n += 1)),
                    )
                    .child(
                        div()
                            .debug_selector(|| "other".into())
                            .size(px(100.))
                            .track_focus(&other)
                            .on_key_down(move |_, _, _| others.update(|n| *n += 1)),
                    )
                    .when(writing.get(), |d| {
                        d.child(text_input(draft).autofocus().on_submit(move |_| writing.set(false)))
                    })
            }
        })
    });
    let (writing, keys, others) = state.get().unwrap();
    click(cx, "canvas");
    press(cx, "x");
    assert_eq!(keys.get_untracked(), 1);
    writing.set(true);
    settle(cx);
    press(cx, "x");
    assert_eq!(keys.get_untracked(), 1, "the field has the keyboard");
    press(cx, "enter");
    settle(cx);
    assert!(!writing.get_untracked());
    press(cx, "x");
    assert_eq!(keys.get_untracked(), 2, "the canvas has it again");

    // Not if something else was given it meanwhile.
    writing.set(true);
    settle(cx);
    click(cx, "other");
    writing.set(false);
    settle(cx);
    press(cx, "x");
    assert_eq!((keys.get_untracked(), others.get_untracked()), (2, 1));
}

#[gpui::test]
fn escape_in_a_field_gives_up_the_edit_and_not_the_dialog(cx: &mut TestAppContext) {
    let (state, out) = slot::<(Signal<bool>, Signal<bool>)>();
    let cx = mount_app(cx, move || {
        component(move || {
            let (open, naming) = (signal(true), signal(true));
            out.set(Some((open, naming)));
            let name = signal(String::new());
            move |_, _| {
                div().size_full().child(modal(open, "Rename", move || {
                    div().when(naming.get(), |d| {
                        d.child(text_input(name).autofocus().on_cancel(move |_, _| naming.set(false)))
                    })
                }))
            }
        })
    });
    let (open, naming) = state.get().unwrap();
    settle(cx);
    press(cx, "escape");
    assert_eq!((naming.get_untracked(), open.get_untracked()), (false, true));
    settle(cx);
    press(cx, "escape");
    assert!(!open.get_untracked(), "without the field, the key is the dialog's");
}

#[gpui::test]
fn submitting_can_move_the_focus(cx: &mut TestAppContext) {
    let (state, out) = slot::<Signal<String>>();
    let cx = mount_app(cx, move || {
        component_with(move |_, cx| {
            let (first, sent, seen) = (signal(String::new()), signal(String::new()), signal(String::new()));
            out.set(Some(seen));
            let next = cx.focus_handle();
            move |_, _| {
                let to = next.clone();
                div()
                    .child(text_area(first).autofocus().on_submit_in(move |text, window, cx| {
                        sent.set(text);
                        window.focus(&to, cx);
                    }))
                    .child(div().track_focus(&next).on_key_down(move |e, _, _| {
                        seen.set(format!("{} {}", sent.get_untracked(), e.keystroke.key));
                    }))
            }
        })
    });
    ripplet::testing::type_text(cx, "hello");
    press(cx, if cfg!(target_os = "macos") { "cmd-enter" } else { "ctrl-enter" });
    press(cx, "x");
    assert_eq!(state.get().unwrap().get_untracked(), "hello x");
}

#[gpui::test]
fn undo_buttons_stay_in_place_and_leave_the_keyboard_alone(cx: &mut TestAppContext) {
    let (state, out) = slot::<(Signal<i32>, UndoHistory, Signal<u32>)>();
    let cx = mount_app(cx, move || {
        component_with(move |_, cx| {
            let history = UndoHistory::new();
            let (value, keys) = (history.track(signal(0)), signal(0u32));
            out.set(Some((value, history, keys)));
            let canvas = cx.focus_handle();
            move |_, _| {
                div().size_full().flex().flex_col().child(history.buttons("bar")).child(
                    div()
                        .debug_selector(|| "canvas".into())
                        .size(px(100.))
                        .track_focus(&canvas)
                        .on_key_down(move |_, _, _| keys.update(|n| *n += 1)),
                )
            }
        })
    });
    let (value, history, keys) = state.get().unwrap();
    click(cx, "canvas");
    let undo = cx.debug_bounds("bar-undo").unwrap();
    for i in 1..=2 {
        history.transact("Count", || value.set(i));
    }
    settle(cx);
    for left in [1, 0, 0] {
        assert_eq!(cx.debug_bounds("bar-undo").unwrap(), undo);
        cx.simulate_click(undo.center(), gpui::Modifiers::default());
        settle(cx);
        assert_eq!(value.get_untracked(), left);
    }
    click(cx, "bar-redo");
    assert_eq!(value.get_untracked(), 1);
    press(cx, "x");
    assert_eq!(keys.get_untracked(), 1);
}

/// Up and Down move in a list under a field; the rest is typed.
#[gpui::test]
fn a_shortcut_can_come_before_the_field(cx: &mut TestAppContext) {
    let (state, state2) = slot::<(Signal<String>, Signal<bool>, Signal<u32>)>();
    let cx = mount_app(cx, move || {
        component(move || {
            let text = signal(String::new());
            let open = signal(true);
            let moved = signal(0u32);
            state2.set(Some((text, open, moved)));
            shortcut_while_typing("down", move || open.get(), move |_, _| moved.update(|n| *n += 1));
            move |_, _| div().size_full().child(text_input(text).autofocus())
        })
    });
    let (text, open, moved) = state.get().unwrap();
    settle(cx);
    cx.simulate_input("ab");
    press(cx, "home down");
    cx.simulate_input("c");
    assert_eq!((text.get_untracked().as_str(), moved.get_untracked()), ("cab", 1), "the cursor stayed");
    open.set(false);
    settle(cx);
    press(cx, "down");
    cx.simulate_input("d");
    assert_eq!((text.get_untracked().as_str(), moved.get_untracked()), ("cabd", 1), "the field's again");
}
