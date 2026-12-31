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

fn app_menus(log: Log) -> Vec<AppMenu> {
    let (a, b) = (log.clone(), log);
    vec![
        AppMenu::new(
            "File",
            vec![MenuItem::new("New", move || a.borrow_mut().push("new")), MenuItem::separator()],
        ),
        AppMenu::new("Edit", vec![MenuItem::new("Undo", move || b.borrow_mut().push("undo")).disabled(true)]),
    ]
}

#[gpui::test]
fn app_menus_reach_the_platform_and_run_their_items(cx: &mut TestAppContext) {
    let log: Log = Rc::default();
    let l = log.clone();
    let cx = mount(cx, move || {
        let l = l.clone();
        component_with(move |_, cx| {
            app_menus_once(cx, app_menus(l.clone()));
            move |_, _| div().size_full()
        })
    });
    let mut menus = cx.update(|_, cx| cx.get_menus()).expect("menus set");
    if cfg!(target_os = "macos") {
        // The application's own comes first there.
        let own = menus.remove(0);
        assert!(own.name.is_empty());
    }
    let names: Vec<_> = menus.iter().map(|m| m.name.to_string()).collect();
    assert_eq!(names, ["File", "Edit"]);
    // Choosing "New" in the native menu dispatches its action to the window.
    let gpui::OwnedMenuItem::Action { action, disabled, .. } = &menus[0].items[0] else {
        panic!("an action")
    };
    assert!(!disabled);
    let action = action.boxed_clone();
    cx.update(|window, cx| window.dispatch_action(action, cx));
    settle(cx);
    assert_eq!(*log.borrow(), vec!["new"]);
    assert!(matches!(menus[0].items[1], gpui::OwnedMenuItem::Separator));
    assert!(matches!(menus[1].items[0], gpui::OwnedMenuItem::Action { disabled: true, .. }));
}

#[gpui::test]
fn menu_bar_draws_the_app_menus_in_the_window(cx: &mut TestAppContext) {
    let log: Log = Rc::default();
    let l = log.clone();
    let cx = mount(cx, move || {
        let l = l.clone();
        component_with(move |_, cx| {
            app_menus_once(cx, app_menus(l.clone()));
            move |_, _| div().size_full().flex().flex_col().child(menu_bar())
        })
    });
    if cfg!(target_os = "macos") {
        assert!(!exists(cx, "menubar-File"), "native on macOS");
        return;
    }
    click(cx, "menubar-File");
    click(cx, "menu-item-New");
    assert_eq!(*log.borrow(), vec!["new"]);
}

/// Points at an element, as moving the mouse there does.
fn point_at(cx: &mut gpui::VisualTestContext, name: &'static str) {
    let to = cx.debug_bounds(name).unwrap().center();
    cx.simulate_mouse_move(to, None, Modifiers::default());
    settle(cx);
}

fn wait(cx: &mut gpui::VisualTestContext) {
    cx.executor().advance_clock(std::time::Duration::from_millis(300));
    settle(cx);
}

fn with_submenus(log: Log) -> impl Fn() -> Vec<MenuItem> + 'static {
    move || {
        let run = |what: &'static str| {
            let log = log.clone();
            MenuItem::new(what, move || log.borrow_mut().push(what))
        };
        vec![
            run("Cut"),
            MenuItem::submenu(
                "Copy as",
                vec![run("Text"), MenuItem::submenu("Picture", vec![run("PNG"), run("JPEG")])],
            ),
            MenuItem::submenu("Theme", vec![run("Light"), run("Dark")]),
            MenuItem::submenu("Nothing here", vec![run("Never").disabled(true)]),
        ]
    }
}

fn mount_submenus(cx: &mut TestAppContext, log: Log) -> &mut gpui::VisualTestContext {
    let cx = mount(cx, move || {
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
                div().size_full().child(menu("more-menu", open, trigger, with_submenus(log.clone())))
            }
        })
    });
    cx.simulate_resize(gpui::size(px(1000.), px(700.)));
    settle(cx);
    click(cx, "more");
    cx
}

