//! A zoomable, pannable view onto a canvas, map or document, with optional
//! rulers and guides.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # fn main() {
//! component(|| {
//!     let view = Viewport::new(1600., 1000.); // the content's size
//!     move |_, _| {
//!         viewport("canvas", view, |map| {
//!             let page = map.rect(0., 0., 1600., 1000.);
//!             div().absolute().left(page.left()).top(page.top()).w(page.size.width).h(page.size.height)
//!         })
//!         .rulers()
//!     }
//! })
//! # ;
//! # }
//! ```
//!
//! The wheel scrolls (Shift for sideways); Ctrl, ⌘ or Alt with the wheel, or a
//! pinch, zooms around the pointer; dragging with the middle button pans.
//! The view starts with everything in sight. Drag a guide out of a ruler,
//! and back onto it to remove it.

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Bounds, CursorStyle, DispatchPhase, ElementId, HitboxBehavior, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PinchEvent,
    Pixels, Point, RenderOnce, ScrollDelta, ScrollEvent, SharedString, Styled, Window, canvas, div, fill,
    point, px, size,
};
use ripplet_reactive::{Signal, signal, untrack};

use crate::pointer::{DragEvent, DragPhase, drag_area};
use crate::ui::{Theme, use_theme};

/// The rulers' thickness.
const RULER: f32 = 20.;
/// Space around fitted content: clear of the rulers.
const MARGIN: f32 = 28.;

/// Which way a [`Guide`] runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GuideAxis {
    /// A vertical line, at a horizontal position.
    X,
    /// A horizontal line, at a vertical position.
    Y,
}

/// A line to align things with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    /// Which way it runs.
    pub axis: GuideAxis,
    /// Where, in content units.
    pub at: f32,
}

/// How content units map to the view at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ViewportMap {
    /// Pixels per content unit.
    pub zoom: f32,
    /// Where the content's 0, 0 is, relative to the view's top-left corner.
    pub origin: (f32, f32),
    /// The view's size in pixels.
    pub view: (f32, f32),
}

impl ViewportMap {
    /// A content position in the view.
    pub fn point(&self, x: f32, y: f32) -> Point<Pixels> {
        point(px(self.origin.0 + x * self.zoom), px(self.origin.1 + y * self.zoom))
    }

    /// A content rectangle in the view.
    pub fn rect(&self, x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(self.point(x, y), size(px(width * self.zoom), px(height * self.zoom)))
    }

    /// The content position under a point of the view.
    pub fn to_content(&self, p: Point<Pixels>) -> (f32, f32) {
        ((f32::from(p.x) - self.origin.0) / self.zoom, (f32::from(p.y) - self.origin.1) / self.zoom)
    }

    /// The part of the canvas in sight, in content units: x, y, width and
    /// height. It reaches beyond the content where the view does.
    pub fn visible(&self) -> (f32, f32, f32, f32) {
        let (x, y) = self.to_content(Point::default());
        (x, y, self.view.0 / self.zoom, self.view.1 / self.zoom)
    }
}

/// `origin`, so that a bit of the content is in sight: it can't get lost.
fn kept(view: (f32, f32), content: (f32, f32), zoom: f32, origin: (f32, f32)) -> (f32, f32) {
    let keep = |at: f32, length: f32, view: f32| {
        let margin = 40f32.min(length).min(view);
        at.clamp((margin - length).min(view - margin), view - margin)
    };
    (keep(origin.0, content.0 * zoom, view.0), keep(origin.1, content.1 * zoom, view.1))
}

/// The state of a [`viewport`]: zoom, position and guides. Create it in
/// setup. A cheap handle: copies share the same state.
#[derive(Clone, Copy)]
pub struct Viewport {
    content: Signal<(f32, f32)>,
    /// `None` until first moved: fitted to the view, also when that resizes.
    placed: Signal<Option<(f32, (f32, f32))>>,
    view: Signal<(f32, f32)>,
    limits: Signal<(f32, f32)>,
    guides: Signal<Vec<Guide>>,
    /// Where the pointer was last, while panning with the middle button.
    panning: Signal<Option<Point<Pixels>>>,
}

