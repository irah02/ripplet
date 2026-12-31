//! Devtools: component render stats, node counts and the panel.

use std::time::Duration;

use gpui::TestAppContext;
use ripplet::command;
use ripplet::prelude::*;
use ripplet::testing::{click, exists, mount, mount_app, press, settle};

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

#[gpui::test]
fn the_graph_tab_lists_nodes_and_follows_edges(cx: &mut TestAppContext) {
    use ripplet::testing::click;
    ripplet::devtools::enable();
    let count = signal(0i32);
    let cx = mount_app(cx, move || {
        component(move || {
            let doubled = derived(move || count.get() * 2);
            move |_, _| div().size_full().child(format!("{}", doubled.get()))
        })
    });
    press(cx, if cfg!(target_os = "macos") { "cmd-shift-d" } else { "ctrl-shift-d" });
    click(cx, "devtools-tabs-tab-1");
    // The graph is read on the next refresh (every 0.5s).
    for _ in 0..40 {
        if exists(cx, "devtools-graph-row-0") {
            break;
        }
        cx.executor().advance_clock(std::time::Duration::from_millis(100));
        settle(cx);
    }
    assert!(exists(cx, "devtools-graph-row-0"), "the graph lists nodes");

    // Walk the tree by keys (Right opens a scope or enters it, Down
    // moves on) until the selected node reads something.
    click(cx, "devtools-graph"); // focuses the tree
    press(cx, "home");
    let mut found = false;
    for _ in 0..200 {
        if exists(cx, "devtools-reads-0") {
            found = true;
            break;
        }
        press(cx, "right");
        if exists(cx, "devtools-reads-0") {
            found = true;
            break;
        }
        press(cx, "down");
    }
    assert!(found, "reached a node with a Reads edge");
    // Following the edge selects its source, which lists what reads it.
    click(cx, "devtools-reads-0");
    assert!(exists(cx, "devtools-read-by-0"), "the source shows its readers");
}

#[test]
fn type_names_are_shortened() {
    assert_eq!(ripplet::devtools::short_type("alloc::vec::Vec<alloc::string::String>"), "Vec<String>");
    assert_eq!(
        ripplet::devtools::short_type("core::option::Option<(i32, std::path::PathBuf)>"),
        "Option<(i32, PathBuf)>"
    );
}

#[gpui::test]
fn perf_hud_toggles_with_its_command_and_shortcut(cx: &mut TestAppContext) {
    ripplet::devtools::enable();
    ripplet::devtools::perf_hud(false);
    let cx = mount_app(cx, || component(|| move |_, _| div().size_full()));
    assert!(!exists(cx, "ripplet-perf-hud"));

    command::run("devtools.perf_hud", command::Args::new()).expect("the HUD command is registered");
    settle(cx);
    assert!(exists(cx, "ripplet-perf-hud"), "the command shows the HUD");
    assert!(!exists(cx, "ripplet-devtools"), "the panel stays closed");

    let keys = if cfg!(target_os = "macos") { "cmd-shift-h" } else { "ctrl-shift-h" };
    press(cx, keys);
    assert!(!exists(cx, "ripplet-perf-hud"), "the shortcut toggles it too");

    ripplet::devtools::perf_hud(true);
    settle(cx);
    assert!(exists(cx, "ripplet-perf-hud"));
    ripplet::devtools::perf_hud(false);
    settle(cx);
    assert!(!exists(cx, "ripplet-perf-hud"));
}

#[gpui::test]
fn performance_tab_records_frame_time_and_component_render_time(cx: &mut TestAppContext) {
    ripplet::devtools::enable();
    ripplet::devtools::perf_hud(false);
    let cx = mount_app(cx, || {
        component(move || {
            move |_, _| {
                std::thread::sleep(Duration::from_millis(1));
                div().size_full()
            }
        })
    });
    let keys = if cfg!(target_os = "macos") { "cmd-shift-d" } else { "ctrl-shift-d" };
    press(cx, keys);
    ripplet::testing::click(cx, "devtools-tabs-tab-2");
    assert!(exists(cx, "devtools-performance"), "the Performance tab renders");
    assert!(exists(cx, "devtools-perf-last"));
    assert!(exists(cx, "devtools-perf-over-budget"));
    assert!(exists(cx, "devtools-perf-renders"));

    for _ in 0..20 {
        if ripplet::devtools::perf_snapshot().frames > 0 {
            break;
        }
        cx.executor().advance_clock(Duration::from_millis(500));
        settle(cx);
    }
    let perf = ripplet::devtools::perf_snapshot();
    assert!(perf.frames > 0, "frames are recorded: {perf:?}");
    assert!(perf.last_frame.is_some());
    assert!(perf.average_frame.is_some());
    assert!(perf.worst_frame.is_some());
    assert!(perf.renders_per_frame >= 1.0);
    assert!(
        perf.components.iter().any(|c| {
            std::path::Path::new(c.location.file()).ends_with("tests/devtools.rs")
                && c.recent_renders > 0
                && c.recent_render_time >= Duration::from_micros(500)
        }),
        "the component's render closure time is measured: {perf:?}"
    );
    assert!(exists(cx, "devtools-perf-component-0"), "the top component list renders");

    let overview = ripplet::devtools::snapshot();
    assert!(
        overview
            .components
            .iter()
            .any(|c| std::path::Path::new(c.location.file()).ends_with("tests/devtools.rs")
                && c.recent_render_time >= Duration::from_micros(500)),
        "Overview snapshots carry recent render time too"
    );
}