#[gpui::test]
fn a_submenu_opens_beside_its_item_and_stays_for_the_pointer(cx: &mut TestAppContext) {
    let log: Log = Rc::default();
    let cx = mount_submenus(cx, log.clone());
    point_at(cx, "menu-item-Copy as");
    let (item, sub) = (cx.debug_bounds("menu-item-Copy as").unwrap(), cx.debug_bounds("submenu-1").unwrap());
    assert!(sub.left() >= item.right() && sub.top() <= item.top(), "{item:?} {sub:?}");
    // The click that often follows leaves it open.
    click(cx, "menu-item-Copy as");
    assert!(exists(cx, "menu-item-Text"));
    // Crossing another item on the way to it changes nothing.
    point_at(cx, "menu-item-Theme");
    assert!(exists(cx, "menu-item-Text"));
    point_at(cx, "menu-item-Text");
    wait(cx);
    assert!(exists(cx, "menu-item-Text"));
    // Resting on the other item does; one without a submenu closes it.
    point_at(cx, "menu-item-Theme");
    wait(cx);
    assert!(exists(cx, "menu-item-Dark") && !exists(cx, "menu-item-Text"));
    point_at(cx, "menu-item-Cut");
    wait(cx);
    assert!(!exists(cx, "submenu-1"));
    // Two levels down, and a press there isn't one outside the menu.
    point_at(cx, "menu-item-Copy as");
    point_at(cx, "menu-item-Picture");
    assert!(cx.debug_bounds("submenu-2").unwrap().left() >= sub.right() - px(8.));
    click(cx, "menu-item-JPEG");
    assert_eq!(*log.borrow(), vec!["JPEG"]);
    assert!(!exists(cx, "menu-item-Cut") && !exists(cx, "submenu-1"));
}

#[gpui::test]
fn the_arrow_keys_go_into_submenus_and_back(cx: &mut TestAppContext) {
    let log: Log = Rc::default();
    let cx = mount_submenus(cx, log.clone());
    press(cx, "down down right");
    assert!(exists(cx, "menu-item-Text"));
    press(cx, "down enter");
    assert!(exists(cx, "menu-item-PNG"), "Enter opens a submenu too");
    press(cx, "left left");
    assert!(!exists(cx, "submenu-1") && exists(cx, "menu-item-Cut"));
    press(cx, "right down right down enter");
    assert_eq!(*log.borrow(), vec!["JPEG"]);
    // One in which nothing can be chosen is skipped.
    click(cx, "more");
    press(cx, "up right down enter");
    assert_eq!(*log.borrow(), vec!["JPEG", "Dark"]);
}

#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn pointing_at_another_name_in_the_menu_bar_goes_to_it(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        component_with(|_, cx| {
            app_menus_once(
                cx,
                vec![
                    AppMenu::new("File", vec![MenuItem::new("Open", || {})]),
                    AppMenu::new(
                        "Edit",
                        vec![MenuItem::submenu("Insert", vec![MenuItem::new("Page", || {})])],
                    ),
                ],
            );
            |_, _| div().size_full().child(menu_bar())
        })
    });
    point_at(cx, "menubar-Edit");
    assert!(!exists(cx, "menu-item-Insert"), "not before one is open");
    click(cx, "menubar-File");
    assert!(exists(cx, "menu-item-Open"));
    point_at(cx, "menubar-Edit");
    assert!(exists(cx, "menu-item-Insert") && !exists(cx, "menu-item-Open"));
    // A click on the name of the open menu closes it.
    click(cx, "menubar-Edit");
    assert!(!exists(cx, "menu-item-Insert"));
}

#[gpui::test]
fn a_menu_opens_below_its_trigger(cx: &mut TestAppContext) {
    let cx = mount_menu(cx, Rc::default());
    cx.simulate_resize(gpui::size(px(800.), px(600.)));
    settle(cx);
    click(cx, "more");
    let (button, first) = (cx.debug_bounds("more").unwrap(), cx.debug_bounds("menu-item-Rename").unwrap());
    assert!(first.top() >= button.bottom(), "{button:?} {first:?}");
}

