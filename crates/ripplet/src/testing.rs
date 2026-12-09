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
    let (_view, vcx) = cx.add_window_view(move |window, cx| crate::app::Shell::new(root(), window, cx));
    vcx.run_until_parked();
    vcx
}

/// Clicks the centre of the element with this debug selector. Panics if absent.
pub fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector).unwrap_or_else(|| panic!("no element `{selector}`"));
    cx.simulate_click(bounds.center(), Modifiers::none());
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

/// Presses keys, space-separated: `press(cx, "ctrl-a backspace enter")`.
pub fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

/// Runs pending effects, tasks and renders.
pub fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
}
