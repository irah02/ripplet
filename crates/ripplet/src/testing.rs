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
    // The test platform draws a window that needs it at the next update.
    cx.update(|_, _| {});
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

/// Something a screen reader is told about, from [`screen_reader`].
#[derive(Clone, Debug, PartialEq)]
pub struct Spoken {
    /// What it is: `"Button"`, `"Dialog"`, … (the name of a [`gpui::Role`]).
    pub role: String,
    /// What it is called: its label, or else its placeholder. Empty if it has
    /// neither, which is a mistake for anything that can be clicked.
    pub name: String,
    /// What it holds: the text of a field, the choice of a select.
    pub value: String,
    /// Whether it can be clicked.
    pub clickable: bool,
    /// Whether it is the chosen one of its list.
    pub selected: bool,
    /// Where it was made, in a debug build: `src/toolbar.rs:41:9`.
    pub source: String,
}

/// What a screen reader is told about the window, in reading order. It isn't
/// told of elements without a [`role`](gpui::StatefulInteractiveElement::role)
/// at all, nor of plain text: `gpui::text!("…")` makes text that it is told of,
/// with the text as its `value`.
///
/// Check with it that nothing clickable is without a name:
///
/// ```no_run
/// # fn toolbar() -> ripplet::Component { todo!() }
/// # fn test(cx: &mut gpui::TestAppContext) {
/// use ripplet::testing::{mount, screen_reader};
///
/// let cx = mount(cx, toolbar);
/// let unnamed: Vec<_> =
///     screen_reader(cx).into_iter().filter(|s| s.clickable && s.name.is_empty()).collect();
/// assert!(unnamed.is_empty(), "{unnamed:#?}");
/// # }
/// ```
pub fn screen_reader(cx: &mut VisualTestContext) -> Vec<Spoken> {
    let _step = crate::trace::step(|| "screen_reader".to_string());
    if !cx.update(|window, _| window.is_a11y_active()) {
        cx.simulate_accessibility_activation();
    }
    // It reads the window in front.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let tree = cx.update(|window, _| window.debug_a11y_tree_json()).unwrap_or_default();
    let tree: serde_json::Value = serde_json::from_str(&tree).unwrap_or_default();
    let mut out = Vec::new();
    let mut waiting: Vec<&str> = tree["root"].as_str().into_iter().collect();
    while let Some(id) = waiting.pop() {
        let node = &tree["nodes"][id];
        let text =
            |key: &str| node["aria"][key].as_str().unwrap_or_default().trim_end_matches('\u{a0}').to_string();
        let can = |action: &str| {
            node["aria"]["on_action"].as_array().is_some_and(|a| a.iter().any(|a| a == action))
        };
        out.push(Spoken {
            role: text("role"),
            name: Some(text("label")).filter(|l| !l.is_empty()).unwrap_or_else(|| text("placeholder")),
            value: text("value"),
            clickable: can("Click"),
            selected: node["aria"]["selected"] == true,
            source: node["source_location"].as_str().unwrap_or_default().to_string(),
        });
        waiting.extend(node["children"].as_array().into_iter().flatten().rev().filter_map(|c| c.as_str()));
    }
    out
}

/// Something wrong with a window's layout, from [`check_layout`].
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutProblem {
    /// The size of the window it was seen at.
    pub window: (f32, f32),
    /// What is wrong: "`save` reaches 40 pixels out at the right".
    pub what: String,
}

impl std::fmt::Display for LayoutProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "at {}×{}: {}", self.window.0, self.window.1, self.what)
    }
}

/// Gives the window each of `sizes` in turn, and says what doesn't work there:
///
/// * an element of `needed` (by its debug selector) that isn't drawn, has no
///   size or isn't wholly inside the window. An open dialog is always looked
///   at. Name what must be in view; what may be scrolled to is not for here.
/// * something clickable without a name, which a screen reader can only call
///   "button".
///
/// The window has its old size again afterwards. An element that is inside the
/// window but cut off by one around it is not noticed: GPUI doesn't tell.
///
/// ```no_run
/// # fn editor() -> ripplet::Component { todo!() }
/// # fn test(cx: &mut gpui::TestAppContext) {
/// use ripplet::testing::{check_layout, mount};
///
/// let cx = mount(cx, editor);
/// let problems = check_layout(cx, &[(1280., 800.), (800., 600.), (480., 640.)], &["save", "zoom"]);
/// assert!(problems.is_empty(), "{problems:#?}");
/// # }
/// ```
pub fn check_layout(
    cx: &mut VisualTestContext,
    sizes: &[(f32, f32)],
    needed: &[&'static str],
) -> Vec<LayoutProblem> {
    let _step = crate::trace::step(|| "check_layout".to_string());
    // What layout rounds away.
    const SLACK: f32 = 1.;
    let before = cx.update(|window, _| window.viewport_size());
    let mut problems = Vec::new();
    for &(w, h) in sizes {
        cx.simulate_resize(gpui::size(gpui::px(w), gpui::px(h)));
        settle(cx);
        let mut say = |what: String| problems.push(LayoutProblem { window: (w, h), what });
        let dialog = cx.debug_bounds("modal").map(|_| "modal");
        for name in needed.iter().copied().chain(dialog.filter(|d| !needed.contains(d))) {
            let Some(at) = cx.debug_bounds(name) else {
                say(format!("`{name}` isn't there"));
                continue;
            };
            let (left, top) = (f32::from(at.left()), f32::from(at.top()));
            let (right, bottom) = (f32::from(at.right()), f32::from(at.bottom()));
            if right - left < 1. || bottom - top < 1. {
                say(format!("`{name}` has no size: {:.0}×{:.0}", right - left, bottom - top));
            }
            for (side, out) in [("left", -left), ("top", -top), ("right", right - w), ("bottom", bottom - h)]
            {
                if out > SLACK {
                    say(format!("`{name}` reaches {out:.0} pixels out at the {side}"));
                }
            }
        }
        for s in screen_reader(cx).into_iter().filter(|s| s.clickable && s.name.is_empty()) {
            say(format!("a clickable {} has no name ({})", s.role, s.source));
        }
    }
    cx.simulate_resize(before);
    settle(cx);
    problems
}

/// What Ripplet has warned about so far on this thread, in a debug build: two
/// components side by side with the same key. It prints it too.
pub fn warnings() -> Vec<String> {
    crate::component::warnings()
}
