//! Windows that reopen as they were left.

use std::time::Duration;

use gpui::{AnyWindowHandle, Bounds, TestAppContext, WindowBounds, point, size};
use ripplet::prelude::*;

fn open(cx: &mut TestAppContext, key: &'static str) -> AnyWindowHandle {
    let before = cx.windows();
    cx.update(|cx| {
        let new = NewWindow::new("Notes").size(500., 400.).min_size(200., 100.).remember(key);
        open_window(cx, new, || component(|| |_, _| div()));
    });
    cx.run_until_parked();
    cx.windows().into_iter().find(|w| !before.contains(w)).unwrap()
}

fn bounds(cx: &mut TestAppContext, window: AnyWindowHandle) -> WindowBounds {
    window.update(cx, |_, window, _| window.window_bounds()).unwrap()
}

fn wait(cx: &mut TestAppContext) {
    for _ in 0..2 {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
}

fn close(cx: &mut TestAppContext, window: AnyWindowHandle) {
    window.update(cx, |_, window, _| window.remove_window()).unwrap();
    cx.run_until_parked();
}

#[gpui::test]
fn a_window_reopens_with_the_size_it_had(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("ripplet-remember-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let file = dir.join("state.json");
    cx.update(|cx| {
        ripplet::init(cx);
        ripplet::persist::set_location(&file);
    });
    let windowed = |x: f32, y: f32, w: f32, h: f32| {
        WindowBounds::Windowed(Bounds::new(point(px(x), px(y)), size(px(w), px(h))))
    };

    // The first time: the size it asks for, in the middle of 1920 × 1080.
    let first = open(cx, "notes");
    assert_eq!(bounds(cx, first), windowed(710., 340., 500., 400.));
    cx.simulate_window_resize(first, size(px(800.), px(600.)));
    wait(cx);

    // One more like it doesn't cover it.
    let second = open(cx, "notes");
    assert_eq!(bounds(cx, second), windowed(738., 368., 800., 600.));
    close(cx, second);
    close(cx, first);

    // After a restart, with what the file says.
    ripplet::persist::flush();
    cx.update(|_| ripplet::persist::set_location(&file));
    let again = open(cx, "notes");
    assert_eq!(bounds(cx, again), windowed(710., 340., 800., 600.));
    let other = open(cx, "other");
    assert_eq!(bounds(cx, other), windowed(710., 340., 500., 400.), "another key, another place");
    close(cx, again);
    close(cx, other);

    // A display that is gone, a window smaller than it may be now.
    let stored = r#"{"window:notes": {"width": 50, "height": 300, "at": [5000, 10], "display": "gone"}}"#;
    std::fs::write(&file, stored).unwrap();
    cx.update(|_| ripplet::persist::set_location(&file));
    let moved = open(cx, "notes");
    assert_eq!(bounds(cx, moved), windowed(860., 390., 200., 300.));
    close(cx, moved);

    std::fs::write(&file, r#"{"window:notes": {"width": 640, "height": 480, "state": "fullscreen"}}"#)
        .unwrap();
    cx.update(|_| ripplet::persist::set_location(&file));
    let full = open(cx, "notes");
    assert!(full.update(cx, |_, window, _| window.is_fullscreen()).unwrap());
    close(cx, full);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Closed right after it was resized, a window still reopens in that size.
#[gpui::test]
fn a_window_closed_at_once_is_remembered_as_it_was(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("ripplet-remember-now-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    cx.update(|cx| {
        ripplet::init(cx);
        ripplet::persist::set_location(dir.join("state.json"));
    });
    let first = open(cx, "quick");
    wait(cx);
    cx.simulate_window_resize(first, size(px(700.), px(500.)));
    close(cx, first);
    let again = open(cx, "quick");
    let WindowBounds::Windowed(now) = bounds(cx, again) else { panic!("not maximized") };
    assert_eq!(now.size, size(px(700.), px(500.)));
    close(cx, again);
    let _ = std::fs::remove_dir_all(&dir);
}