impl Viewport {
    /// A view onto content of this size, showing all of it.
    pub fn new(width: f32, height: f32) -> Viewport {
        Viewport {
            content: signal((width, height)),
            placed: signal(None),
            view: signal((0., 0.)),
            limits: signal((0.02, 64.)),
            guides: signal(Vec::new()),
            panning: signal(None),
        }
    }

    /// The smallest and largest zoom (0.02 and 64 to begin with).
    pub fn zoom_limits(self, min: f32, max: f32) -> Self {
        let min = min.max(1e-6);
        untrack(|| self.limits.set((min, max.max(min))));
        self
    }

    /// Changes the content's size, as after cropping. The view stays put, as
    /// long as some of the content is in it.
    pub fn set_content_size(&self, width: f32, height: f32) {
        self.content.set((width, height));
    }

    /// The view's size, from the frame that is drawn.
    fn measured(&self, view: (f32, f32)) {
        // Moved before it was ever drawn: that was about the middle of the view.
        if self.view.get_untracked() == (0., 0.)
            && let Some((zoom, (x, y))) = self.placed.get_untracked()
        {
            self.view.set(view);
            return self.place(zoom, (x + view.0 / 2., y + view.1 / 2.));
        }
        self.view.set(view);
    }

    /// The current mapping (tracked).
    pub fn map(&self) -> ViewportMap {
        let view = self.view.get();
        let (zoom, origin) = match self.placed.get() {
            // The view or the content may be smaller than when it was placed.
            Some((zoom, origin)) => (zoom, kept(view, self.content.get(), zoom, origin)),
            None => self.fitted(view),
        };
        ViewportMap { zoom, origin, view }
    }

    fn now(&self) -> ViewportMap {
        untrack(|| self.map())
    }

    /// Zoom and origin that show everything, with a small margin.
    fn fitted(&self, view: (f32, f32)) -> (f32, (f32, f32)) {
        let (w, h) = self.content.get();
        let (min, max) = self.limits.get();
        let zoom =
            ((view.0 - 2. * MARGIN).max(1.) / w.max(1.)).min((view.1 - 2. * MARGIN).max(1.) / h.max(1.));
        let zoom = zoom.clamp(min, max);
        (zoom, ((view.0 - w * zoom) / 2., (view.1 - h * zoom) / 2.))
    }

    /// Pixels per content unit (tracked).
    pub fn zoom(&self) -> f32 {
        self.map().zoom
    }

    /// Zooms around the middle of the view.
    pub fn set_zoom(&self, zoom: f32) {
        let view = self.now().view;
        self.zoom_around(zoom, point(px(view.0 / 2.), px(view.1 / 2.)));
    }

    /// Zooms so that the content under `at`, a point of the view, stays there.
    pub fn zoom_around(&self, zoom: f32, at: Point<Pixels>) {
        let map = self.now();
        let (min, max) = self.limits.get_untracked();
        if !zoom.is_finite() {
            return;
        }
        let zoom = zoom.clamp(min, max);
        let (x, y) = map.to_content(at);
        self.place(zoom, (f32::from(at.x) - x * zoom, f32::from(at.y) - y * zoom));
    }

    /// Moves the content by so many pixels.
    pub fn pan(&self, dx: f32, dy: f32) {
        let map = self.now();
        self.place(map.zoom, (map.origin.0 + dx, map.origin.1 + dy));
    }

    fn place(&self, zoom: f32, origin: (f32, f32)) {
        let (view, content) = (self.view.get_untracked(), self.content.get_untracked());
        let origin = kept(view, content, zoom, origin);
        self.placed.set(Some((zoom, origin)));
    }

    /// Shows everything, and keeps doing so when the view changes size, until
    /// the next zoom or pan.
    pub fn fit(&self) {
        self.placed.set(None);
    }

