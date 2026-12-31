//! Devtools: live reactive-node counts, per-component render stats, a frame
//! time HUD and a Performance tab.
//!
//! Turn it on with [`App::devtools`](crate::App::devtools) or by running
//! the app with `RIPPLET_DEVTOOLS=1`, then press Ctrl+Shift+D (Cmd+Shift+D
//! on macOS) to show the panel. `RIPPLET_DEVTOOLS=open` starts with it shown,
//! `RIPPLET_DEVTOOLS=graph` on its Graph tab, and `RIPPLET_DEVTOOLS=perf` with
//! the performance HUD on. The HUD can also be turned on with
//! [`App::perf_hud`](crate::App::perf_hud), the `devtools.perf_hud` command
//! (Ctrl+Shift+H / Cmd+Shift+H on macOS) or [`perf_hud`]. While devtools are
//! off, the hooks cost one flag check.
//!
//! The Performance tab shows frame time (last, average and worst over the
//! last 2 s), frames over the 16.7 ms budget, component renders per frame,
//! and the components that spent the most time rendering in the last second.
//! Frame time is measured with `Instant` around Ripplet's component render
//! closures and the shell's own render; GPUI layout and painting outside
//! those closures are not included. The optional HUD is a compact overlay
//! with the same numbers.
//!
//! [`snapshot`] gives the Overview numbers to code, e.g. in a leak test, and
//! [`perf_snapshot`] the Performance numbers.
//!
//! The Graph tab shows the live reactive graph: every scope, signal, memo,
//! effect and render as a tree by owner, labelled with its type and where
//! it was created. Nodes that changed in the last half second are marked
//! `●`. Select one to see how often it changed, what it reads and what
//! reads it; click those to follow the edges. The data comes from
//! [`ripplet_reactive::graph`].

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use std::collections::HashSet;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Div, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    div, px,
};
use ripplet_reactive::{
    GraphNode, NodeId, NodeKind, NodeStats, Signal, current_owner, graph, node_stats, on_cleanup, signal,
    untrack,
};

use crate::icons::Icon;
use crate::tree::{TreeItem, tree_view};

use crate::command::{self, Command};
use crate::component::{Component, component};
use crate::scheduler::{sleep, spawn_local};
use crate::ui::{Theme, use_theme};

mod perf;
use perf::{ComponentTime, FrameHistory, FrameSample, Loc, RENDER_WINDOW, RenderEvent, location_order};

#[derive(Default)]
struct Entry {
    live: usize,
    renders: u64,
}

#[derive(Default)]
struct Stats {
    components: HashMap<Loc, Entry>,
    recent: VecDeque<RenderEvent>,
    frames: FrameHistory,
    /// When the frame currently being rendered started, if one is open.
    frame_started: Option<Instant>,
    /// Render time accumulated in the current frame.
    frame_time: Duration,
    /// Component renders in the current frame.
    frame_renders: usize,
}

thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(false) };
    static STATS: RefCell<Stats> = RefCell::new(Stats::default());
    static PERF_HUD: RefCell<Option<Signal<bool>>> = const { RefCell::new(None) };
    static PERF_HUD_CONFIGURED: Cell<bool> = const { Cell::new(false) };
}

/// Starts collecting stats on this thread. [`App::devtools`](crate::App::devtools)
/// calls it; call it yourself in tests.
pub fn enable() {
    ENABLED.with(|e| e.set(true));
}

/// Whether stats are being collected on this thread (see [`enable`]).
pub fn is_enabled() -> bool {
    ENABLED.with(|e| e.get())
}

fn hud_signal() -> Signal<bool> {
    if let Some(signal) = PERF_HUD.with(|cell| *cell.borrow()) {
        return signal;
    }
    let (root, signal) = ripplet_reactive::Root::new(|| signal(false));
    std::mem::forget(root); // app-lifetime toggle shared by every window
    PERF_HUD.with(|cell| *cell.borrow_mut() = Some(signal));
    signal
}

