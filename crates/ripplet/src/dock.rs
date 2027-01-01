//! Panels that people arrange themselves: drag a tab onto another group to
//! join it, or onto a group's edge to split it.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # fn files() -> Div { div() }
//! # fn editor() -> Div { div() }
//! # fn terminal() -> Div { div() }
//! # fn main() {
//! component(|| {
//!     let layout = persisted("panels", DockLayout::columns(
//!         0.2,
//!         DockLayout::tabs(["files"]),
//!         DockLayout::rows(0.7, DockLayout::tabs(["editor"]), DockLayout::tabs(["terminal"])),
//!     ));
//!     let panels = Dock::new(layout);
//!     move |_, _| {
//!         dock("panels", panels, |panel| match panel {
//!             "files" => files(),
//!             "editor" => editor(),
//!             _ => terminal(),
//!         })
//!     }
//! })
//! # ;
//! # }
//! ```
//!
//! The layout is a plain value in a signal, so it can be saved, reset and
//! undone like any other state. A panel keeps the state of its components
//! when it is moved or resized. Only the front tab of a group is drawn: what
//! a panel should remember while it is behind another belongs in signals
//! outside it.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Bounds, CursorStyle, DragMoveEvent, ElementId, FocusHandle, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Pixels, Point, RenderOnce,
    Role, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, px,
};
use ripplet_reactive::{Signal, signal};
use serde::{Deserialize, Serialize};

use crate::dnd::DragDrop;
use crate::focus::focus_ring;
use crate::icons::{Icon, icon};
use crate::pointer::{DragPhase, drag_area};
use crate::ui::{Theme, use_theme};

/// How a [`dock`]'s panels are arranged. Panels are named by strings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DockLayout {
    /// Panels on top of each other, with a tab each.
    Tabs {
        /// The panels' names, in tab order.
        panels: Vec<String>,
        /// Which one is in front.
        active: usize,
    },
    /// Two areas next to each other.
    Split {
        /// One above the other, instead of side by side.
        vertical: bool,
        /// The first area's share of the space, 0 to 1.
        at: f32,
        /// The left or upper area.
        first: Box<DockLayout>,
        /// The right or lower area.
        second: Box<DockLayout>,
    },
}

/// Where in a group a panel goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockZone {
    /// Among its tabs.
    Center,
    /// In a new group left of it.
    Left,
    /// In a new group right of it.
    Right,
    /// In a new group above it.
    Top,
    /// In a new group below it.
    Bottom,
}

/// A rectangle in pixels, relative to the dock.
#[derive(Clone, Copy)]
struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

struct Divider {
    path: Vec<bool>,
    area: Area,
    vertical: bool,
    /// The length `at` is a share of.
    length: f32,
}

const DIVIDER: f32 = 4.;

impl DockLayout {
    /// One group of tabs, the first in front.
    pub fn tabs<S: Into<String>>(panels: impl IntoIterator<Item = S>) -> DockLayout {
        DockLayout::Tabs { panels: panels.into_iter().map(Into::into).collect(), active: 0 }
    }

    /// Two areas side by side, the left one taking the share `at` (0 to 1).
    pub fn columns(at: f32, left: DockLayout, right: DockLayout) -> DockLayout {
        DockLayout::Split { vertical: false, at, first: Box::new(left), second: Box::new(right) }
    }

    /// Two areas on top of each other, the upper one taking the share `at`.
    pub fn rows(at: f32, upper: DockLayout, lower: DockLayout) -> DockLayout {
        DockLayout::Split { vertical: true, at, first: Box::new(upper), second: Box::new(lower) }
    }

    /// Every panel in the layout.
    pub fn panels(&self) -> Vec<&str> {
        match self {
            DockLayout::Tabs { panels, .. } => panels.iter().map(String::as_str).collect(),
            DockLayout::Split { first, second, .. } => {
                let mut all = first.panels();
                all.extend(second.panels());
                all
            }
        }
    }