#[gpui::test]
fn escape_closes_a_context_menu(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        component(|| {
            move |_, _| {
                let row = div().debug_selector(|| "row".into()).size(px(100.));
                div().size_full().child(context_menu("row-menu", row, items(Log::default())))
            }
        })
    });
    let at = cx.debug_bounds("row").unwrap().center();
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    settle(cx);
    assert!(exists(cx, "menu-item-Rename"));
    press(cx, "escape");
    settle(cx);
    assert!(!exists(cx, "menu-item-Rename"));
}

#[gpui::test]
fn a_select_closes_from_its_trigger_and_long_lists_stay_in_the_window(cx: &mut TestAppContext) {
    let value = signal(0);
    let cx = mount(cx, move || {
        component(move || {
            move |_, _| {
                let options = (0..200).map(|i| (i, format!("Option {i}").into())).collect();
                div().size_full().child(select("pick", value, options))
            }
        })
    });
    click(cx, "pick");
    settle(cx);
    assert!(exists(cx, "pick-item-0"));
    click(cx, "pick");
    settle(cx);
    assert!(!exists(cx, "pick-item-0"), "a second click closes it");
    click(cx, "pick");
    settle(cx);
    press(cx, "end");
    settle(cx);
    let last = cx.debug_bounds("pick-item-199").expect("the last option");
    let window = cx.update(|window, _| window.viewport_size());
    assert!(last.bottom() <= window.height, "{last:?} in {window:?}");
    click(cx, "pick-item-199");
    settle(cx);
    assert_eq!(value.get_untracked(), 199);
}

#[gpui::test]
fn triggers_stay_in_cached_rows(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        component(|| {
            let rows = keyed(
                || vec![1u64],
                |n| *n,
                |_| {
                    component(|| {
                        let open = signal(false);
                        move |_, _| {
                            let trigger = div()
                                .id("more")
                                .debug_selector(|| "more".into())
                                .size(px(20.))
                                .on_click(move |_, _, _| open.update(|o| *o = !*o));
                            menu("row-menu", open, trigger, || vec![MenuItem::new("One", || {})])
                        }
                    })
                },
            )
            .cached_rows(gpui::StyleRefinement::default().w_full().h(px(20.)));
            move |_, _| div().size_full().children(rows.render())
        })
    });
    for _ in 0..3 {
        click(cx, "more");
        settle(cx);
        assert!(exists(cx, "more"), "the trigger is still there");
    }
}

/// The items belong to what is under the pointer now, not when it was first drawn.
#[gpui::test]
fn a_context_menu_uses_the_latest_items(cx: &mut TestAppContext) {
    let closed = Rc::new(RefCell::new(Vec::new()));
    let log = closed.clone();
    let tabs = Rc::new(RefCell::new(None));
    let out = tabs.clone();
    let cx = mount(cx, move || {
        let tabs = signal(vec!["a", "b", "c"]);
        *out.borrow_mut() = Some(tabs);
        let log = log.clone();
        component(move || {
            move |_, _| {
                div().size_full().children(tabs.get().into_iter().enumerate().map(|(i, tab)| {
                    let log = log.clone();
                    let row = div().id(tab).debug_selector(move || format!("tab-{tab}")).w_full().h(px(30.));
                    context_menu("tab-menu", row, move || {
                        let log = log.clone();
                        vec![MenuItem::new("Close", move || log.borrow_mut().push(tab))]
                    })
                    .key(i)
                }))
            }
        })
    });
    let tabs = tabs.borrow().unwrap();
    tabs.update(|t| {
        t.remove(0);
    });
    settle(cx);
    let at = cx.debug_bounds("tab-c").unwrap().center();
    cx.simulate_mouse_down(at, MouseButton::Right, Default::default());
    settle(cx);
    press(cx, "down");
    press(cx, "enter");
    assert_eq!(*closed.borrow(), ["c"]);
}