    /// Whether the view shows everything by itself (tracked).
    pub fn is_fitted(&self) -> bool {
        self.placed.with(Option::is_none)
    }

    /// Puts a content position in the middle of the view, as a navigator does.
    pub fn center_on(&self, x: f32, y: f32) {
        let map = self.now();
        self.place(map.zoom, (map.view.0 / 2. - x * map.zoom, map.view.1 / 2. - y * map.zoom));
    }

    /// Moves just enough to bring a content rectangle into sight.
    pub fn reveal(&self, x: f32, y: f32, width: f32, height: f32) {
        let map = self.now();
        let shift = |start: f32, length: f32, view: f32| {
            let end = start + length;
            if start < 0. || length > view {
                -start
            } else if end > view {
                view - end
            } else {
                0.
            }
        };
        let r = map.rect(x, y, width, height);
        let dx = shift(r.origin.x.into(), r.size.width.into(), map.view.0);
        let dy = shift(r.origin.y.into(), r.size.height.into(), map.view.1);
        if dx != 0. || dy != 0. {
            self.pan(dx, dy);
        }
    }

    /// The guides, to read, save or change.
    pub fn guides(&self) -> Signal<Vec<Guide>> {
        self.guides
    }

    /// Lets go of a guide: over a ruler or outside the view, it is removed.
    fn drop_guide(&self, index: usize, rulers: bool) {
        let map = self.now();
        let Some(guide) = self.guides.with_untracked(|g| g.get(index).copied()) else { return };
        let at = map.point(guide.at, guide.at);
        let (at, length) = if guide.axis == GuideAxis::X { (at.x, map.view.0) } else { (at.y, map.view.1) };
        if f32::from(at) < if rulers { RULER } else { 0. } || f32::from(at) > length {
            self.guides.update(|g| _ = g.remove(index));
        }
    }

    /// `at` moved onto the nearest guide of `axis` within `distance` pixels.
    pub fn snap(&self, axis: GuideAxis, at: f32, distance: f32) -> f32 {
        let reach = distance / self.now().zoom;
        self.guides.with_untracked(|guides| {
            let near = guides.iter().filter(|g| g.axis == axis && (g.at - at).abs() <= reach);
            near.min_by(|a, b| (a.at - at).abs().total_cmp(&(b.at - at).abs())).map_or(at, |g| g.at)
        })
    }
}

/// A view of `content` through `state`. `content` gets the current
/// [`ViewportMap`] and places itself with it; it fills the view, and is
/// built again whenever the view moves. Call in render; give it a size.
pub fn viewport<E: IntoElement>(
    id: impl Into<SharedString>,
    state: Viewport,
    content: impl FnOnce(&ViewportMap) -> E,
) -> ViewportView {
    let map = state.map();
    // The first frame only measures the view.
    let measured = map.view.0 > 0. && map.view.1 > 0.;
    ViewportView {
        id: id.into(),
        state,
        content: measured.then(|| content(&map).into_any_element()),
        rulers: false,
        theme: use_theme(),
        map,
        guides: if measured { state.guides.get() } else { Vec::new() },
    }
}

/// Builder returned by [`viewport`].
#[derive(IntoElement)]
pub struct ViewportView {
    id: SharedString,
    state: Viewport,
    content: Option<AnyElement>,
    rulers: bool,
    /// Read when built: `render` runs later, outside the component.
    theme: Theme,
    map: ViewportMap,
    guides: Vec<Guide>,
}

impl ViewportView {
    /// Shows rulers along the top and left edges. Guides are dragged out of
    /// them.
    pub fn rulers(mut self) -> Self {
        self.rulers = true;
        self
    }
}

