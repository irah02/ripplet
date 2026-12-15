//! Testing helpers, like React Testing Library: mount a component in a real
//! (headless) GPUI window, then click, type and press keys.
//!
//! Enable with `ripplet = { version = "…", features = ["test-support"] }` in
//! `[dev-dependencies]`. Find elements by `.debug_selector(|| "name".into())`.
//!
//! ```ignore
//! #[gpui::test]
//! fn increments(cx: &mut gpui::TestAppContext) {
//!     let cx = ripplet::testing::mount(cx, counter);
//!     ripplet::testing::click(cx, "inc");
//!     assert!(ripplet::testing::exists(cx, "count-1"));
//! }
//! ```

use gpui::{Modifiers, TestAppContext, VisualTestContext};

use crate::component::{Component, Mounted};

/// Installs Ripplet, opens a window with `root()` and renders it.
pub fn mount(cx: &mut TestAppContext, root: impl FnOnce() -> Component + 'static) -> &mut VisualTestContext {
    cx.update(crate::init);
    let (_view, vcx) = cx.add_window_view(move |window, cx| Mounted::from_component(root(), window, cx));
    vcx.run_until_parked();
    vcx
}

/// Like [`mount`], plus the toast layer [`crate::App`] adds.
pub fn mount_app(
    cx: &mut TestAppContext,
    root: impl FnOnce() -> Component + 'static,
) -> &mut VisualTestContext {
    cx.update(crate::init);
    let (_view, vcx) = cx.add_window_view(move |window, cx| crate::app::Shell::new(root(), None, window, cx));
    vcx.run_until_parked();
    vcx
}

/// Clicks the centre of the element with this debug selector. Panics if absent.
pub fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector).unwrap_or_else(|| panic!("no element `{selector}`"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

/// Drags with the left button from `from` to `to`, fractions (0..=1) of the
/// element's size, in `steps` moves, then releases. Works with
/// [`drag_area`](crate::drag_area) and every control built on it.
pub fn drag(
    cx: &mut VisualTestContext,
    selector: &'static str,
    from: (f32, f32),
    to: (f32, f32),
    steps: usize,
) {
    use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, point};
    let bounds = cx.debug_bounds(selector).unwrap_or_else(|| panic!("no element `{selector}`"));
    let at = |(fx, fy): (f32, f32)| {
        point(bounds.origin.x + bounds.size.width * fx, bounds.origin.y + bounds.size.height * fy)
    };
    let start = at(from);
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: start,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    let steps = steps.max(1);
    for i in 1..=steps {
        let f = i as f32 / steps as f32;
        let p = at((from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f));
        cx.simulate_event(MouseMoveEvent {
            position: p,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::none(),
        });
    }
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: at(to),
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    cx.run_until_parked();
}

/// Whether an element with this debug selector was painted in the last frame.
pub fn exists(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.run_until_parked();
    cx.debug_bounds(selector).is_some()
}

/// Types text into the focused input.
pub fn type_text(cx: &mut VisualTestContext, text: &str) {
    cx.simulate_input(text);
    cx.run_until_parked();
}

/// Presses and releases keys, space-separated: `press(cx, "ctrl-a backspace enter")`.
///
/// Each key is released before the next is pressed, as on a real keyboard,
/// so Enter and Space activate a focused button (GPUI clicks on release).
pub fn press(cx: &mut VisualTestContext, keys: &str) {
    let os = cx.read(|cx| cx.platform_info().os);
    for key in keys.split_whitespace() {
        cx.simulate_keystrokes(key);
        if let Ok(keystroke) = gpui::Keystroke::parse_with_os(key, os) {
            cx.simulate_event(gpui::KeyUpEvent { keystroke });
        }
    }
    cx.run_until_parked();
}

/// Runs pending effects, tasks and renders.
pub fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
}

/// How many GPU images Ripplet has freed so far on this thread (from
/// [`image`](crate::image) changes and unmounts). For leak tests.
pub fn images_freed() -> usize {
    crate::scheduler::images_freed()
}