/// Shows or hides the performance HUD on this thread. Turning it on also
/// enables devtools. [`App::perf_hud`](crate::App::perf_hud) calls this;
/// `RIPPLET_DEVTOOLS=perf` and the `devtools.perf_hud` command toggle it too.
pub fn perf_hud(on: bool) {
    if on {
        enable();
    }
    PERF_HUD_CONFIGURED.with(|configured| configured.set(true));
    untrack(|| hud_signal().set(on));
}

/// Whether the performance HUD is shown on this thread (see [`perf_hud`]).
pub fn is_perf_hud() -> bool {
    hud_signal().get_untracked()
}

fn set_perf_hud_from_env(on: bool) {
    untrack(|| hud_signal().set(on));
}

fn own(location: Loc) -> bool {
    location.file() == file!()
}

fn record(location: Loc, f: impl FnOnce(&mut Stats, Loc)) {
    if is_enabled() && !own(location) {
        STATS.with(|s| f(&mut s.borrow_mut(), location));
    }
}

pub(crate) fn mounted(location: Loc) {
    crate::trace::mounted(location);
    record(location, |s, l| s.components.entry(l).or_default().live += 1);
}

pub(crate) fn unmounted(location: Loc) {
    crate::trace::unmounted(location);
    record(location, |s, l| {
        if let Some(e) = s.components.get_mut(l) {
            e.live = e.live.saturating_sub(1);
        }
    });
}

/// Measures one component render closure. Dropping it records the render's
/// count and duration. When devtools are off this is a flag check and a
/// no-op drop.
pub(crate) struct RenderTimer {
    location: Loc,
    started: Option<Instant>,
    wasted: bool,
}

impl Drop for RenderTimer {
    fn drop(&mut self) {
        let Some(started) = self.started else { return };
        let elapsed = started.elapsed();
        let now = Instant::now();
        STATS.with(|s| {
            let mut s = s.borrow_mut();
            s.components.entry(self.location).or_default().renders += 1;
            s.recent.push_back(RenderEvent {
                at: now,
                location: self.location,
                duration: elapsed,
                wasted: self.wasted,
            });
            trim(&mut s.recent, now);
            if s.frame_started.is_some() {
                s.frame_time += elapsed;
                s.frame_renders += 1;
            }
        });
    }
}

pub(crate) fn rendered(location: Loc, wasted: bool) -> RenderTimer {
    let started = (is_enabled() && !own(location)).then(Instant::now);
    RenderTimer { location, started, wasted }
}

/// Measures the shell's own render as part of the current frame and records
/// the previous frame when the next one starts. When devtools are off this
/// is a flag check.
pub(crate) struct FrameTimer {
    started: Option<Instant>,
}

impl Drop for FrameTimer {
    fn drop(&mut self) {
        let Some(started) = self.started else { return };
        let elapsed = started.elapsed();
        STATS.with(|s| {
            let mut s = s.borrow_mut();
            if s.frame_started.is_some() {
                s.frame_time += elapsed;
            }
        });
    }
}

pub(crate) fn frame() -> FrameTimer {
    if !is_enabled() {
        return FrameTimer { started: None };
    }
    let now = Instant::now();
    STATS.with(|s| {
        let mut s = s.borrow_mut();
        if let Some(at) = s.frame_started.take() {
            let duration = std::mem::take(&mut s.frame_time);
            let renders = std::mem::take(&mut s.frame_renders);
            if renders > 0 {
                s.frames.record(at, duration, renders);
            }
        }
        s.frame_time = Duration::ZERO;
        s.frame_renders = 0;
        s.frame_started = Some(now);
    });
    FrameTimer { started: Some(now) }
}

fn trim(recent: &mut VecDeque<RenderEvent>, now: Instant) {
    while recent.front().is_some_and(|e| now.saturating_duration_since(e.at) > RENDER_WINDOW) {
        recent.pop_front();
    }
}

