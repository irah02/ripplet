//! Pro controls: slider, number field, colour picker, curves, gradient.

use std::rc::Rc;

use gpui::{Modifiers, MouseButton, TestAppContext, point};
use ripplet::prelude::*;
use ripplet::testing::{drag, mount, press, settle};
use ripplet::widgets::{curve_eval, to_hex};

fn panel(child: impl IntoElement + 'static) -> Div {
    div().w(px(300.)).p_4().flex().flex_col().gap_2().child(child)
}

#[gpui::test]
fn slider_drags_clamp_outside_and_undo_in_one_step(cx: &mut TestAppContext) {
    let value = signal(0.5f32);
    let history = UndoHistory::new();
    let cx = mount(cx, move || {
        component(move || move |_, _| panel(slider("opacity", value, 0.0..=1.0).history(history, "Opacity")))
    });
    history.track(value);
    // Drag well past the right end: still tracked, clamped to the max.
    drag(cx, "opacity", (0.5, 0.5), (3.0, 0.5), 8);
    assert_eq!(value.get_untracked(), 1.0);
    drag(cx, "opacity", (0.5, 0.5), (0.25, 0.5), 4);
    assert!((value.get_untracked() - 0.25).abs() < 0.02, "{}", value.get_untracked());
    assert_eq!(history.steps().len(), 2, "one undo step per drag");
    history.undo();
    assert_eq!(value.get_untracked(), 1.0);
    history.undo();
    assert_eq!(value.get_untracked(), 0.5);
}

#[gpui::test]
fn slider_keys_and_number_field_scrub(cx: &mut TestAppContext) {
    let opacity = signal(0.5f32);
    let size = signal(10f32);
    let cx = mount(cx, move || {
        component(move || {
            move |_, _| {
                panel(slider("opacity", opacity, 0.0..=1.0).step(0.1))
                    .child(number_field("size", size).label("Size").range(1., 50.).suffix("px"))
            }
        })
    });
    ripplet::testing::click(cx, "opacity");
    press(cx, "end");
    assert_eq!(opacity.get_untracked(), 1.0);
    press(cx, "left");
    assert!((opacity.get_untracked() - 0.9).abs() < 1e-4);

    // Scrubbing the label: right increases, clamped to the range.
    drag(cx, "size-scrub", (0.5, 0.5), (8.0, 0.5), 10);
    let after = size.get_untracked();
    assert!(after > 10., "{after}");
    drag(cx, "size-scrub", (0.5, 0.5), (-40.0, 0.5), 10);
    assert_eq!(size.get_untracked(), 1.0, "clamped to min");
}

#[gpui::test]
fn color_picker_sets_saturation_value_and_hue(cx: &mut TestAppContext) {
    let color = signal(hsla(0., 1., 0.5, 1.)); // red
    let cx = mount(cx, move || component(move || move |_, _| panel(color_picker("brush", color))));
    // Bottom of the field is black whatever the hue.
    drag(cx, "brush-sv", (0.5, 0.5), (1.0, 1.0), 2);
    assert_eq!(to_hex(color.get_untracked()), "#000000");
    // Back to full saturation and value: still red (hue kept through black).
    drag(cx, "brush-sv", (0.5, 0.5), (1.0, 0.0), 2);
    assert_eq!(to_hex(color.get_untracked()), "#ff0000");
    // A third along the hue strip is green.
    drag(cx, "brush-hue", (0.0, 0.5), (1. / 3., 0.5), 2);
    assert_eq!(to_hex(color.get_untracked()), "#00ff00");
    // External changes show up in the picker.
    color.set(hsla(2. / 3., 1., 0.5, 1.));
    settle(cx);
    assert_eq!(to_hex(color.get_untracked()), "#0000ff");
}

#[gpui::test]
fn curves_add_and_move_points(cx: &mut TestAppContext) {
    let points = signal(vec![(0f32, 0f32), (1., 1.)]);
    let cx = mount(cx, move || component(move || move |_, _| panel(curves("tone", points))));
    // Press in the middle below the line: adds a point, drag it down.
    drag(cx, "tone-curves", (0.5, 0.5), (0.5, 0.75), 3);
    let pts = points.get_untracked();
    assert_eq!(pts.len(), 3, "{pts:?}");
    assert!((curve_eval(&pts, 0.5) - 0.25).abs() < 0.02, "{pts:?}");
    // End points move only vertically.
    drag(cx, "tone-curves", (0.99, 0.01), (0.6, 0.2), 3);
    let last = *points.get_untracked().last().unwrap();
    assert_eq!(last.0, 1.0);
    assert!((last.1 - 0.8).abs() < 0.02);
}

#[gpui::test]
fn gradient_editor_adds_and_moves_stops(cx: &mut TestAppContext) {
    let stops = signal(vec![
        GradientStop::new(0., hsla(0., 0., 0., 1.)),
        GradientStop::new(1., hsla(0., 0., 1., 1.)),
    ]);
    let selected = signal(None::<usize>);
    let cx =
        mount(cx, move || component(move || move |_, _| panel(gradient_editor("grad", stops, selected))));
    drag(cx, "grad", (0.5, 0.3), (0.7, 0.3), 3);
    let now = stops.get_untracked();
    assert_eq!(now.len(), 3);
    assert_eq!(selected.get_untracked(), Some(2));
    assert!((now[2].position - 0.7).abs() < 0.02, "{now:?}");
}