/// A menu about the text being written gets the keys, not the text.
#[gpui::test]
fn an_open_menu_gets_the_keys_of_a_text_field(cx: &mut TestAppContext) {
    let log: Log = Rc::default();
    let l = log.clone();
    let text = Rc::new(RefCell::new(None));
    let out = text.clone();
    let cx = mount(cx, move || {
        let text = signal("one".to_string());
        *out.borrow_mut() = Some(text);
        component(move || {
            move |_, _| {
                let area = div()
                    .debug_selector(|| "area".into())
                    .w(px(200.))
                    .h(px(100.))
                    .child(text_area(text).autofocus());
                context_menu("text-menu", area, items(l.clone()))
            }
        })
    });
    settle(cx);
    let at = cx.debug_bounds("area").unwrap().center();
    cx.simulate_mouse_down(at, MouseButton::Right, Default::default());
    settle(cx);
    press(cx, "down");
    press(cx, "enter");
    assert_eq!(*log.borrow(), ["rename"]);
    assert_eq!(text.borrow().unwrap().get_untracked(), "one");
}

/// A right-click on a row opens the row's menu, not the list's as well.
#[gpui::test]
fn the_innermost_context_menu_opens(cx: &mut TestAppContext) {
    let log = Log::default();
    let l = log.clone();
    let cx = mount(cx, move || {
        component(move || {
            let l = l.clone();
            move |_, _| {
                let row = div().size(px(100.)).debug_selector(|| "row".into()).child("row");
                let inner = context_menu("inner", row, items(l.clone()));
                let list = div().size_full().child(inner);
                let outer = || vec![MenuItem::new("Paste", || panic!("the list's menu is not open"))];
                context_menu("outer", list, outer).fill()
            }
        })
    });
    for _ in 0..2 {
        let at = cx.debug_bounds("row").unwrap().center();
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        settle(cx);
        press(cx, "down");
        press(cx, "enter");
        settle(cx);
    }
    assert_eq!(*log.borrow(), ["rename", "rename"]);
}

#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn a_menu_bar_works_by_keyboard(cx: &mut TestAppContext) {
    let chosen: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let into = chosen.clone();
    let cx = mount(cx, move || {
        component_with(move |_, cx| {
            let item = |label: &'static str| {
                let into = into.clone();
                MenuItem::new(label, move || into.borrow_mut().push(label))
            };
            let more = MenuItem::submenu("More", vec![item("Deep")]);
            app_menus_once(
                cx,
                vec![AppMenu::new("File", vec![more, item("New")]), AppMenu::new("Edit", vec![item("Undo")])],
            );
            |_, _| div().size_full().child(menu_bar())
        })
    });
    settle(cx);
    let shown = |cx: &mut gpui::VisualTestContext| {
        let list = ripplet::testing::screen_reader(cx);
        ["New", "Undo"]
            .into_iter()
            .filter(|l| list.iter().any(|n| format!("{n:?}").contains(*l)))
            .collect::<Vec<_>>()
    };
    assert_eq!(shown(cx), [] as [&str; 0]);
    press(cx, "f10");
    assert_eq!(shown(cx), ["New"]);
    press(cx, "right");
    assert_eq!(shown(cx), ["Undo"], "to the next menu");
    press(cx, "right");
    assert_eq!(shown(cx), ["New"], "and round");
    press(cx, "down");
    press(cx, "right");
    press(cx, "enter");
    assert_eq!(*chosen.borrow(), ["Deep"], "but into a submenu first");
    press(cx, "f10");
    press(cx, "left");
    press(cx, "down");
    press(cx, "enter");
    assert_eq!(*chosen.borrow(), ["Deep", "Undo"]);
}