/// One component definition site (the `component(..)` call's location).
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ComponentStats {
    /// Where the `component(..)` call is in the source.
    pub location: Loc,
    /// Instances mounted now.
    pub live: usize,
    /// Renders since devtools were enabled, across all instances.
    pub renders: u64,
    /// Renders in the last second.
    pub recent_renders: usize,
    /// Time spent in renders in the last second, across all instances.
    pub recent_render_time: Duration,
    /// Renders in the last second where nothing the component reads had
    /// changed: an ancestor re-rendered and took it along. A component with
    /// many of these is worth [`Component::cached`](crate::Component::cached).
    pub recent_wasted_renders: usize,
}

/// What devtools know right now.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Snapshot {
    /// Live reactive nodes by kind.
    pub nodes: NodeStats,
    /// Most rendered in the last second first, then most rendered overall.
    pub components: Vec<ComponentStats>,
}

fn component_stats(s: &Stats, now: Instant) -> Vec<ComponentStats> {
    let recent: HashMap<Loc, ComponentTime> =
        perf::summarize_components(s.recent.iter(), now).into_iter().map(|c| (c.location, c)).collect();
    let mut list: Vec<_> = s
        .components
        .iter()
        .map(|(location, entry)| {
            let location: Loc = location;
            let recent = recent.get(&location);
            ComponentStats {
                location,
                live: entry.live,
                renders: entry.renders,
                recent_renders: recent.map_or(0, |r| r.renders),
                recent_render_time: recent.map_or(Duration::ZERO, |r| r.time),
                recent_wasted_renders: recent.map_or(0, |r| r.wasted),
            }
        })
        .collect();
    // By place last, so that equal ones don't change places by themselves.
    list.sort_by(|a, b| {
        (b.recent_renders, b.renders, b.live)
            .cmp(&(a.recent_renders, a.renders, a.live))
            .then_with(|| location_order(a.location, b.location))
    });
    list
}

/// What devtools know right now: node counts and per-component render stats.
pub fn snapshot() -> Snapshot {
    let now = Instant::now();
    let components = STATS.with(|s| {
        let mut s = s.borrow_mut();
        trim(&mut s.recent, now);
        component_stats(&s, now)
    });
    Snapshot { nodes: node_stats(), components }
}

/// Performance numbers from devtools: frame-time statistics over the last
/// two seconds and the components that spent the most time rendering in the
/// last second.
///
/// Frame time is the time spent in Ripplet component render closures during
/// a frame, plus the shell's own render; GPUI layout and painting outside
/// those closures are not included.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct PerfSnapshot {
    /// The last frame's render time, if a frame has been recorded.
    pub last_frame: Option<Duration>,
    /// Average frame render time over the last two seconds.
    pub average_frame: Option<Duration>,
    /// Worst frame render time over the last two seconds.
    pub worst_frame: Option<Duration>,
    /// Frames over the 16.7 ms budget in the last two seconds.
    pub frames_over_budget: usize,
    /// Frames recorded in the last two seconds.
    pub frames: usize,
    /// Average component renders per frame over the last two seconds.
    pub renders_per_frame: f32,
    /// Component definition sites sorted by render time in the last second,
    /// slowest first.
    pub components: Vec<ComponentStats>,
}

/// What devtools know about frame and render cost right now.
pub fn perf_snapshot() -> PerfSnapshot {
    let now = Instant::now();
    let (summary, mut components) = STATS.with(|s| {
        let mut s = s.borrow_mut();
        trim(&mut s.recent, now);
        s.frames.trim(now);
        let current = s.frame_started.and_then(|at| {
            (s.frame_renders > 0).then_some(FrameSample {
                at,
                duration: s.frame_time,
                renders: s.frame_renders,
            })
        });
        let summary = s.frames.summary(now, current);
        (summary, component_stats(&s, now))
    });
    components.retain(|c| c.recent_renders > 0);
    components.sort_by(|a, b| {
        (b.recent_render_time, b.recent_renders, b.renders)
            .cmp(&(a.recent_render_time, a.recent_renders, a.renders))
            .then_with(|| location_order(a.location, b.location))
    });
    PerfSnapshot {
        last_frame: summary.last,
        average_frame: summary.average,
        worst_frame: summary.worst,
        frames_over_budget: summary.over_budget,
        frames: summary.frames,
        renders_per_frame: summary.renders_per_frame,
        components,
    }
}

