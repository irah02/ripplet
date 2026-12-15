//! Devtools: live reactive-node counts and per-component render stats.
//!
//! Turn it on with [`App::devtools`](crate::App::devtools) or by running
//! the app with `RIPPLET_DEVTOOLS=1`, then press Ctrl+Shift+D (Cmd+Shift+D
//! on macOS) to show the panel. `RIPPLET_DEVTOOLS=open` starts with it shown. While off, the hooks cost one flag check.
//!
//! [`snapshot`] gives the same numbers to code, e.g. in a leak test.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::panic::Location;
use std::time::{Duration, Instant};

use gpui::{InteractiveElement, IntoElement, ParentElement, Styled, div, px};
use ripplet_reactive::{NodeStats, node_stats, on_cleanup, signal};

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
    pub nodes: NodeStats,
    /// Most rendered in the last second first, then most rendered overall.
    pub components: Vec<ComponentStats>,
}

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

/// The panel, mounted by every window's shell while devtools are enabled.
pub(crate) fn panel() -> Component {
    component(|| {
        let open = signal(std::env::var_os("RIPPLET_DEVTOOLS").is_some_and(|v| v == "open"));
        let tick = signal(0u64);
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