    /// Whether a panel is in front in its group: what people see.
    pub fn is_front(&self, panel: &str) -> bool {
        match self {
            DockLayout::Tabs { panels, active } => {
                panels.get(*active).or(panels.last()).is_some_and(|p| p == panel)
            }
            DockLayout::Split { first, second, .. } => first.is_front(panel) || second.is_front(panel),
        }
    }

    /// Whether the layout has this panel, in front or not.
    pub fn contains(&self, panel: &str) -> bool {
        self.panels().contains(&panel)
    }

    /// A saved layout may hold anything: a panel twice, groups with none, or a
    /// front tab there isn't. Afterwards it holds what is shown.
    fn tidy(&mut self) {
        fn groups(layout: &mut DockLayout, seen: &mut HashSet<String>) {
            match layout {
                DockLayout::Tabs { panels, active } => {
                    *active = (*active).min(panels.len().saturating_sub(1));
                    let (mut at, mut before) = (0, 0);
                    panels.retain(|p| {
                        let keep = seen.insert(p.clone());
                        before += usize::from(keep && at < *active);
                        at += 1;
                        keep
                    });
                    *active = before.min(panels.len().saturating_sub(1));
                }
                DockLayout::Split { first, second, .. } => {
                    groups(first, seen);
                    groups(second, seen);
                }
            }
        }
        groups(self, &mut HashSet::new());
        self.prune(&|_| true);
    }

    /// The group that has `panel`.
    fn group_mut(&mut self, panel: &str) -> Option<&mut DockLayout> {
        match self {
            DockLayout::Tabs { panels, .. } => panels.iter().any(|p| p == panel).then_some(self),
            DockLayout::Split { first, second, .. } => {
                first.group_mut(panel).or_else(|| second.group_mut(panel))
            }
        }
    }

    /// Brings a panel to the front of its group. A panel that isn't in the
    /// layout is added to the last group.
    pub fn show(&mut self, panel: &str) {
        self.tidy();
        if let Some(DockLayout::Tabs { panels, active }) = self.group_mut(panel) {
            *active = panels.iter().position(|p| p == panel).unwrap_or(0);
            return;
        }
        let mut last = self;
        while let DockLayout::Split { second, .. } = last {
            last = second;
        }
        if let DockLayout::Tabs { panels, active } = last {
            *active = panels.len();
            panels.push(panel.to_owned());
        }
    }

