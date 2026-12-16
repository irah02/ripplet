//! Devtools: live reactive-node counts and per-component render stats.
//!
//! Turn it on with [`App::devtools`](crate::App::devtools) or by running
//! the app with `RIPPLET_DEVTOOLS=1`, then press Ctrl+Shift+D (Cmd+Shift+D
//! on macOS) to show the panel. `RIPPLET_DEVTOOLS=open` starts with it shown, `RIPPLET_DEVTOOLS=graph` on its Graph tab. While off, the hooks cost one flag check.
//!
//! [`snapshot`] gives the same numbers to code, e.g. in a leak test.
//!
//! The Graph tab shows the live reactive graph: every scope, signal, memo,
//! effect and render as a tree by owner, labelled with its type and where
//! it was created. Nodes that changed in the last half second are marked
//! `●`. Select one to see how often it changed, what it reads and what
//! reads it; click those to follow the edges. The data comes from
//! [`ripplet_reactive::graph`].

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::panic::Location;
use std::time::{Duration, Instant};

use std::collections::HashSet;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, div, px,
};
use ripplet_reactive::{
    GraphNode, NodeId, NodeKind, NodeStats, Signal, current_owner, graph, node_stats, on_cleanup, signal,
    untrack,
};

use crate::icons::Icon;
use crate::tree::{TreeItem, tree_view};

use crate::component::{Component, component};
use crate::scheduler::{sleep, spawn_local};
use crate::ui::use_theme;

type Loc = &'static Location<'static>;

#[derive(Default)]
struct Entry {
    live: usize,
    renders: u64,
}

#[derive(Default)]
struct Stats {
    components: HashMap<Loc, Entry>,
    recent: VecDeque<(Instant, Loc)>,
}

const WINDOW: Duration = Duration::from_secs(1);

thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(false) };
    static STATS: RefCell<Stats> = RefCell::new(Stats::default());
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

fn own(location: Loc) -> bool {
    location.file() == file!()
}

fn record(location: Loc, f: impl FnOnce(&mut Stats, Loc)) {
    if is_enabled() && !own(location) {
        STATS.with(|s| f(&mut s.borrow_mut(), location));
    }
}

pub(crate) fn mounted(location: Loc) {
    record(location, |s, l| s.components.entry(l).or_default().live += 1);
}

pub(crate) fn unmounted(location: Loc) {
    record(location, |s, l| {
        if let Some(e) = s.components.get_mut(l) {
            e.live = e.live.saturating_sub(1);
        }
    });
}

pub(crate) fn rendered(location: Loc) {
    record(location, |s, l| {
        s.components.entry(l).or_default().renders += 1;
        let now = Instant::now();
        s.recent.push_back((now, l));
        trim(&mut s.recent, now);
    });
}

fn trim(recent: &mut VecDeque<(Instant, Loc)>, now: Instant) {
    while recent.front().is_some_and(|(t, _)| now.duration_since(*t) > WINDOW) {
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

/// What devtools know right now: node counts and per-component render stats.
pub fn snapshot() -> Snapshot {
    let components = STATS.with(|s| {
        let mut s = s.borrow_mut();
        trim(&mut s.recent, Instant::now());
        let mut recent: HashMap<Loc, usize> = HashMap::new();
        for (_, l) in &s.recent {
            *recent.entry(l).or_default() += 1;
        }
        let mut list: Vec<_> = s
            .components
            .iter()
            .map(|(l, e)| ComponentStats {
                location: l,
                live: e.live,
                renders: e.renders,
                recent_renders: recent.get(l).copied().unwrap_or(0),
            })
            .collect();
        list.sort_by(|a, b| {
            (b.recent_renders, b.renders, b.live).cmp(&(a.recent_renders, a.renders, a.live))
        });
        list
    });
    Snapshot { nodes: node_stats(), components }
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
        self.nodes.set(nodes);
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

/// The panel, mounted by every window's shell while devtools are enabled.
pub(crate) fn panel() -> Component {
    component(|| {
        let env = std::env::var("RIPPLET_DEVTOOLS").unwrap_or_default();
        let open = signal(env == "open" || env == "graph");
        let tick = signal(0u64);
        let tab = signal(if env == "graph" { "graph" } else { "overview" });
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
        crate::shortcut::shortcut("mod-shift-d", move |_, _| open.update(|o| *o = !*o));
        // Refresh twice a second while open. Dropping the task stops it.
        let task = spawn_local(async move {
            loop {
                sleep(Duration::from_millis(500)).await;
                if open.get_untracked() {
                    tick.update(|t| *t += 1);
                }
            }
        });
        on_cleanup(move || drop(task));
        move |_, _| {
            if !open.get() {
                return div().into_any_element();
            }
            tick.track();
            let t = use_theme();
            let tabs =
                crate::tabs::tab_bar("devtools-tabs", tab, [("overview", "Overview"), ("graph", "Graph")]);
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
                    .child(div().px_3().py_1().child(format!("{n} nodes · {hot} changed in the last 0.5s")))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .child(
                                div().w(px(440.)).h_full().p_1().border_r_1().border_color(t.border).child(
                                    tree_view(
                                        "devtools-graph",
                                        move || view.items(),
                                        view.selected,
                                        view.expanded,
                                    ),
                                ),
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
                    snap.components.into_iter().filter(|c| c.live > 0 || c.recent_renders > 0).take(14).map(
                        |c| {
                            let hot = c.recent_renders > 30;
                            div()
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
                        },
                    ),
                )
                .into_any_element()
        }
    })
}
