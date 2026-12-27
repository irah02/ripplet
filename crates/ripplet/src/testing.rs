//! Testing helpers, like React Testing Library: mount a component in a real
//! (headless) GPUI window, then click, type and press keys.
//!
//! Enable with `ripplet = { version = "…", features = ["test-support"] }` in
//! `[dev-dependencies]`. Find elements by `.debug_selector(|| "name".into())`.
//!
//! ```no_run
//! #[gpui::test]
//! fn increments(cx: &mut gpui::TestAppContext) {
//!     let cx = ripplet::testing::mount(cx, counter);
//!     ripplet::testing::click(cx, "inc");
//!     assert!(ripplet::testing::exists(cx, "count-1"));
//! }
//! ```

use gpui::{Modifiers, TestAppContext, VisualTestContext};

use crate::component::{Component, Mounted};
pub use crate::picture::Picture;
pub use crate::trace::{Trace, TraceStep, WorkCounts};

/// Installs Ripplet, opens a window with `root()` and renders it.
pub fn mount(cx: &mut TestAppContext, root: impl FnOnce() -> Component + 'static) -> &mut VisualTestContext {
    let _step = crate::trace::open_step("mount");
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
    let _step = crate::trace::open_step("mount_app");
    cx.update(crate::init);
    let (_view, vcx) = cx.add_window_view(move |window, cx| crate::app::Shell::new(root(), None, window, cx));
    vcx.run_until_parked();
    vcx
}

/// Clicks the centre of the element with this debug selector. Panics if absent.
pub fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let _step = crate::trace::step(|| format!("click({selector})"));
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
    let _step = crate::trace::step(|| format!("drag({selector})"));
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
    let _step = crate::trace::step(|| format!("type_text({text:?})"));
    cx.simulate_input(text);
    cx.run_until_parked();
}

/// Presses and releases keys, space-separated: `press(cx, "ctrl-a backspace enter")`.
///
/// Each key is released before the next is pressed, as on a real keyboard,
/// so Enter and Space activate a focused button (GPUI clicks on release).
pub fn press(cx: &mut VisualTestContext, keys: &str) {
    let _step = crate::trace::step(|| format!("press({keys})"));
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
    let _step = crate::trace::step(|| "settle".to_string());
    cx.run_until_parked();
}

/// Records what this thread does from now until the returned [`Trace`] is
/// dropped: signal writes, memo and effect runs, renders, mounts and commands,
/// grouped by the helper call that caused them. Print it to see them, or hold
/// a step to its [`WorkCounts`], which don't vary between machines:
///
/// ```no_run
/// # fn counter() -> ripplet::Component { todo!() }
/// # fn test(cx: &mut gpui::TestAppContext) {
/// use ripplet::testing::{click, mount, trace};
///
/// let trace = trace();
/// let cx = mount(cx, counter);
/// let before = trace.work();
/// click(cx, "inc");
/// let work = trace.work() - before;
/// assert_eq!((work.writes, work.needed_renders()), (1, 1));
/// println!("{trace}");
/// # }
/// ```
///
/// To see a test's trace without changing it, set `RIPPLET_TRACE`:
/// `RIPPLET_TRACE=1 cargo test increments -- --nocapture` prints each step as
/// it ends. Times include the test platform's, not a real GPU's: compare them
/// with each other only.
///
/// Panics if this thread is already being traced.
pub fn trace() -> Trace {
    Trace::start()
}

/// Plays a [`Recording`](crate::recorder::Recording) to the mounted app: sets
/// the tracked signals as they were, runs each command, and compares what
/// they did with the recording. Fails at the first step that goes
/// differently, saying how.
///
/// A command that panicked when recorded is run too, so the test panics until
/// the bug is fixed.
pub fn replay(cx: &mut VisualTestContext, recording: &crate::recorder::Recording) -> Result<(), String> {
    crate::recorder::replay(recording, |what| {
        let _step = crate::trace::step(|| format!("replay({what})"));
        cx.run_until_parked();
    })
}

/// How many GPU images Ripplet has freed so far on this thread (from
/// [`image`](crate::image) changes and unmounts). For leak tests.
pub fn images_freed() -> usize {
    crate::scheduler::images_freed()
}