    /// Keeps only the panels `keep` accepts; the others' space goes to their
    /// neighbours. Use it on a saved layout when the app no longer has a
    /// panel.
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.prune(&keep);
    }

    /// Whether anything is left.
    fn prune(&mut self, keep: &dyn Fn(&str) -> bool) -> bool {
        match self {
            DockLayout::Tabs { panels, active } => {
                let before = panels.iter().take(*active).filter(|p| keep(p)).count();
                panels.retain(|p| keep(p));
                *active = before.min(panels.len().saturating_sub(1));
                !panels.is_empty()
            }
            DockLayout::Split { first, second, .. } => {
                let left = match (first.prune(keep), second.prune(keep)) {
                    (true, true) => return true,
                    (true, false) => first,
                    (false, _) => second,
                };
                let left = std::mem::replace(&mut **left, DockLayout::tabs([""; 0]));
                *self = left;
                !self.panels().is_empty()
            }
        }
    }

    /// Takes a panel out of the layout. Returns whether it was there.
    pub fn close(&mut self, panel: &str) -> bool {
        let had = self.contains(panel);
        if had {
            self.retain(|p| p != panel);
        }
        had
    }

    /// Moves (or adds) `panel` to the group that has the panel `target`.
    /// Returns whether anything changed.
    pub fn place(&mut self, panel: &str, target: &str, zone: DockZone) -> bool {
        self.tidy();
        let Some(DockLayout::Tabs { panels, .. }) = self.group_mut(target) else { return false };
        // The group is found by another of its panels, as `panel` may leave it.
        let Some(anchor) = panels.iter().find(|p| *p != panel).cloned() else { return false };
        if zone == DockZone::Center && panels.iter().any(|p| p == panel) {
            self.show(panel);
            return true;
        }
        self.close(panel);
        let Some(group) = self.group_mut(&anchor) else { return false };
        if zone == DockZone::Center {
            if let DockLayout::Tabs { panels, active } = group {
                *active = panels.len();
                panels.push(panel.to_owned());
            }
            return true;
        }
        let old = std::mem::replace(group, DockLayout::tabs([""; 0]));
        let new = DockLayout::tabs([panel]);
        *group = match zone {
            DockZone::Left => DockLayout::columns(0.5, new, old),
            DockZone::Right => DockLayout::columns(0.5, old, new),
            DockZone::Top => DockLayout::rows(0.5, new, old),
            _ => DockLayout::rows(0.5, old, new),
        };
        true
    }

    fn at_path(&mut self, path: &[bool]) -> Option<&mut f32> {
        let DockLayout::Split { at, first, second, .. } = self else { return None };
        match path {
            [] => Some(at),
            [second_half, rest @ ..] => (if *second_half { second } else { first }).at_path(rest),
        }
    }

    /// Places groups and dividers in `area`.
    fn measure<'a>(
        &'a self,
        area: Area,
        path: &mut Vec<bool>,
        groups: &mut Vec<(Area, &'a [String], usize)>,
        dividers: &mut Vec<Divider>,
    ) {
        match self {
            DockLayout::Tabs { panels, active } => {
                groups.push((area, panels, (*active).min(panels.len().saturating_sub(1))))
            }
            DockLayout::Split { vertical, at, first, second } => {
                let length = ((if *vertical { area.h } else { area.w }) - DIVIDER).max(0.);
                // A saved layout may hold anything.
                let at = if at.is_finite() { at.clamp(0., 1.) } else { 0.5 };
                let a = (length * at).round();
                let part = |from: f32, size: f32| {
                    if *vertical {
                        Area { y: area.y + from, h: size, ..area }
                    } else {
                        Area { x: area.x + from, w: size, ..area }
                    }
                };
                dividers.push(Divider {
                    path: path.clone(),
                    area: part(a, DIVIDER),
                    vertical: *vertical,
                    length,
                });
                path.push(false);
                first.measure(part(0., a), path, groups, dividers);
                path.pop();
                path.push(true);
                second.measure(part(a + DIVIDER, length - a), path, groups, dividers);
                path.pop();
            }
        }
    }
}

/// The state of a [`dock`]. Create it in setup. A cheap handle: copies share
/// the same state.
#[derive(Clone, Copy)]
pub struct Dock {
    layout: Signal<DockLayout>,
    size: Signal<(f32, f32)>,
    /// While a tab is dragged: the front panel of the group under it, and
    /// where in that group it would go.
    over: Signal<Option<(SharedString, DockZone)>>,
    /// The focus of each group's tab bar, by the panel in front.
    bars: Signal<Bars>,
}

type Bars = Rc<RefCell<HashMap<SharedString, FocusHandle>>>;

impl Dock {
    /// A dock arranged by `layout`. Changing the signal rearranges it.
    pub fn new(layout: Signal<DockLayout>) -> Dock {
        Dock { layout, size: signal((0., 0.)), over: signal(None), bars: signal(Bars::default()) }
    }

    /// The arrangement, to read or change.
    pub fn layout(&self) -> Signal<DockLayout> {
        self.layout
    }

    fn bar(&self, front: &SharedString, cx: &App) -> FocusHandle {
        let bars = self.bars.get_untracked();
        let mut bars = bars.borrow_mut();
        bars.entry(front.clone()).or_insert_with(|| cx.focus_handle().tab_stop(true)).clone()
    }

    /// Brings a panel to the front, adding it if it was closed.
    pub fn show(&self, panel: &str) {
        self.layout.update(|l| l.show(panel));
    }