/// A child that reads nothing that changes, defined at its own location.
fn still_child() -> Component {
    component(|| move |_, _| div().child("still"))
}

/// A child that reads `count`, for comparison.
fn reading_child(count: Signal<i32>) -> Component {
    component(move || move |_, _| div().child(format!("{}", count.get())))
}

#[gpui::test]
fn renders_caused_only_by_an_ancestor_are_counted_as_wasted(cx: &mut TestAppContext) {
    ripplet::devtools::enable();
    let parent_reads = signal(0i32);
    let child_reads = signal(0i32);
    let cx = mount(cx, move || {
        component(move || {
            move |_, _| {
                div()
                    .child(format!("{}", parent_reads.get()))
                    .child(still_child())
                    .child(reading_child(child_reads))
            }
        })
    });
    // This file's components, in source order: the two children above, then
    // the parent in this test.
    let mine = || {
        let mut list: Vec<_> = ripplet::devtools::snapshot()
            .components
            .into_iter()
            .filter(|c| std::path::Path::new(c.location.file()).ends_with("tests/devtools.rs"))
            .collect();
        list.sort_by_key(|c| c.location.line());
        list
    };
    let find = |line: Option<u32>| {
        mine().into_iter().find(|c| Some(c.location.line()) == line).expect("component is tracked")
    };
    settle(cx);
    let still_line = mine().first().map(|c| c.location.line());
    let reading_line = mine().get(1).map(|c| c.location.line());
    assert_eq!(find(still_line).recent_wasted_renders, 0, "the first render is never wasted");

    // The parent changes: both children re-render with it, neither needed to.
    parent_reads.set(1);
    settle(cx);
    assert_eq!(find(still_line).recent_wasted_renders, 1);
    assert_eq!(find(reading_line).recent_wasted_renders, 1);

    // The second child's own signal changes: its re-render is not wasted.
    child_reads.set(1);
    settle(cx);
    let reading = find(reading_line);
    assert_eq!(reading.recent_wasted_renders, 1, "{reading:?}");
    assert!(reading.recent_renders >= 3, "{reading:?}");
}

#[gpui::test]
fn the_overview_says_why_a_component_redrew(cx: &mut TestAppContext) {
    let count = signal(1);
    ripplet::devtools::enable();
    let cx = mount_app(cx, move || {
        component(move || {
            let double = derived_with_previous(move |_| count.get() * 2);
            move |_, _| div().child(double.get().to_string())
        })
    });
    press(cx, "secondary-shift-d");
    let of = || {
        let all = ripplet::devtools::snapshot().components;
        all.iter().find(|c| c.location.file().ends_with("devtools.rs") && c.renders > 0).unwrap().location
    };
    assert_eq!(ripplet::devtools::redraw_reason(of()), None, "nothing has changed yet");
    count.set(5);
    settle(cx);
    let why = ripplet::devtools::redraw_reason(of()).unwrap();
    assert!(why.contains("because memo i32") && why.contains("because signal i32"), "{why}");
    assert!(why.contains("was set at") && why.contains("devtools.rs:"), "{why}");

    click(cx, "devtools-component-0");
    assert!(exists(cx, "devtools-why"));
    // It doesn't grow with a long session, and knows the last reason.
    for i in 0..30_000 {
        count.set(i);
        if i % 1000 == 0 {
            settle(cx);
        }
    }
    settle(cx);
    assert!(ripplet::devtools::redraw_reason(of()).is_some());
    press(cx, "secondary-shift-d");
    assert_eq!(ripplet::devtools::redraw_reason(of()), None, "off when the panel is closed");
}
