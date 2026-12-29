//! Docked panels.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point};
use ripplet::dock::DockZone;
use ripplet::prelude::*;
use ripplet::testing::{click, drag, exists, mount, settle};

fn sized(child: impl IntoElement) -> Div {
    div().w(px(600.)).h(px(400.)).child(child)
}

/// Drags from the middle of `from` to a point in `to`, given as fractions.
fn drag_to(cx: &mut VisualTestContext, from: &'static str, to: &'static str, at: (f32, f32)) {
    let start = cx.debug_bounds(from).expect("from").center();
    let to = cx.debug_bounds(to).expect("to");
    let end = to.origin + point(to.size.width * at.0, to.size.height * at.1);
    let none = Modifiers::none();
    cx.simulate_mouse_down(start, MouseButton::Left, none);
    for i in 1..=6 {
        let p = start + (end - start) * (i as f32 / 6.);
        cx.simulate_mouse_move(p, MouseButton::Left, none);
        settle(cx);
    }
    cx.simulate_mouse_up(end, MouseButton::Left, none);
    settle(cx);
}

#[test]
fn a_dock_layout_moves_closes_and_shows_panels() {
    let mut l = DockLayout::columns(0.3, DockLayout::tabs(["a", "b"]), DockLayout::tabs(["c"]));
    assert!(!l.place("c", "c", DockZone::Left), "a lone panel can't split its own group");
    assert!(l.place("b", "a", DockZone::Bottom), "out of its own group");
    assert_eq!(l.panels(), ["a", "b", "c"]);
    assert!(l.place("a", "c", DockZone::Center));
    assert_eq!(
        l,
        DockLayout::columns(
            0.3,
            DockLayout::tabs(["b"]),
            DockLayout::Tabs { panels: vec!["c".into(), "a".into()], active: 1 }
        )
    );
    assert!(l.close("b"), "its space goes to the neighbour");
    assert_eq!(l.panels(), ["c", "a"]);
    assert!(matches!(l, DockLayout::Tabs { .. }));
    l.show("b");
    assert!(matches!(&l, DockLayout::Tabs { active: 2, .. }));
    assert!(l.is_front("b") && !l.is_front("a"));
    // Closing one behind the front keeps the front.
    l.close("c");
    assert_eq!(l, DockLayout::Tabs { panels: vec!["a".into(), "b".into()], active: 1 });
    l.close("a");
    l.close("b");
    assert!(l.panels().is_empty());
    l.show("a");
    assert_eq!(l.panels(), ["a"]);
}

#[gpui::test]
fn dragging_a_tab_moves_the_panel_and_keeps_its_state(cx: &mut TestAppContext) {
    let layout = signal(DockLayout::columns(0.5, DockLayout::tabs(["files"]), DockLayout::tabs(["editor"])));
    let mounts = Rc::new(Cell::new(0));
    let seen = mounts.clone();
    let cx = mount(cx, move || {
        component(move || {
            let state = Dock::new(layout);
            move |_, _| {
                let seen = seen.clone();
                sized(dock("dock", state, move |name| {
                    let (name, seen) = (name.to_owned(), seen.clone());
                    component(move || {
                        if name == "files" {
                            seen.set(seen.get() + 1);
                        }
                        move |_, _| div().size_full().child(name.clone())
                    })
                }))
            }
        })
    });
    settle(cx);
    assert!(exists(cx, "dock-group-files") && exists(cx, "dock-group-editor"));
    drag_to(cx, "dock-tab-files", "dock-group-editor", (0.5, 0.95));
    assert_eq!(
        layout.get_untracked(),
        DockLayout::rows(0.5, DockLayout::tabs(["editor"]), DockLayout::tabs(["files"]))
    );
    assert_eq!(mounts.get(), 1, "the panel was moved, not made again");
    drag_to(cx, "dock-tab-files", "dock-group-editor", (0.5, 0.5));
    assert_eq!(layout.with_untracked(|l| l.panels().len()), 2);
    assert!(layout.with_untracked(|l| matches!(l, DockLayout::Tabs { active: 1, .. })));
    click(cx, "dock-tab-editor");
    assert!(exists(cx, "dock-group-editor") && !exists(cx, "dock-group-files"));
}

#[gpui::test]
fn dock_dividers_resize(cx: &mut TestAppContext) {
    let layout = signal(DockLayout::columns(0.5, DockLayout::tabs(["a"]), DockLayout::tabs(["b"])));
    let cx = mount(cx, move || {
        component(move || {
            let state = Dock::new(layout);
            move |_, _| sized(dock("dock", state, |_| div()))
        })
    });
    settle(cx);
    let before = cx.debug_bounds("dock-group-a").unwrap().size.width;
    drag(cx, "dock-divider-0", (0.5, 0.5), (25.5, 0.5), 5); // 4 px wide: 100 px
    let after = cx.debug_bounds("dock-group-a").unwrap().size.width;
    assert!((f32::from(after - before) - 100.).abs() < 2., "{before:?} {after:?}");
    drag(cx, "dock-divider-0", (0.5, 0.5), (1000., 0.5), 3);
    assert!(cx.debug_bounds("dock-group-b").unwrap().size.width > px(50.), "room for a tab stays");
}

#[gpui::test]
fn arrows_in_a_dock_without_panels_do_nothing(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        component(|| {
            let state = Dock::new(signal(DockLayout::tabs(Vec::<String>::new())));
            move |_, _| sized(dock("empty", state, |_: &str| div()))
        })
    });
    settle(cx);
    cx.update(|window, cx| window.focus_next(cx));
    for key in ["left", "right"] {
        ripplet::testing::press(cx, key);
    }
}
