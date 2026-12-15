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