fn format_duration(duration: Duration) -> String {
    format!("{:.2} ms", duration.as_secs_f64() * 1000.0)
}

fn format_optional(duration: Option<Duration>) -> String {
    duration.map(format_duration).unwrap_or_else(|| "—".into())
}

fn metric_row(label: impl Into<String>, value: String, t: Theme) -> Div {
    div().flex().justify_between().gap_4().child(label.into()).child(div().text_color(t.text).child(value))
}

fn perf_metrics(perf: &PerfSnapshot, t: Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            metric_row("Last frame", format_optional(perf.last_frame), t)
                .debug_selector(|| "devtools-perf-last".into()),
        )
        .child(
            metric_row("Average (2 s)", format_optional(perf.average_frame), t)
                .debug_selector(|| "devtools-perf-average".into()),
        )
        .child(
            metric_row("Worst (2 s)", format_optional(perf.worst_frame), t)
                .debug_selector(|| "devtools-perf-worst".into()),
        )
        .child(
            metric_row("Over 16.7 ms (2 s)", format!("{} of {}", perf.frames_over_budget, perf.frames), t)
                .debug_selector(|| "devtools-perf-over-budget".into()),
        )
        .child(
            metric_row("Component renders / frame", format!("{:.1}", perf.renders_per_frame), t)
                .debug_selector(|| "devtools-perf-renders".into()),
        )
}

fn perf_component_rows(perf: &PerfSnapshot, t: Theme, limit: usize) -> Div {
    div().flex().flex_col().gap_1().children(perf.components.iter().take(limit).enumerate().map(|(i, c)| {
        let selector = format!("devtools-perf-component-{i}");
        div()
            .debug_selector(move || selector.clone())
            .flex()
            .justify_between()
            .gap_2()
            .text_color(if c.recent_render_time > perf::FRAME_BUDGET { t.danger } else { t.text })
            .child(short(c.location))
            .child(if c.recent_wasted_renders > 0 {
                format!(
                    "{} · {}× ({} wasted)",
                    format_duration(c.recent_render_time),
                    c.recent_renders,
                    c.recent_wasted_renders
                )
            } else {
                format!("{} · {}×", format_duration(c.recent_render_time), c.recent_renders)
            })
    }))
}

fn performance_panel(perf: &PerfSnapshot, tabs: impl IntoElement, t: Theme) -> Div {
    div()
        .debug_selector(|| "ripplet-devtools".into())
        .absolute()
        .bottom_3()
        .right_3()
        .w(px(420.))
        .max_h(px(520.))
        .overflow_hidden()
        .p_3()
        .flex()
        .flex_col()
        .gap_1()
        .rounded(px(8.))
        .border_1()
        .border_color(t.border)
        .bg(t.surface)
        .text_xs()
        .text_color(t.muted)
        .shadow_lg()
        .child(tabs)
        .child(
            div()
                .debug_selector(|| "devtools-performance".into())
                .mt_1()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_sm().text_color(t.text).child("Performance"))
                .child(perf_metrics(perf, t))
                .child(div().mt_2().flex().justify_between().child("Component").child("last 1s · renders"))
                .when(perf.components.is_empty(), |d| d.child("No component renders yet."))
                .child(perf_component_rows(perf, t, 14)),
        )
}

fn hud(perf: &PerfSnapshot, t: Theme) -> Div {
    div()
        .debug_selector(|| "ripplet-perf-hud".into())
        .absolute()
        .top_3()
        .right_3()
        .w(px(300.))
        .p_3()
        .flex()
        .flex_col()
        .gap_1()
        .rounded(px(8.))
        .border_1()
        .border_color(t.border)
        .bg(t.surface)
        .text_xs()
        .text_color(t.muted)
        .shadow_lg()
        .child(
            div()
                .flex()
                .justify_between()
                .child(div().text_sm().text_color(t.text).child("Performance"))
                .child(format!("{} frames", perf.frames)),
        )
        .child(perf_metrics(perf, t))
        .child(div().mt_1().text_color(t.text).child("Top this second"))
        .when(perf.components.is_empty(), |d| d.child("No component renders yet."))
        .child(perf_component_rows(perf, t, 3))
}

