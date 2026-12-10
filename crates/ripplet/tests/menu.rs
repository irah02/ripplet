//! `popover`, `menu`, `context_menu` and `tooltip`.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext};
use ripplet::prelude::*;
use ripplet::testing::{click, exists, mount, press, settle};

type Log = Rc<RefCell<Vec<&'static str>>>;

fn items(log: Log) -> impl Fn() -> Vec<MenuItem> + 'static {
    move || {
        let (a, b) = (log.clone(), log.clone());
        vec![
            MenuItem::new("Rename", move || a.borrow_mut().push("rename")).hint("F2"),
            MenuItem::new("Locked", || panic!("disabled items never run")).disabled(true),
            MenuItem::separator(),
            MenuItem::new("Delete", move || b.borrow_mut().push("delete")).danger(),
        ]
    }
}

fn mount_menu(cx: &mut TestAppContext, log: Log) -> &mut gpui::VisualTestContext {
    mount(cx, move || {
        let log = log.clone();
        component(move || {
            let open = signal(false);
            let log = log.clone();
            move |_, _| {
                let trigger = div()
                    .id("more")
                    .debug_selector(|| "more".into())
                    .size(px(30.))
                    .on_click(move |_, _, _| open.update(|o| *o = !*o));
                div()
                    .size_full()
                    .child(div().id("outside").debug_selector(|| "outside".into()).size(px(20.)))
                    .child(menu("more-menu", open, trigger, items(log.clone())))
            }
        })
    })
}

#[gpui::test]
fn menu_opens_chooses_by_click_and_closes(cx: &mut TestAppContext) {
    let log: Log = Rc::default();
    let cx = mount_menu(cx, log.clone());
    assert!(!exists(cx, "menu-item-Rename"));
    click(cx, "more");
    assert!(exists(cx, "menu-item-Rename"));
    click(cx, "menu-item-Locked");
    assert!(log.borrow().is_empty(), "disabled item ignored");
    click(cx, "menu-item-Delete");
    assert_eq!(*log.borrow(), vec!["delete"]);
    assert!(!exists(cx, "menu-item-Rename"), "choosing closes the menu");
}

#[gpui::test]
fn menu_keyboard_skips_disabled_and_separators(cx: &mut TestAppContext) {
    let log: Log = Rc::default();
    let cx = mount_menu(cx, log.clone());
    click(cx, "more");
    press(cx, "down down enter"); // Rename, then skip Locked + separator to Delete
    assert_eq!(*log.borrow(), vec!["delete"]);
    click(cx, "more");
    press(cx, "escape");
    assert!(!exists(cx, "menu-item-Rename"), "escape closes");
    click(cx, "more");
    click(cx, "outside");
    assert!(!exists(cx, "menu-item-Rename"), "an outside click closes");
}

#[gpui::test]
fn context_menu_opens_on_right_click(cx: &mut TestAppContext) {
    let log: Log = Rc::default();
    let l = log.clone();
    let cx = mount(cx, move || {
        let l = l.clone();
        component(move || {
            let l = l.clone();
            move |_, _| {
                let row = div().debug_selector(|| "row".into()).size(px(100.));
                div().size_full().child(context_menu("row-menu", row, items(l.clone())))
            }
        })
    });
    let at = cx.debug_bounds("row").unwrap().center();
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Right,
        position: at,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Right,
        position: at,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    settle(cx);
    assert!(exists(cx, "menu-item-Rename"));
    click(cx, "menu-item-Rename");
    assert_eq!(*log.borrow(), vec!["rename"]);
    assert!(!exists(cx, "menu-item-Rename"));
}

#[gpui::test]
fn tooltip_builds_a_view(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        component(|| {
            move |_, _| {
                div()
                    .id("save")
                    .debug_selector(|| "save".into())
                    .size(px(40.))
                    .tooltip(tooltip("Save (Ctrl+S)"))
            }
        })
    });
    let center = cx.debug_bounds("save").unwrap().center();
    cx.simulate_mouse_move(center, None, Modifiers::none());
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    settle(cx);
}

fn right_click(cx: &mut gpui::VisualTestContext, at: gpui::Point<gpui::Pixels>) {
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Right,
        position: at,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Right,
        position: at,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    settle(cx);
}

#[gpui::test]
fn context_menu_fill_covers_absolutely_positioned_content(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        component(|| {
            move |_, _| {
                // A full-window canvas-like child: absolutely positioned.
                let layer = div().absolute().inset_0().debug_selector(|| "layer".into());
                div().size(px(300.)).relative().child(
                    context_menu("canvas-menu", layer, || vec![MenuItem::new("Reset view", || {})]).fill(),
                )
            }
        })
    });
    let at = cx.debug_bounds("layer").unwrap().center();
    right_click(cx, at);
    assert!(exists(cx, "menu-item-Reset view"), "the filled target receives the right-click");
}

#[gpui::test]
fn with_app_actions_can_use_the_clipboard(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        component(|| {
            move |_, _| {
                let row = div().debug_selector(|| "row".into()).size(px(100.));
                div().size_full().child(context_menu("row-menu", row, || {
                    vec![MenuItem::with_app("Copy", |_, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string("copied!".into()))
                    })]
                }))
            }
        })
    });
    let at = cx.debug_bounds("row").unwrap().center();
    right_click(cx, at);
    click(cx, "menu-item-Copy");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("copied!"));
}