    /// Takes a panel out. [`show`](Self::show) brings it back.
    pub fn close(&self, panel: &str) {
        self.layout.update_if(|l| l.close(panel));
    }
}

/// What is dragged when a tab is.
#[derive(Clone)]
struct DockTab {
    dock: SharedString,
    panel: SharedString,
}

/// The panels of `state`, each drawn by `panel` from its name. Call in
/// render; give it a size.
pub fn dock<E: IntoElement>(id: impl Into<SharedString>, state: Dock, panel: impl Fn(&str) -> E) -> DockView {
    let mut layout = state.layout.get();
    layout.tidy();
    let size = state.size.get();
    let mut panels = Vec::new();
    // The first frame only measures the dock.
    if size.0 > 0. && size.1 > 0. {
        let whole = Area { x: 0., y: 0., w: size.0, h: size.1 };
        let mut groups = Vec::new();
        layout.measure(whole, &mut Vec::new(), &mut groups, &mut Vec::new());
        for (_, names, active) in groups {
            if let Some(name) = names.get(active) {
                // A component's identity must not depend on how many panels
                // came before it.
                let content = crate::component::key_scope(|| panel(name).into_any_element());
                panels.push(content);
            }
        }
    }
    DockView {
        id: id.into(),
        state,
        layout,
        size,
        over: state.over.get(),
        panels,
        title: Rc::new(|panel| {
            let mut letters = panel.chars();
            let first = letters.next().into_iter().flat_map(char::to_uppercase);
            first.chain(letters).collect::<String>().into()
        }),
        closable: false,
        theme: use_theme(),
    }
}

/// Builder returned by [`dock`].
#[derive(IntoElement)]
pub struct DockView {
    id: SharedString,
    state: Dock,
    layout: DockLayout,
    size: (f32, f32),
    over: Option<(SharedString, DockZone)>,
    /// The front panel of each group.
    panels: Vec<AnyElement>,
    title: Rc<dyn Fn(&str) -> SharedString>,
    closable: bool,
    /// Read when built: `render` runs later, outside the component.
    theme: Theme,
}

impl DockView {
    /// The tabs' labels. By default a panel's name, starting with a capital.
    pub fn titles<S: Into<SharedString>>(mut self, title: impl Fn(&str) -> S + 'static) -> Self {
        self.title = Rc::new(move |panel| title(panel).into());
        self
    }

    /// Lets people close panels. Offer a way to [`Dock::show`] them again.
    pub fn closable(mut self) -> Self {
        self.closable = true;
        self
    }
}

fn zone_at(bounds: Bounds<Pixels>, p: Point<Pixels>, tabs: Pixels) -> DockZone {
    if p.y < bounds.top() + tabs {
        return DockZone::Center;
    }
    let x = (p.x - bounds.left()) / bounds.size.width.max(px(1.));
    let y = (p.y - bounds.top()) / bounds.size.height.max(px(1.));
    let edges =
        [(x, DockZone::Left), (1. - x, DockZone::Right), (y, DockZone::Top), (1. - y, DockZone::Bottom)];
    let nearest = edges.into_iter().min_by(|a, b| a.0.total_cmp(&b.0));
    nearest.filter(|(distance, _)| *distance < 0.25).map_or(DockZone::Center, |(_, zone)| zone)
}

fn place(d: gpui::Div, a: Area) -> gpui::Div {
    d.absolute().left(px(a.x)).top(px(a.y)).w(px(a.w)).h(px(a.h))
}

impl RenderOnce for DockView {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let DockView { id, state, layout, size, over, panels, title, closable, theme: t } = self;
        let selector = id.to_string();
        let whole = Area { x: 0., y: 0., w: size.0, h: size.1 };
        let (mut groups, mut dividers) = (Vec::new(), Vec::new());
        layout.measure(whole, &mut Vec::new(), &mut groups, &mut dividers);
        let tabs_height = t.scaled(32.);
        let mut panels = panels.into_iter();