/// Mounts a menu below what `trigger` makes.
fn mount_trigger<T: IntoElement>(
    cx: &mut TestAppContext,
    open: Signal<bool>,
    trigger: impl Fn() -> T + 'static,
) -> &mut gpui::VisualTestContext {
    ripplet::testing::mount_app(cx, move || {
        component(move || {
            move |_, _| {
                div().size_full().child(menu("m", open, trigger(), || vec![MenuItem::new("One", || {})]))
            }
        })
    })
}

#[gpui::test]
fn a_menu_opens_from_a_trigger_without_a_handler(cx: &mut TestAppContext) {
    let open = signal(false);
    let cx = mount_trigger(cx, open, || {
        div().id("more").debug_selector(|| "more".into()).size(px(30.)).child("More")
    });
    for _ in 0..2 {
        click(cx, "more");
        assert!(exists(cx, "menu-item-One"), "a click opens it");
        click(cx, "more");
        assert!(!exists(cx, "menu-item-One"), "and another closes it");
    }
    click(cx, "more");
    click(cx, "menu-item-One");
    assert!(!open.get_untracked(), "choosing closes it");
    // Opened by something else after a click closed it, it stays open.
    click(cx, "more");
    click(cx, "more");
    open.set(true);
    settle(cx);
    assert!(exists(cx, "menu-item-One"));
}

#[gpui::test]
fn a_menu_opens_by_keyboard_and_for_a_screen_reader(cx: &mut TestAppContext) {
    let open = signal(false);
    let cx = mount_trigger(cx, open, || ui::button("more", "More", ui::Variant::Ghost));
    press(cx, "tab");
    for key in ["enter", "space"] {
        press(cx, key);
        assert!(open.get_untracked(), "{key} opens it");
        press(cx, "escape");
        assert!(!open.get_untracked());
    }
    let button = ripplet::testing::screen_reader(cx).into_iter().find(|s| s.name == "More").unwrap();
    assert!(button.clickable, "{button:?}");
}

#[gpui::test]
fn a_trigger_can_open_its_menu_itself_or_refuse(cx: &mut TestAppContext) {
    let (open, refuse) = (signal(false), signal(false));
    let cx = mount_trigger(cx, open, move || {
        ui::button("more", "More", ui::Variant::Ghost).on_click(move |_, _, cx| {
            if refuse.get_untracked() { cx.stop_propagation() } else { open.update(|o| *o = !*o) }
        })
    });
    for expected in [true, false, true, false] {
        click(cx, "more");
        assert_eq!(open.get_untracked(), expected, "toggled once");
    }
    press(cx, "tab enter");
    assert!(open.get_untracked(), "once by keyboard too");
    press(cx, "escape");
    refuse.set(true);
    click(cx, "more");
    press(cx, "enter");
    assert!(!open.get_untracked(), "it said no");
}

#[gpui::test]
fn a_menu_that_looks_the_same_runs_what_was_built_last(cx: &mut TestAppContext) {
    let log: Log = Rc::default();
    let l = log.clone();
    let which = signal("first");
    let cx = mount(cx, move || {
        let l = l.clone();
        component_with(move |_, cx| {
            ripplet::app_menus(cx, move || {
                let (l, name) = (l.clone(), which.get());
                vec![AppMenu::new("File", vec![MenuItem::new("Close", move || l.borrow_mut().push(name))])]
            });
            move |_, _| div().size_full().flex().flex_col().child(menu_bar())
        })
    });
    settle(cx);
    which.set("second");
    settle(cx);
    let mut menus = cx.update(|_, cx| cx.get_menus()).expect("menus set");
    let gpui::OwnedMenuItem::Action { action, .. } = menus.pop().unwrap().items.remove(0) else { panic!() };
    cx.update(|window, cx| window.dispatch_action(action, cx));
    settle(cx);
    if !cfg!(target_os = "macos") {
        click(cx, "menubar-File");
        click(cx, "menu-item-Close");
    }
    assert!(!log.borrow().is_empty() && log.borrow().iter().all(|n| *n == "second"), "{log:?}");
}