fn short(location: Loc) -> String {
    let file = location.file();
    let file = file.rsplit_once("src/").map(|(_, f)| f).unwrap_or(file);
    format!("{file}:{}", location.line())
}

/// `alloc::vec::Vec<alloc::string::String>` → `Vec<String>`.
pub fn short_type(name: &str) -> String {
    let mut out = String::new();
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        out.push_str(word.rsplit("::").next().unwrap_or(word));
        word.clear();
    };
    for c in name.chars() {
        if c.is_alphanumeric() || c == '_' || c == ':' {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

fn kind_name(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Scope => "Scope",
        NodeKind::Signal => "Signal",
        NodeKind::Memo => "Memo",
        NodeKind::Effect => "Effect",
        NodeKind::Render => "Render",
        _ => "Node",
    }
}

fn kind_icon(kind: NodeKind) -> Icon {
    match kind {
        NodeKind::Scope => Icon::Frame,
        NodeKind::Signal => Icon::Circle,
        NodeKind::Memo => Icon::Spline,
        NodeKind::Effect => Icon::Sparkles,
        NodeKind::Render => Icon::Monitor,
        _ => Icon::Circle,
    }
}

/// A one-line label for a node: kind, type and where it was created.
pub fn node_label(n: &GraphNode) -> String {
    let mut label = kind_name(n.kind).to_string();
    if !n.type_name.is_empty() {
        label.push_str(&format!("<{}>", short_type(n.type_name)));
    }
    // A render's location is Ripplet's own; its scope shows the component's.
    if let Some(l) = n.location.filter(|_| n.kind != NodeKind::Render) {
        label.push_str(&format!("  {}", short(l)));
    }
    label
}

/// The graph's state while the panel is open.
#[derive(Clone, Copy)]
struct GraphView {
    nodes: Signal<Vec<GraphNode>>,
    /// Changes per node since the previous refresh.
    recent: Signal<HashMap<NodeId, u64>>,
    selected: Signal<Option<NodeId>>,
    expanded: Signal<HashSet<NodeId>>,
}

impl GraphView {
    fn new() -> Self {
        GraphView {
            nodes: signal(Vec::new()),
            recent: signal(HashMap::new()),
            selected: signal(None),
            expanded: signal(HashSet::new()),
        }
    }

    /// Re-reads the graph, leaving out `hide` (the panel's own scope) and
    /// everything under it.
    fn refresh(&self, hide: Option<NodeId>, previous: &RefCell<HashMap<NodeId, u64>>) {
        let all = graph();
        let parents: HashMap<NodeId, Option<NodeId>> = all.iter().map(|n| (n.id, n.parent)).collect();
        let hidden = |mut id: NodeId| loop {
            if Some(id) == hide {
                return true;
            }
            match parents.get(&id).copied().flatten() {
                Some(p) => id = p,
                None => return false,
            }
        };
        let nodes: Vec<GraphNode> = all.into_iter().filter(|n| !hidden(n.id)).collect();
        let mut prev = previous.borrow_mut();
        let recent = nodes
            .iter()
            .filter_map(|n| {
                let before = prev.get(&n.id).copied().unwrap_or(n.changes);
                (n.changes > before).then_some((n.id, n.changes - before))
            })
            .collect();
        *prev = nodes.iter().map(|n| (n.id, n.changes)).collect();
        drop(prev);
        let first = self.nodes.with_untracked(Vec::is_empty);
        if first {
            // Start with the top-level scopes open.
            let ids: HashSet<NodeId> = nodes.iter().filter(|n| n.parent.is_none()).map(|n| n.id).collect();
            self.expanded.set(ids);
        }
        self.nodes.set_always(nodes);
        self.recent.set(recent);
    }

    fn items(&self) -> Vec<TreeItem<NodeId>> {
        let recent = self.recent.get();
        self.nodes.with(|nodes| {
            let ids: HashSet<NodeId> = nodes.iter().map(|n| n.id).collect();
            let mut children: HashMap<Option<NodeId>, Vec<&GraphNode>> = HashMap::new();
            for n in nodes {
                // A node whose owner is gone (or hidden) shows at the top.
                let parent = n.parent.filter(|p| ids.contains(p));
                children.entry(parent).or_default().push(n);
            }
            fn build(
                parent: Option<NodeId>,
                children: &HashMap<Option<NodeId>, Vec<&GraphNode>>,
                recent: &HashMap<NodeId, u64>,
            ) -> Vec<TreeItem<NodeId>> {
                children
                    .get(&parent)
                    .map(|list| {
                        list.iter()
                            .map(|n| {
                                let mut label = node_label(n);
                                if recent.contains_key(&n.id) {
                                    label.push_str("  ●");
                                }
                                TreeItem::new(n.id, label).icon(kind_icon(n.kind)).children(build(
                                    Some(n.id),
                                    children,
                                    recent,
                                ))
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            }
            build(None, &children, &recent)
        })
    }
}

fn details(view: GraphView) -> impl IntoElement {
    let t = use_theme();
    let selected = view.selected.get();
    let found = selected.and_then(|id| view.nodes.with(|ns| ns.iter().find(|n| n.id == id).cloned()));
    let Some(node) = found else {
        return div().text_color(t.muted).child("Select a node to see its edges.");
    };
    let recent = view.recent.with(|r| r.get(&node.id).copied().unwrap_or(0));
    let link = move |id: NodeId, i: usize, group: &'static str| {
        let label = view
            .nodes
            .with(|ns| ns.iter().find(|n| n.id == id).map(node_label))
            .unwrap_or_else(|| "(hidden or devtools)".into());
        div()
            .id(SharedString::from(format!("devtools-{group}-{i}")))
            .debug_selector(move || format!("devtools-{group}-{i}"))
            .px_1()
            .rounded(px(3.))
            .cursor_pointer()
            .text_color(t.accent)
            .hover(move |s| s.bg(t.border))
            .truncate()
            .child(label)
            .on_click(move |_, _, _| {
                // Open the path to it so the tree shows it.
                let parents: HashMap<NodeId, Option<NodeId>> =
                    view.nodes.with_untracked(|ns| ns.iter().map(|n| (n.id, n.parent)).collect());
                let mut at = parents.get(&id).copied().flatten();
                let mut opens = Vec::new();
                while let Some(p) = at {
                    opens.push(p);
                    at = parents.get(&p).copied().flatten();
                }
                view.expanded.update(|e| e.extend(opens));
                view.selected.set(Some(id));
            })
    };
    let changes_label = match node.kind {
        NodeKind::Signal => "Writes",
        NodeKind::Scope => "Changes",
        _ => "Runs",
    };
    let fact = |k: &str, v: String| {
        div()
            .flex()
            .gap_2()
            .child(div().w(px(70.)).flex_none().child(k.to_string()))
            .child(div().text_color(t.text).min_w_0().truncate().child(v))
    };
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(div().text_sm().text_color(t.text).child(kind_name(node.kind)))
        .when(!node.type_name.is_empty(), |d| d.child(fact("Type", short_type(node.type_name))))
        .child(fact("Created", node.location.map(short).unwrap_or_else(|| "unknown".into())))
        .child(fact(changes_label, format!("{} ({} in last 0.5s)", node.changes, recent)))
        .when(
            !node.sources.is_empty()
                || matches!(node.kind, NodeKind::Memo | NodeKind::Effect | NodeKind::Render),
            |d| {
                d.child(div().mt_2().child(format!("Reads ({})", node.sources.len())))
                    .children(node.sources.iter().enumerate().map(|(i, id)| link(*id, i, "reads")))
            },
        )
        .when(!matches!(node.kind, NodeKind::Effect | NodeKind::Render | NodeKind::Scope), |d| {
            d.child(div().mt_2().child(format!("Read by ({})", node.subscribers.len())))
                .children(node.subscribers.iter().enumerate().map(|(i, id)| link(*id, i, "read-by")))
        })
}

/// Why the chosen component last redrew.
fn why(chosen: Option<Loc>, t: Theme) -> Div {
    let Some(location) = chosen else {
        return div().mt_2().child("Click a component to see why it redrew.");
    };
    let reason = redraw_reason(location)
        .unwrap_or_else(|| "Nothing it reads has changed since this panel opened.".to_string());
    div()
        .debug_selector(|| "devtools-why".into())
        .mt_2()
        .flex()
        .flex_col()
        .child(div().text_color(t.text).child(format!("Why {} last redrew", short(location))))
        .children(reason.lines().map(|line| div().child(line.trim().to_string())))
}

/// Why the component created at `location` last redrew: what it reads that
/// changed, back to the line that set the signal, a line per cause. `None` if
/// nothing it reads has changed. Only known while the panel's Overview tab is
/// showing.
pub fn redraw_reason(location: Loc) -> Option<String> {
    crate::trace::reason(location)
}

/// The panel, mounted by every window's shell while devtools are enabled.
pub(crate) fn panel() -> Component {
    component(|| {
        let env = std::env::var("RIPPLET_DEVTOOLS").unwrap_or_default();
        if env == "perf" && !PERF_HUD_CONFIGURED.with(|configured| configured.get()) {
            set_perf_hud_from_env(true);
        }
        let open = signal(env == "open" || env == "graph");
        let tick = signal(0u64);
        let tab = signal(if env == "graph" {
            "graph"
        } else if env == "perf" {
            "perf"
        } else {
            "overview"
        });
        let view = GraphView::new();
        let me = current_owner();
        let previous = std::rc::Rc::new(RefCell::new(HashMap::new()));
        // The graph is re-read on each refresh while its tab is showing.
        {
            let previous = previous.clone();
            ripplet_reactive::effect(move || {
                tick.track();
                if open.get() && tab.get() == "graph" {
                    untrack(|| view.refresh(me, &previous));
                }
            });
        }
        // While the overview shows, note why components redraw.
        // Every window has a panel, and one that doesn't show it, or closes,
        // must not stop it for the others.
        thread_local!(static WANTED: Cell<usize> = const { Cell::new(0) });
        let wants = std::rc::Rc::new(Cell::new(false));
        let want = move |on: bool| {
            if wants.replace(on) != on {
                let count = WANTED.get() + usize::from(on) - usize::from(!on);
                WANTED.set(count);
                crate::trace::explain_redraws(count > 0);
            }
        };
        let stop = want.clone();
        ripplet_reactive::effect(move || want(open.get() && tab.get() == "overview"));
        on_cleanup(move || stop(false));
        let explained = signal(None::<Loc>);
        crate::shortcut::shortcut("mod-shift-d", move |_, _| open.update(|o| *o = !*o));
        command::register(
            Command::new("devtools.perf_hud", "Toggle performance HUD")
                .category("Devtools")
                .description("Show or hide the frame-time overlay.")
                .keys("mod-shift-h")
                .run(|| perf_hud(!is_perf_hud())),
        );
        // Refresh twice a second while the panel or HUD is showing. Dropping
        // the task stops it.
        let task = spawn_local(async move {
            loop {
                sleep(Duration::from_millis(500)).await;
                if open.get_untracked() || hud_signal().get_untracked() {
                    tick.update(|t| *t += 1);
                }
            }
        });
        on_cleanup(move || drop(task));
        move |_, _| {
            let hud_on = hud_signal().get();
            let panel_open = open.get();
            if !panel_open && !hud_on {
                return div().into_any_element();
            }
            tick.track();
            let t = use_theme();
            let perf = (hud_on || (panel_open && tab.get() == "perf")).then(perf_snapshot);
            let panel = panel_open.then(|| {
                let tabs = crate::tabs::tab_bar(
                    "devtools-tabs",
                    tab,
                    [("overview", "Overview"), ("graph", "Graph"), ("perf", "Performance")],
                );
                if tab.get() == "graph" {
                    let n = view.nodes.with(Vec::len);
                    let hot = view.recent.with(HashMap::len);
                    return div()
                        .debug_selector(|| "ripplet-devtools".into())
                        .absolute()
                        .bottom_3()
                        .right_3()
                        .w(px(780.))
                        .h(px(480.))
                        .flex()
                        .flex_col()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(t.border)
                        .bg(t.surface)
                        .text_xs()
                        .text_color(t.muted)
                        .shadow_lg()
                        .overflow_hidden()
                        .child(tabs)
                        .child(
                            div().px_3().py_1().child(format!("{n} nodes · {hot} changed in the last 0.5s")),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .flex()
                                .child(
                                    div()
                                        .w(px(440.))
                                        .h_full()
                                        .p_1()
                                        .border_r_1()
                                        .border_color(t.border)
                                        .child(tree_view(
                                            "devtools-graph",
                                            move || view.items(),
                                            view.selected,
                                            view.expanded,
                                        )),
                                )
                                .child(
                                    div()
                                        .id("devtools-details")
                                        .debug_selector(|| "devtools-details".into())
                                        .flex_1()
                                        .min_w_0()
                                        .h_full()
                                        .overflow_y_scroll()
                                        .p_3()
                                        .child(details(view)),
                                ),
                        )
                        .into_any_element();
                }
                if tab.get() == "perf" {
                    let perf = perf.as_ref().expect("perf snapshot computed for the Performance tab");
                    return performance_panel(perf, tabs, t).into_any_element();
                }
                let snap = snapshot();
                let n = snap.nodes;
                let row = |label: String, value: String| {
                    div()
                        .flex()
                        .justify_between()
                        .gap_4()
                        .child(label)
                        .child(div().text_color(t.text).child(value))
                };
                div()
                    .debug_selector(|| "ripplet-devtools".into())
                    .absolute()
                    .bottom_3()
                    .right_3()
                    .w(px(360.))
                    .max_h(px(420.))
                    .overflow_hidden()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.surface)
                    .text_xs()
                    .text_color(t.muted)
                    .shadow_lg()
                    .child(tabs)
                    .child(div().text_sm().text_color(t.text).child("Ripplet devtools"))
                    .child(row(
                        "Signals / memos / effects".into(),
                        format!("{} / {} / {}", n.signals, n.memos, n.effects),
                    ))
                    .child(row("Scopes / mounted components".into(), format!("{} / {}", n.scopes, n.renders)))
                    .child(
                        div()
                            .mt_2()
                            .flex()
                            .justify_between()
                            .child("Component")
                            .child("live · renders · last 1s"),
                    )
                    .children(
                        snap.components
                            .into_iter()
                            .filter(|c| c.live > 0 || c.recent_renders > 0)
                            .take(14)
                            .enumerate()
                            .map(|(i, c)| {
                                let hot = c.recent_renders > 30;
                                let location = c.location;
                                let chosen = explained.get() == Some(location);
                                div()
                                    .id(("devtools-component", i))
                                    .debug_selector(move || format!("devtools-component-{i}"))
                                    .px_1()
                                    .rounded(px(3.))
                                    .cursor_pointer()
                                    .when(chosen, |d| d.bg(t.border))
                                    .hover(move |s| s.bg(t.border))
                                    .on_click(move |_, _, _| {
                                        explained.set((!chosen).then_some(location));
                                    })
                                    .flex()
                                    .justify_between()
                                    .gap_2()
                                    .text_color(if hot {
                                        t.danger
                                    } else if c.recent_renders > 0 {
                                        t.text
                                    } else {
                                        t.muted
                                    })
                                    .child(short(c.location))
                                    .child(format!("{} · {} · {}", c.live, c.renders, c.recent_renders))
                            }),
                    )
                    .child(why(explained.get(), t))
                    .into_any_element()
            });
            let hud_el = hud_on.then(|| {
                let perf = perf.as_ref().expect("perf snapshot computed for the HUD");
                hud(perf, t).into_any_element()
            });
            match (panel, hud_el) {
                (Some(panel), Some(hud)) => {
                    div().absolute().inset_0().child(hud).child(panel).into_any_element()
                }
                (Some(panel), None) => panel,
                (None, Some(hud)) => hud,
                (None, None) => div().into_any_element(),
            }
        }
    })
}
