//! Drag and drop between elements, and of files.

use std::path::PathBuf;

use gpui::{ExternalPaths, FileDropEvent, Modifiers, MouseButton, TestAppContext, VisualTestContext, point};
use ripplet::prelude::*;
use ripplet::testing::{mount, settle};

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

#[gpui::test]
fn values_and_files_drop_on_targets_of_their_type(cx: &mut TestAppContext) {
    let dropped = signal(Vec::<String>::new());
    let cx = mount(cx, move || {
        component(move || {
            move |_, _| {
                let name = |s: &'static str| div().id(s).debug_selector(move || s.into()).size(px(80.));
                sized(
                    div()
                        .flex()
                        .child(name("card").draggable(7u32, |n| div().child(n.to_string())))
                        .child(
                            name("wrong")
                                .drop_target(move |_: &String| dropped.update(|d| d.push("wrong".into()))),
                        )
                        .child(
                            name("right")
                                .drop_target(move |n: &u32| dropped.update(|d| d.push(n.to_string())))
                                .drop_files(move |files| {
                                    dropped
                                        .update(|d| d.extend(files.iter().map(|f| f.display().to_string())))
                                }),
                        ),
                )
            }
        })
    });
    settle(cx);
    drag_to(cx, "card", "wrong", (0.5, 0.5));
    assert!(dropped.get_untracked().is_empty());
    drag_to(cx, "card", "right", (0.5, 0.5));
    assert_eq!(dropped.get_untracked(), ["7"]);
    let position = cx.debug_bounds("right").unwrap().center();
    let paths = ExternalPaths([PathBuf::from("/a.png")].into_iter().collect());
    cx.simulate_event(FileDropEvent::Entered { position, paths });
    cx.simulate_event(FileDropEvent::Submit { position });
    settle(cx);
    assert_eq!(dropped.get_untracked(), ["7", "/a.png"]);
}