#[gpui::test]
fn split_divider_resizes_within_limits(cx: &mut TestAppContext) {
    let left = signal(200f32);
    let right = signal(150f32);
    let cx = mount(cx, move || {
        component(move || {
            move |_, _| {
                div().w(px(800.)).h(px(400.)).child(
                    split(
                        "outer",
                        left,
                        div().child("tree"),
                        split("inner", right, div().child("editor"), div().child("inspector"))
                            .size_second()
                            .min(100.),
                    )
                    .min(120.)
                    .max(300.)
                    .reset_to(200.),
                )
            }
        })
    });
    // 40px of a 4px-wide divider is 10 divider widths.
    drag(cx, "outer-divider", (0.5, 0.5), (10.5, 0.5), 4);
    assert_eq!(left.get_untracked(), 240.);
    drag(cx, "outer-divider", (0.5, 0.5), (100., 0.5), 4);
    assert_eq!(left.get_untracked(), 300., "clamped to max");
    // The inspector is sized from the right: dragging left grows it.
    drag(cx, "inner-divider", (0.5, 0.5), (-9.5, 0.5), 4);
    assert_eq!(right.get_untracked(), 190.);
    // Double-click restores the reset size.
    let center = cx.debug_bounds("outer-divider").unwrap().center();
    cx.simulate_event(gpui::MouseDownEvent {
        button: gpui::MouseButton::Left,
        position: center,
        modifiers: gpui::Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_event(gpui::MouseUpEvent {
        button: gpui::MouseButton::Left,
        position: center,
        modifiers: gpui::Modifiers::none(),
        click_count: 2,
    });
    assert_eq!(left.get_untracked(), 200.);
}

#[gpui::test]
fn tab_bars_select_navigate_and_close(cx: &mut TestAppContext) {
    let current = signal(1u32);
    let open = signal(vec![1u32, 2, 3]);
    let cx = mount(cx, move || {
        component(move || {
            move |_, _| {
                panel(
                    tab_bar("docs", current, open.get().into_iter().map(|d| (d, format!("Doc {d}"))))
                        .document()
                        .on_close(move |d| open.update(|o| o.retain(|x| *x != d))),
                )
            }
        })
    });
    ripplet::testing::click(cx, "docs-tab-2");
    assert_eq!(current.get_untracked(), 3);
    // Arrow keys move along the bar, wrapping.
    press(cx, "right");
    assert_eq!(current.get_untracked(), 1);
    press(cx, "left");
    assert_eq!(current.get_untracked(), 3);
    // The close button closes without selecting.
    ripplet::testing::click(cx, "docs-close-1");
    assert_eq!(open.get_untracked(), [1, 3]);
    assert_eq!(current.get_untracked(), 3);
    assert!(!ripplet::testing::exists(cx, "docs-tab-2"));
}

#[gpui::test]
fn each_typed_number_is_its_own_undo_step(cx: &mut TestAppContext) {
    let size = signal(10f32);
    let history = UndoHistory::new();
    history.track(size);
    let cx = mount(cx, move || {
        component(move || {
            // The wrong way round, which must not panic either.
            let field = move || number_field("size", size).range(50., 1.).history(history, "Size");
            move |_, _| panel(field())
        })
    });
    for to in ["20", "30"] {
        // Right of its scrub handle.
        let handle = cx.debug_bounds("size-scrub").unwrap();
        cx.simulate_click(
            gpui::point(handle.right() + px(20.), handle.center().y),
            gpui::Modifiers::default(),
        );
        cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
        cx.simulate_input(to);
        press(cx, "enter");
    }
    assert_eq!(size.get_untracked(), 30.);
    history.undo();
    assert_eq!(size.get_untracked(), 20.);
}

/// A pane that was made larger than the window is now leaves its divider in
/// reach, and dragging that takes effect at once.
#[gpui::test]
fn a_pane_larger_than_the_window_can_be_made_smaller(cx: &mut TestAppContext) {
    let slot = Rc::new(std::cell::Cell::new(None));
    let s = slot.clone();
    let cx = mount(cx, move || {
        component(move || {
            let size = signal(5000.);
            s.set(Some(size));
            move |_, _| {
                div().size_full().child(split(
                    "wide",
                    size,
                    div().size_full().debug_selector(|| "pane".into()),
                    div(),
                ))
            }
        })
    });
    settle(cx);
    let room = cx.update(|window, _| window.viewport_size().width);
    let edge = cx.debug_bounds("pane").unwrap().right();
    assert!(edge < room, "{edge:?} of {room:?}");
    let from = point(edge + px(2.), px(100.));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(from - point(px(300.), px(0.)), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(from - point(px(300.), px(0.)), MouseButton::Left, Modifiers::default());
    settle(cx);
    assert!(slot.get().unwrap().get_untracked() < f32::from(room) - 250.);
}