/// A round distance between labelled ruler marks: 1, 2 or 5 times a power of
/// ten, at least 64 pixels apart.
fn mark_step(zoom: f32) -> f32 {
    let least = 64. / zoom;
    let power = 10f32.powf(least.log10().floor());
    [1., 2., 5., 10.].map(|m| m * power).into_iter().find(|s| *s >= least).unwrap_or(10. * power)
}

fn ruler(
    id: &SharedString,
    measures: GuideAxis,
    map: ViewportMap,
    state: Viewport,
    t: Theme,
) -> impl IntoElement {
    let across = measures == GuideAxis::X;
    let (origin, length) = if across { (map.origin.0, map.view.0) } else { (map.origin.1, map.view.1) };
    let step = mark_step(map.zoom);
    // Whatever the content's size: few enough to draw, and no overflow.
    let mark = |at: f32| (at / map.zoom / step).clamp(-1e15, 1e15);
    let first = mark(-origin).floor() as i64;
    let last = (mark(length - origin).ceil() as i64).min(first + 10_000);
    // Pulling down from the top ruler makes a horizontal guide.
    let (name, makes) = if across { ("x", GuideAxis::Y) } else { ("y", GuideAxis::X) };
    drag_area(ElementId::Name(format!("{id}-ruler-{name}").into()), move |e: &DragEvent, _, _| {
        // Rulers start in the view's corner, so `local` is a point of the view.
        let (x, y) = map.to_content(e.local);
        let at = if makes == GuideAxis::X { x } else { y };
        match e.phase {
            DragPhase::Start => state.guides.update(|g| g.push(Guide { axis: makes, at })),
            DragPhase::Move => state.guides.update(|g| {
                if let Some(guide) = g.last_mut() {
                    guide.at = at;
                }
            }),
            DragPhase::End => {
                let last = state.guides.with_untracked(Vec::len).saturating_sub(1);
                state.drop_guide(last, true);
            }
        }
    })
    .absolute()
    .top_0()
    .left_0()
    .overflow_hidden()
    .bg(t.surface)
    .border_color(t.border)
    .text_size(px(9.))
    .line_height(px(10.))
    .text_color(t.muted)
    .map(|d| {
        if across {
            d.h(px(RULER)).w_full().border_b_1().cursor(CursorStyle::ResizeUpDown)
        } else {
            d.w(px(RULER)).h_full().border_r_1().cursor(CursorStyle::ResizeLeftRight)
        }
    })
    .child(
        canvas(
            |_, _, _| {},
            move |b, _, window, _| {
                for i in first * 5..=last * 5 {
                    let at = px((origin + i as f32 * step / 5. * map.zoom).round());
                    let mark = px(if i % 5 == 0 { 8. } else { 4. });
                    let line = if across {
                        Bounds::new(point(b.left() + at, b.bottom() - mark), size(px(1.), mark))
                    } else {
                        Bounds::new(point(b.right() - mark, b.top() + at), size(mark, px(1.)))
                    };
                    window.paint_quad(fill(line, t.muted.opacity(0.7)));
                }
            },
        )
        .absolute()
        .size_full(),
    )
    .children((first..=last).map(|i| {
        let at = px(origin + i as f32 * step * map.zoom + 3.);
        let value = i as f32 * step;
        let label = if step < 1. { format!("{value:.2}") } else { format!("{value:.0}") };
        let label = div().absolute().child(label);
        if across { label.left(at).top(px(1.)) } else { label.top(at).left(px(2.)) }
    }))
}

