//! The zoomable canvas.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext, point};
use ripplet::prelude::*;
use ripplet::testing::{click, drag, mount, settle};
use ripplet::viewport::{Guide, GuideAxis};

fn sized(child: impl IntoElement) -> Div {
    div().w(px(600.)).h(px(400.)).child(child)
}

#[gpui::test]
fn a_viewport_fits_zooms_around_the_pointer_and_pans(cx: &mut TestAppContext) {
    let slot = Rc::new(Cell::new(None));
    let out = slot.clone();
    let cx = mount(cx, move || {
        component(move || {
            let view = Viewport::new(1000., 500.);
            out.set(Some(view));
            move |_, _| sized(viewport("view", view, |_| div()).rulers())
        })
    });
    settle(cx);
    let view = slot.get().unwrap();
    let map = view.map();
    assert_eq!(map.view, (600., 400.));
    assert!(view.is_fitted() && map.origin.0 > 20. && map.origin.0 + 1000. * map.zoom < 600.);

    let corner = cx.debug_bounds("view").unwrap().origin;
    let at = point(px(200.), px(150.));
    let before = map.to_content(at);
    let wheel = |delta, modifiers| ScrollEvent {
        position: corner + at,
        delta: ScrollDelta::Pixels(delta),
        modifiers,
        ..Default::default()
    };
    cx.simulate_event(wheel(point(px(0.), px(160.)), Modifiers::control()));
    let zoomed = view.map();
    assert!((zoomed.zoom / map.zoom - std::f32::consts::E).abs() < 0.01);
    let after = zoomed.to_content(at);
    assert!((after.0 - before.0).abs() < 0.1 && (after.1 - before.1).abs() < 0.1, "{before:?} {after:?}");

    cx.simulate_event(wheel(point(px(0.), px(-30.)), Modifiers::none()));
    assert!((view.map().origin.1 - zoomed.origin.1 + 30.).abs() < 0.01);
    // Far off, a bit of the content stays in sight.
    view.pan(-1e6, 1e6);
    let lost = view.map();
    assert!(lost.origin.0 + 1000. * lost.zoom > 30. && lost.origin.1 < 380.);

    // A navigator centres on a place, and shows what is in sight.
    view.set_zoom(2.);
    view.center_on(500., 250.);
    assert_eq!(view.map().visible(), (350., 150., 300., 200.));

    // The middle button pans.
    view.fit();
    settle(cx);
    let start = view.map().origin;
    let none = Modifiers::none();
    cx.simulate_mouse_down(corner + at, MouseButton::Middle, none);
    cx.simulate_mouse_move(corner + at + point(px(25.), px(10.)), MouseButton::Middle, none);
    cx.simulate_mouse_up(corner + at, MouseButton::Middle, none);
    let moved = view.map().origin;
    assert_eq!((moved.0 - start.0, moved.1 - start.1), (25., 10.));
}

#[gpui::test]
fn guides_come_out_of_rulers_and_go_back(cx: &mut TestAppContext) {
    let slot = Rc::new(Cell::new(None));
    let out = slot.clone();
    let cx = mount(cx, move || {
        component(move || {
            let view = Viewport::new(1000., 500.);
            out.set(Some(view));
            move |_, _| sized(viewport("view", view, |_| div()).rulers())
        })
    });
    settle(cx);
    let view = slot.get().unwrap();
    click(cx, "view-ruler-x");
    assert!(view.guides().get_untracked().is_empty(), "a click leaves no guide");
    drag(cx, "view-ruler-x", (0.5, 0.5), (0.5, 10.), 4); // 20 px high: to y = 200
    let guides = view.guides().get_untracked();
    let y = view.map().to_content(point(px(0.), px(200.))).1;
    assert_eq!(guides.len(), 1);
    assert!(guides[0].axis == GuideAxis::Y && (guides[0].at - y).abs() < 0.5, "{guides:?} {y}");
    assert_eq!(view.snap(GuideAxis::Y, guides[0].at + 3., 5.), guides[0].at);
    assert_eq!(view.snap(GuideAxis::X, 3., 5.), 3.);
    drag(cx, "view-guide-0", (0.3, 0.5), (0.3, -60.), 4);
    assert_eq!(view.guides().get_untracked(), Vec::<Guide>::new());
}

#[gpui::test]
fn rulers_survive_content_of_any_size(cx: &mut TestAppContext) {
    for (size, least) in [(1e24, 0.02), (f32::MAX, 0.), (f32::INFINITY, 0.02), (0., 0.)] {
        ripplet::testing::mount(cx, move || {
            component(move || {
                let view = Viewport::new(size, size).zoom_limits(least, 64.);
                move |_, _| div().size(px(200.)).child(viewport("v", view, |_| div()).rulers())
            })
        });
    }
}

#[gpui::test]
fn a_view_moved_before_it_is_drawn_is_in_place(cx: &mut TestAppContext) {
    let slot = Rc::new(Cell::new(None));
    let out = slot.clone();
    let cx = mount(cx, move || {
        component(move || {
            let view = Viewport::new(1000., 500.);
            view.set_zoom(2.);
            view.center_on(500., 250.);
            out.set(Some(view));
            move |_, _| sized(viewport("view", view, |_| div()))
        })
    });
    settle(cx);
    assert_eq!(slot.get().unwrap().map().visible(), (350., 150., 300., 200.));
}

#[gpui::test]
fn a_guide_near_the_edge_stays_without_rulers(cx: &mut TestAppContext) {
    let slot = Rc::new(Cell::new(None));
    let out = slot.clone();
    let cx = mount(cx, move || {
        component(move || {
            let view = Viewport::new(1000., 500.);
            out.set(Some(view));
            move |_, _| sized(viewport("view", view, |_| div()))
        })
    });
    settle(cx);
    let view = slot.get().unwrap();
    let at = view.map().to_content(point(px(10.), px(0.))).0;
    view.guides().set(vec![Guide { axis: GuideAxis::X, at }]);
    settle(cx);
    click(cx, "view-guide-0");
    assert_eq!(view.guides().get_untracked().len(), 1);
}
