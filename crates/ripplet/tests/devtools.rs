//! Devtools: component render stats, node counts and the panel.

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{exists, mount, mount_app, press, settle};

/// Defined above the tests, so it's this file's first component location.
fn counter(count: Signal<i32>) -> Component {
    component(move || move |_, _| div().child(format!("{}", count.get())))
}

#[gpui::test]
fn counts_renders_and_live_instances_per_component(cx: &mut TestAppContext) {
    ripplet::devtools::enable();
    let count = signal(0);
    let show = signal(true);
    let cx =
        mount(cx, move || component(move || move |_, _| div().children(show.get().then(|| counter(count)))));
    let stats = |cx: &mut gpui::VisualTestContext| {
        settle(cx);
        ripplet::devtools::snapshot()
            .components
            .into_iter()
            // Path comparison, so `\` separators on Windows match too.
            .filter(|c| std::path::Path::new(c.location.file()).ends_with("tests/devtools.rs"))
            .min_by_key(|c| c.location.line())
    };
    let first = stats(cx).expect("counter is tracked");
    assert_eq!((first.live, first.renders), (1, 1));

    count.set(1);
    count.set(2); // batched into one frame
    settle(cx);
    count.set(3);
    let after = stats(cx).unwrap();
    assert_eq!(after.live, 1);
    assert!(after.renders >= 3, "re-renders counted: {after:?}");
    assert_eq!(after.recent_renders as u64, after.renders, "all within the last second");

    show.set(false);
    assert_eq!(stats(cx).unwrap().live, 0, "unmount counted");
    assert!(ripplet::devtools::snapshot().nodes.renders >= 1, "root is still mounted");
}

#[gpui::test]
fn the_panel_toggles_with_its_shortcut(cx: &mut TestAppContext) {
    ripplet::devtools::enable();
    let cx = mount_app(cx, || component(|| move |_, _| div().size_full()));
    assert!(!exists(cx, "ripplet-devtools"));
    let keys = if cfg!(target_os = "macos") { "cmd-shift-d" } else { "ctrl-shift-d" };
    press(cx, keys);
    assert!(exists(cx, "ripplet-devtools"));
    press(cx, keys);
    assert!(!exists(cx, "ripplet-devtools"));
}