        // Groups are siblings, named after the panel in front, wherever they
        // are: that is how a panel keeps its state when it moves.
        let groups = groups.into_iter().map(|(area, names, active)| {
            let front: SharedString = names.get(active).cloned().unwrap_or_default().into();
            let content = if front.is_empty() { None } else { panels.next() };
            let hint = over.as_ref().filter(|(panel, _)| *panel == front).map(|(_, zone)| {
                let (top, w, h) = (tabs_height, gpui::relative(0.5), gpui::relative(0.5));
                let hint = div().absolute().bg(t.accent.opacity(0.18)).border_2().border_color(t.accent);
                match zone {
                    DockZone::Center => hint.top(top).left_0().right_0().bottom_0(),
                    DockZone::Left => hint.top(top).left_0().bottom_0().w(w),
                    DockZone::Right => hint.top(top).right_0().bottom_0().w(w),
                    DockZone::Top => hint.top(top).left_0().right_0().h(h),
                    DockZone::Bottom => hint.bottom_0().left_0().right_0().h(h),
                }
            });
            let names: Vec<SharedString> = names.iter().map(|n| n.clone().into()).collect();
            let tabs = names.iter().map(|name| {
                let on = *name == front;
                let label = title(name);
                let (pick, close, middle) = (name.clone(), name.clone(), name.clone());
                let (selector, close_selector) = (format!("{id}-tab-{name}"), format!("{id}-close-{name}"));
                div()
                    .id(ElementId::Name(selector.clone().into()))
                    .debug_selector(move || selector.clone())
                    .role(Role::Tab)
                    .aria_selected(on)
                    .aria_label(label.clone())
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .h_full()
                    .px_3()
                    .text_sm()
                    .cursor_pointer()
                    .border_b_2()
                    .border_color(if on { t.accent } else { t.accent.opacity(0.) })
                    .text_color(if on { t.text } else { t.muted })
                    .when(on, |d| d.font_weight(FontWeight::MEDIUM))
                    .hover(move |s| s.text_color(t.text))
                    .on_click(move |_, _, _| state.show(&pick))
                    .draggable(DockTab { dock: id.clone(), panel: name.clone() }, {
                        let label = label.clone();
                        move |_| {
                            div()
                                .px_3()
                                .py_1()
                                .rounded(t.corner(6.))
                                .bg(t.surface)
                                .border_1()
                                .border_color(t.accent)
                                .text_sm()
                                .text_color(t.text)
                                .child(label.clone())
                        }
                    })
                    .child(div().truncate().max_w(px(180.)).child(label.clone()))
                    .when(closable, |d| {
                        d.on_mouse_down(MouseButton::Middle, move |_, _, cx| {
                            cx.stop_propagation();
                            state.close(&middle);
                        })
                        .child(
                            div()
                                .id(ElementId::Name(close_selector.clone().into()))
                                .debug_selector(move || close_selector.clone())
                                .role(Role::Button)
                                .aria_label(crate::i18n::tr_with("Close {name}", &[("name", &label)]))
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(18.))
                                .rounded(t.corner(4.))
                                .hover(move |s| s.bg(t.border))
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    state.close(&close);
                                })
                                .child(icon(Icon::X).size(px(12.))),
                        )
                    })
            });
            let bar = format!("{id}-tabs-{front}");
            let keys = names.clone();
            let bar = div()
                .id(ElementId::Name(bar.into()))
                .role(Role::TabList)
                .track_focus(&state.bar(&front, cx))
                .focus_visible(move |s| focus_ring(s, &t))
                .on_key_down(move |e: &KeyDownEvent, window, cx| {
                    let step = match e.keystroke.key.as_str() {
                        _ if keys.is_empty() => return,
                        "delete" | "backspace" if closable => {
                            let beside = keys.get(active + 1).or_else(|| keys.get(active.wrapping_sub(1)));
                            if let Some(beside) = beside {
                                window.focus(&state.bar(beside, cx), cx);
                            }
                            state.close(&keys[active]);
                            window.prevent_default();
                            cx.stop_propagation();
                            return;
                        }
                        "right" => 1,
                        "left" => keys.len() - 1,
                        _ => return,
                    };
                    if let Some(next) = keys.get((active + step) % keys.len().max(1)) {
                        state.show(next);
                        // The bar is another one with another panel in front.
                        window.focus(&state.bar(next, cx), cx);
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .flex()
                .flex_none()
                .h(tabs_height)
                // More tabs than fit are reached with the wheel.
                .overflow_x_scroll()
                .border_b_1()
                .border_color(t.border)
                .children(tabs);
            let selector = format!("{id}-group-{front}");
            let (dock_id, dock_id2) = (id.clone(), id.clone());
            let (here, there) = (front.clone(), front.clone());
            place(div(), area)
                .id(ElementId::Name(selector.clone().into()))
                .debug_selector(move || selector.clone())
                .flex()
                .flex_col()
                .overflow_hidden()
                .bg(t.surface)
                .on_drag_move(move |e: &DragMoveEvent<DockTab>, _, cx| {
                    if e.drag(cx).dock != dock_id {
                        return;
                    }
                    let inside = e.bounds.contains(&e.event.position);
                    if inside {
                        let zone = zone_at(e.bounds, e.event.position, tabs_height);
                        state.over.set(Some((here.clone(), zone)));
                    } else if state.over.with_untracked(|o| o.as_ref().is_some_and(|o| o.0 == here)) {
                        state.over.set(None);
                    }
                })
                .on_drop(move |tab: &DockTab, _, _| {
                    let over = state.over.get_untracked();
                    state.over.set(None);
                    if tab.dock != dock_id2 {
                        return;
                    }
                    if let Some((_, zone)) = over.filter(|(panel, _)| *panel == there) {
                        state.layout.update_if(|l| l.place(&tab.panel, &there, zone));
                    }
                })
                .child(bar)
                .child(div().flex_1().min_h_0().w_full().overflow_hidden().children(content))
                .children(hint)
        });
        let groups = groups.collect::<Vec<_>>();

        let dividers = dividers.into_iter().enumerate().map(|(i, d)| {
            let Divider { path, area, vertical, length } = d;
            drag_area(ElementId::Name(format!("{id}-divider-{i}").into()), move |e, _, _| {
                let along = if vertical { e.delta.y } else { e.delta.x };
                match e.phase {
                    DragPhase::Start if e.click_count == 2 => state.resize(&path, |_| 0.5, length),
                    DragPhase::Move => {
                        state.resize(&path, |at| at + f32::from(along) / length.max(1.), length)
                    }
                    _ => {}
                }
            })
            .absolute()
            .left(px(area.x))
            .top(px(area.y))
            .w(px(area.w))
            .h(px(area.h))
            .bg(t.border)
            .hover(move |s| s.bg(t.accent))
            .cursor(if vertical {
                CursorStyle::ResizeUpDown
            } else {
                CursorStyle::ResizeLeftRight
            })
        });

        div()
            .id(ElementId::Name(id.clone()))
            .debug_selector(move || selector.clone())
            .relative()
            .size_full()
            .overflow_hidden()
            .child(
                canvas(
                    move |b, _, _| {
                        if state.size.is_alive() {
                            state.size.set((b.size.width.into(), b.size.height.into()));
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .when(size.0 > 0., |d| d.children(groups).children(dividers))
    }
}

impl Dock {
    /// Sets the share at `path`, leaving both sides room for a tab.
    fn resize(&self, path: &[bool], change: impl FnOnce(f32) -> f32, length: f32) {
        let least = (60. / length.max(1.)).min(0.5);
        self.layout.update(|l| {
            l.tidy(); // the path is one of what is shown
            if let Some(at) = l.at_path(path) {
                *at = change(*at).clamp(least, 1. - least);
            }
        });
    }
}