impl RenderOnce for ViewportView {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let ViewportView { id, state, content, rulers, theme: t, map, guides } = self;
        let selector = id.to_string();
        let corner = Rc::new(Cell::new(Point::default()));
        let (corner_wheel, corner_pinch) = (corner.clone(), corner.clone());
        let under = canvas(
            move |b, window, _| {
                corner.set(b.origin);
                if state.view.is_alive() {
                    state.measured((b.size.width.into(), b.size.height.into()));
                }
                window.insert_hitbox(b, HitboxBehavior::Normal)
            },
            // Panning with the middle button works over anything in the
            // view, so it is taken before the content sees the press.
            move |_, hitbox, window, _| {
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture
                        && e.button == MouseButton::Middle
                        && hitbox.is_hovered(window)
                        && state.panning.is_alive()
                    {
                        state.panning.set(Some(e.position));
                        cx.stop_propagation();
                    }
                });
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, _| {
                    if phase != DispatchPhase::Capture || !state.panning.is_alive() {
                        return;
                    }
                    let Some(last) = state.panning.get_untracked() else { return };
                    let held = e.pressed_button == Some(MouseButton::Middle);
                    state.panning.set(held.then_some(e.position));
                    if held {
                        let d = e.position - last;
                        state.pan(d.x.into(), d.y.into());
                    }
                });
                window.on_mouse_event(move |e: &MouseUpEvent, phase, _, _| {
                    if phase == DispatchPhase::Capture
                        && e.button == MouseButton::Middle
                        && state.panning.is_alive()
                    {
                        state.panning.set(None);
                    }
                });
            },
        )
        .absolute()
        .size_full();
        let guide_id = id.clone();
        let guide_line = move |(index, guide): (usize, Guide)| {
            let at = map.point(guide.at, guide.at);
            let key = ElementId::Name(format!("{guide_id}-guide-{index}").into());
            let line = drag_area(key, move |e: &DragEvent, _, _| match e.phase {
                DragPhase::Start => {}
                DragPhase::Move => state.guides.update(|g| {
                    if let Some(g) = g.get_mut(index) {
                        let d = if guide.axis == GuideAxis::X { e.delta.x } else { e.delta.y };
                        g.at += f32::from(d) / map.zoom;
                    }
                }),
                DragPhase::End => state.drop_guide(index, rulers),
            })
            .absolute();
            let ink = div().bg(t.accent.opacity(0.8));
            // Five pixels to grab, one to see.
            match guide.axis {
                GuideAxis::X => line
                    .left(at.x - px(2.))
                    .top_0()
                    .h_full()
                    .w(px(5.))
                    .px(px(2.))
                    .cursor(CursorStyle::ResizeLeftRight)
                    .child(ink.w(px(1.)).h_full()),
                GuideAxis::Y => line
                    .top(at.y - px(2.))
                    .left_0()
                    .w_full()
                    .h(px(5.))
                    .py(px(2.))
                    .cursor(CursorStyle::ResizeUpDown)
                    .child(ink.h(px(1.)).w_full()),
            }
        };
        div()
            .id(ElementId::Name(id.clone()))
            .debug_selector(move || selector.clone())
            .relative()
            .size_full()
            .overflow_hidden()
            .on_scroll(move |e: &ScrollEvent, window, cx| {
                let line = f32::from(window.line_height());
                let (dx, dy) = match e.delta {
                    ScrollDelta::Pixels(p) => (p.x.into(), p.y.into()),
                    ScrollDelta::Lines(l) => (line * l.x, line * l.y),
                };
                if e.modifiers.secondary(cx) || e.modifiers.control || e.modifiers.alt {
                    state.zoom_around(state.now().zoom * (dy / 160.).exp(), e.position - corner_wheel.get());
                } else if e.modifiers.shift && dx == 0. {
                    state.pan(dy, 0.);
                } else {
                    state.pan(dx, dy);
                }
                cx.stop_propagation();
            })
            .on_pinch(move |e: &PinchEvent, _, cx| {
                state.zoom_around(state.now().zoom * (1. + e.delta), e.position - corner_pinch.get());
                cx.stop_propagation();
            })
            .child(under)
            .children(content)
            .children(guides.into_iter().enumerate().map(guide_line))
            .when(rulers, |d| {
                d.child(ruler(&id, GuideAxis::X, map, state, t))
                    .child(ruler(&id, GuideAxis::Y, map, state, t))
                    .child(div().absolute().top_0().left_0().size(px(RULER)).bg(t.surface))
            })
    }
}
