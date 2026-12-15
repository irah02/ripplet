//! The document canvas: tiled rendering, tools, and on-canvas overlays
//! (selection outline, marquee, crop, brush cursor).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use ripplet::gpui::{
    self, Bounds, CursorStyle, MouseButton, ScrollDelta, ScrollEvent, canvas, fill, point, size,
};
use ripplet::paint::{FrameImages, PixelBuffer, key};
use ripplet::prelude::*;
use ripplet_prism::engine::{Backdrop, Raster, TILE, composite_tile};
use ripplet_prism::filters::translate;
use ripplet_prism::selection::{Combine, Mask};

use crate::doc::{Doc, Layer, Tool, Workspace, from_color, to_color};

/// A selection outline: line segments in document coordinates.
type Segments = Vec<((f32, f32), (f32, f32))>;
/// The outline of the last selection drawn, keyed by its address.
type OutlineCache = Option<(usize, Rc<Segments>)>;

/// A drag on the canvas, in document coordinates.
#[derive(Clone, Copy, PartialEq)]
pub struct Rect {
    pub from: (f32, f32),
    pub to: (f32, f32),
}

impl Rect {
    pub fn normalized(&self) -> (f32, f32, f32, f32) {
        let (x0, x1) = (self.from.0.min(self.to.0), self.from.0.max(self.to.0));
        let (y0, y1) = (self.from.1.min(self.to.1), self.from.1.max(self.to.1));
        (x0, y0, x1 - x0, y1 - y0)
    }
}

/// Tool state that outlives a single drag (shown in the options bar).
#[derive(Clone, Copy)]
pub struct CanvasState {
    /// The crop box waiting to be applied.
    pub crop: Signal<Option<Rect>>,
}

impl CanvasState {
    pub fn new() -> Self {
        CanvasState { crop: signal(None) }
    }
}

/// State of a drag in progress.
#[derive(Default)]
struct Drag {
    last: Option<(f32, f32)>,
    carry: f32,
    serial: u64,
    panning: bool,
    start: (f32, f32),
    /// Lasso points, document coordinates.
    points: Vec<(f32, f32)>,
    /// Pixels of the layer being moved, as they were.
    moving: Option<(u64, Rc<Raster>)>,
}

/// What's drawn on top of the image while dragging.
#[derive(Clone, PartialEq)]
enum Overlay {
    None,
    Rect(Rect, bool),
    Lasso(Vec<(f32, f32)>),
    Line((f32, f32), (f32, f32)),
}

fn combine_for(ws: Workspace, modifiers: gpui::Modifiers) -> Combine {
    match (modifiers.shift, modifiers.alt) {
        (true, true) => Combine::Intersect,
        (true, false) => Combine::Add,
        (false, true) => Combine::Subtract,
        _ => ws.combine.get_untracked(),
    }
}

pub fn canvas_view(ws: Workspace, doc: Doc, state: CanvasState) -> Component {
    component(move || {
        let images = Rc::new(RefCell::new(FrameImages::new()));
        let drag = Rc::new(RefCell::new(Drag::default()));
        let overlay = signal(Overlay::None);
        let ants = signal(0u32);
        let stats = Rc::new(Cell::new((0usize, 0usize)));
        let origin = Rc::new(Cell::new((0f32, 0f32)));
        // March the ants while there's a selection.
        spawn_local(async move {
            loop {
                sleep(Duration::from_millis(140)).await;
                if untrack(|| doc.selection.with(Option::is_some)) {
                    ants.update(|a| *a = a.wrapping_add(1));
                }
            }
        })
        .detach();
        let outline_cache: Rc<RefCell<OutlineCache>> = Rc::default();

        move |_, _| {
            let zoom = doc.zoom.get();
            let (pan_x, pan_y) = doc.pan.get();
            let layers = doc.layers.get();
            let preview = doc.preview.get();
            let (w, h) = doc.size.get();
            let backdrop = ws.backdrop.get();
            let tool = ws.tool.get();
            let cursor = doc.cursor.get();
            let brush_size = ws.brush.size.get();
            let selection = doc.selection.get();
            let crop = state.crop.get();
            let phase = ants.get();

            // ---- tiles ----
            let images = images.clone();
            let stats_paint = stats.clone();
            let origin_pre = origin.clone();
            let tiles = canvas(
                move |bounds, _, _| {
                    origin_pre.set((f32::from(bounds.origin.x), f32::from(bounds.origin.y)));
                    let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                    if doc.viewport.get_untracked() != size && size.0 > 0. {
                        doc.viewport.set(size);
                        if doc.auto_fit.get_untracked() {
                            doc.fit();
                        }
                    }
                },
                move |bounds, (), window, _| {
                    let o = bounds.origin;
                    let views: Vec<_> = layers.iter().map(|l| l.view(preview.as_ref())).collect();
                    let mut images = images.borrow_mut();
                    let tile_px = TILE as f32 * zoom;
                    let (vw, vh) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                        for ty in 0..h.div_ceil(TILE) {
                            for tx in 0..w.div_ceil(TILE) {
                                let x = pan_x + tx as f32 * tile_px;
                                let y = pan_y + ty as f32 * tile_px;
                                let tw = (w - tx * TILE).min(TILE) as f32 * zoom;
                                let th = (h - ty * TILE).min(TILE) as f32 * zoom;
                                if x + tw < 0. || y + th < 0. || x > vw || y > vh {
                                    continue;
                                }
                                // Everything that affects this tile's pixels.
                                let k = key(&(
                                    tx,
                                    ty,
                                    backdrop_key(backdrop),
                                    views
                                        .iter()
                                        .map(|l| {
                                            let rev = if l.raster.width() == 0 {
                                                0
                                            } else {
                                                l.raster.tile_rev(tx, ty)
                                            };
                                            let adj = l.adjust.map_or(0, |a| a as *const _ as usize);
                                            (rev, adj, l.opacity.to_bits(), l.blend, l.visible)
                                        })
                                        .collect::<Vec<_>>(),
                                ));
                                let tile = Bounds::new(point(o.x + px(x), o.y + px(y)), size(px(tw), px(th)));
                                images.paint_in(window, k, tile, || {
                                    let (pw, ph, bgra) = composite_tile(&views, backdrop, tx, ty);
                                    PixelBuffer::from_bgra(pw, ph, bgra)
                                });
                            }
                        }
                    });
                    images.finish(window);
                    let s = images.take_stats();
                    if s != stats_paint.get() {
                        stats_paint.set(s);
                        spawn_local(async move { ws.tile_stats.set(s) }).detach();
                    }
                },
            )
            .absolute()
            .size_full();

            // ---- overlays ----
            let to_screen = move |(x, y): (f32, f32)| (pan_x + x * zoom, pan_y + y * zoom);
            let outline = selection.as_ref().map(|mask| {
                let ptr = Rc::as_ptr(mask) as usize;
                let mut cache = outline_cache.borrow_mut();
                match &*cache {
                    Some((p, segs)) if *p == ptr => segs.clone(),
                    _ => {
                        let segs = Rc::new(mask.outline());
                        *cache = Some((ptr, segs.clone()));
                        segs
                    }
                }
            });
            let overlay_now = overlay.get();
            let marks = canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    let o = bounds.origin;
                    let quad = |window: &mut gpui::Window, x: f32, y: f32, w: f32, h: f32, c: Hsla| {
                        window.paint_quad(fill(
                            Bounds::new(point(o.x + px(x), o.y + px(y)), size(px(w), px(h))),
                            c,
                        ));
                    };
                    let black = hsla(0., 0., 0., 0.9);
                    let white = hsla(0., 0., 1., 0.95);
                    // Marching ants: dashes alternate black and white, shifted each tick.
                    let ants = |window: &mut gpui::Window, a: (f32, f32), b: (f32, f32)| {
                        let (sa, sb) = (to_screen(a), to_screen(b));
                        let horizontal = (sa.1 - sb.1).abs() < 0.01;
                        let (start, end) = if horizontal {
                            (sa.0.min(sb.0), sa.0.max(sb.0))
                        } else {
                            (sa.1.min(sb.1), sa.1.max(sb.1))
                        };
                        let dash = 4.;
                        let shift = (phase % 2) as f32 * dash;
                        let mut t = start - ((start + shift) % (dash * 2.));
                        while t < end {
                            let s = t.max(start);
                            let e = (t + dash).min(end);
                            if e > s {
                                for (from, to, c) in
                                    [(s, e, black), ((t + dash).max(start), (t + dash * 2.).min(end), white)]
                                {
                                    if to > from {
                                        if horizontal {
                                            quad(window, from, sa.1.floor(), to - from, 1., c);
                                        } else {
                                            quad(window, sa.0.floor(), from, 1., to - from, c);
                                        }
                                    }
                                }
                            }
                            t += dash * 2.;
                        }
                    };
                    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                        if let Some(segs) = &outline {
                            for (a, b) in segs.iter() {
                                ants(window, *a, *b);
                            }
                        }
                        let rect_outline = |window: &mut gpui::Window, r: Rect| {
                            let (x, y, w, h) = r.normalized();
                            ants(window, (x, y), (x + w, y));
                            ants(window, (x, y + h), (x + w, y + h));
                            ants(window, (x, y), (x, y + h));
                            ants(window, (x + w, y), (x + w, y + h));
                        };
                        match &overlay_now {
                            Overlay::Rect(r, ellipse) => {
                                rect_outline(window, *r);
                                if *ellipse {
                                    let (x, y, w, h) = r.normalized();
                                    let (cx, cy) = to_screen((x + w / 2., y + h / 2.));
                                    let (rx, ry) = (w * zoom / 2., h * zoom / 2.);
                                    let mut path = gpui::PathBuilder::stroke(px(1.5));
                                    for i in 0..=72 {
                                        let a = i as f32 / 72. * std::f32::consts::TAU;
                                        let p =
                                            point(o.x + px(cx + rx * a.cos()), o.y + px(cy + ry * a.sin()));
                                        if i == 0 { path.move_to(p) } else { path.line_to(p) }
                                    }
                                    if let Ok(p) = path.build() {
                                        window.paint_path(p, white);
                                    }
                                }
                            }
                            Overlay::Lasso(points) if points.len() > 1 => {
                                let mut path = gpui::PathBuilder::stroke(px(1.5));
                                for (i, p) in points.iter().enumerate() {
                                    let (sx, sy) = to_screen(*p);
                                    let p = point(o.x + px(sx), o.y + px(sy));
                                    if i == 0 { path.move_to(p) } else { path.line_to(p) }
                                }
                                if let Ok(p) = path.build() {
                                    window.paint_path(p, white);
                                }
                            }
                            Overlay::Line(a, b) => {
                                let ((ax, ay), (bx, by)) = (to_screen(*a), to_screen(*b));
                                for (wdt, c) in [(3., black), (1.5, white)] {
                                    let mut path = gpui::PathBuilder::stroke(px(wdt));
                                    path.move_to(point(o.x + px(ax), o.y + px(ay)));
                                    path.line_to(point(o.x + px(bx), o.y + px(by)));
                                    if let Ok(p) = path.build() {
                                        window.paint_path(p, c);
                                    }
                                }
                            }
                            _ => {}
                        }
                        // Crop box: dim what's cut away, outline what stays.
                        if let Some(r) = crop {
                            let (x, y, cw, ch) = r.normalized();
                            let (ix, iy) = to_screen((0., 0.));
                            let (iw, ih) = (w as f32 * zoom, h as f32 * zoom);
                            let (cx0, cy0) = to_screen((x, y));
                            let (cx1, cy1) = to_screen((x + cw, y + ch));
                            let dim = hsla(0., 0., 0., 0.55);
                            quad(window, ix, iy, iw, (cy0 - iy).max(0.), dim);
                            quad(window, ix, cy1, iw, (iy + ih - cy1).max(0.), dim);
                            quad(window, ix, cy0, (cx0 - ix).max(0.), cy1 - cy0, dim);
                            quad(window, cx1, cy0, (ix + iw - cx1).max(0.), cy1 - cy0, dim);
                            for t in 1..3 {
                                let f = t as f32 / 3.;
                                quad(
                                    window,
                                    cx0 + (cx1 - cx0) * f,
                                    cy0,
                                    1.,
                                    cy1 - cy0,
                                    hsla(0., 0., 1., 0.35),
                                );
                                quad(
                                    window,
                                    cx0,
                                    cy0 + (cy1 - cy0) * f,
                                    cx1 - cx0,
                                    1.,
                                    hsla(0., 0., 1., 0.35),
                                );
                            }
                            rect_outline(window, r);
                        }
                    });
                },
            )
            .absolute()
            .size_full();

            // ---- input ----
            let drag = drag.clone();
            let origin_scroll = origin.clone();
            let area = drag_area("canvas", move |e, _, _| {
                let local = (f32::from(e.local.x), f32::from(e.local.y));
                let p = doc.doc_point(local);
                let mut d = drag.borrow_mut();
                let tool = ws.tool.get_untracked();
                if e.phase == DragPhase::Start {
                    d.panning = tool == Tool::Hand
                        || e.button == MouseButton::Middle
                        || e.button == MouseButton::Right;
                    d.serial += 1;
                    d.start = p;
                    d.points.clear();
                }
                if d.panning {
                    doc.pan_by(f32::from(e.delta.x), f32::from(e.delta.y));
                    return;
                }
                doc.cursor.set(Some(p));
                let report = |r: Result<(), String>| {
                    if let Err(msg) = r {
                        toast::error(msg);
                    }
                };
                let start = d.start;
                let (w, h) = doc.dims();
                let inside = p.0 >= 0. && p.1 >= 0. && p.0 < w as f32 && p.1 < h as f32;
                match (tool, e.phase) {
                    (Tool::Brush | Tool::Eraser, phase) => {
                        if phase == DragPhase::End {
                            d.last = None;
                            doc.history.seal();
                            return;
                        }
                        let from = if phase == DragPhase::Start {
                            d.carry = 0.;
                            p
                        } else {
                            d.last.unwrap_or(p)
                        };
                        d.last = Some(p);
                        let dab = ws.dab(tool == Tool::Eraser);
                        let spacing = ws.brush.spacing.get_untracked();
                        let mut carry = d.carry;
                        let id = doc.active.get_untracked();
                        let label = if tool == Tool::Brush { "Brush stroke" } else { "Erase" };
                        let result =
                            doc.history.transact_merging(format!("stroke-{}", d.serial), label, || {
                                doc.paint(id, |r| r.stroke_segment(from, p, &dab, spacing, &mut carry))
                            });
                        d.carry = carry;
                        if phase == DragPhase::Start {
                            report(result);
                        }
                    }
                    (Tool::Move, DragPhase::Start) => {
                        let id = doc.active.get_untracked();
                        match doc.find(id) {
                            Ok(l) if l.locked => _ = toast::error(format!("“{}” is locked", l.name)),
                            Ok(l) if !l.is_adjustment() => d.moving = Some((id, l.raster.clone())),
                            _ => {}
                        }
                    }
                    (Tool::Move, DragPhase::Move) => {
                        if let Some((id, original)) = d.moving.clone() {
                            let (dx, dy) = ((p.0 - start.0).round() as i32, (p.1 - start.1).round() as i32);
                            doc.history.transact_merging(format!("move-{}", d.serial), "Move", || {
                                doc.edit_layer(id, |l| l.raster = Rc::new(translate(&original, dx, dy)))
                            });
                        }
                    }
                    (Tool::Move, DragPhase::End) => {
                        d.moving = None;
                        doc.history.seal();
                    }
                    (Tool::Marquee | Tool::Ellipse | Tool::Crop, DragPhase::Start | DragPhase::Move) => {
                        let rect = Rect { from: start, to: p };
                        if tool == Tool::Crop {
                            state.crop.set(Some(clamp_rect(rect, w, h)));
                        } else {
                            overlay.set(Overlay::Rect(rect, tool == Tool::Ellipse));
                        }
                    }
                    (Tool::Marquee | Tool::Ellipse, DragPhase::End) => {
                        overlay.set(Overlay::None);
                        let (x, y, rw, rh) = Rect { from: start, to: p }.normalized();
                        let how = combine_for(ws, e.modifiers);
                        if rw * zoom < 2. && rh * zoom < 2. {
                            if how == Combine::Replace {
                                doc.history.transact("Deselect", || doc.deselect());
                            }
                            return;
                        }
                        let mut mask = if tool == Tool::Ellipse {
                            Mask::ellipse(w, h, x + rw / 2., y + rh / 2., rw / 2., rh / 2.)
                        } else {
                            Mask::rect(w, h, x, y, rw, rh)
                        };
                        let feather = ws.select.feather.get_untracked();
                        if feather > 0. {
                            mask.feather(feather);
                        }
                        doc.history.transact(
                            if tool == Tool::Ellipse { "Elliptical Marquee" } else { "Rectangular Marquee" },
                            || doc.select(mask, how),
                        );
                    }
                    (Tool::Crop, DragPhase::End) => {
                        if let Some(r) = state.crop.get_untracked() {
                            let (_, _, cw, ch) = r.normalized();
                            if cw < 1. || ch < 1. {
                                state.crop.set(None);
                            }
                        }
                    }
                    (Tool::Lasso, DragPhase::Start | DragPhase::Move) => {
                        d.points.push(p);
                        overlay.set(Overlay::Lasso(d.points.clone()));
                    }
                    (Tool::Lasso, DragPhase::End) => {
                        overlay.set(Overlay::None);
                        let points = std::mem::take(&mut d.points);
                        let how = combine_for(ws, e.modifiers);
                        if points.len() < 3 {
                            if how == Combine::Replace {
                                doc.history.transact("Deselect", || doc.deselect());
                            }
                            return;
                        }
                        let mut mask = Mask::polygon(w, h, &points);
                        let feather = ws.select.feather.get_untracked();
                        if feather > 0. {
                            mask.feather(feather);
                        }
                        doc.history.transact("Lasso", || doc.select(mask, how));
                    }
                    (Tool::Fill, DragPhase::Start) => {
                        if inside {
                            let c = to_color(ws.color.get_untracked());
                            let tol = ws.select.tolerance.get_untracked().round() as u8;
                            let id = doc.active.get_untracked();
                            report(doc.history.transact("Paint Bucket", || {
                                doc.paint(id, |r| _ = r.flood_fill(p.0 as u32, p.1 as u32, c, tol))
                            }));
                        }
                    }
                    (Tool::Picker, DragPhase::Start | DragPhase::Move) => {
                        if let Some(c) = doc.sample(p.0, p.1) {
                            if e.modifiers.alt {
                                ws.secondary.set(from_color(c))
                            } else {
                                ws.color.set(from_color(c))
                            }
                        }
                    }
                    (Tool::Gradient, DragPhase::Start | DragPhase::Move) => {
                        overlay.set(Overlay::Line(start, p))
                    }
                    (Tool::Gradient, DragPhase::End) => {
                        overlay.set(Overlay::None);
                        let stops = ws.gradient_stops();
                        let id = doc.active.get_untracked();
                        if (p.0 - start.0).abs() + (p.1 - start.1).abs() > 1. {
                            report(doc.history.transact("Gradient", || {
                                doc.paint(id, |r| r.linear_gradient(start, p, &stops))
                            }));
                        }
                    }
                    (Tool::Zoom, DragPhase::Start) => {
                        doc.zoom_at(if e.modifiers.alt { 0.5 } else { 2. }, local);
                    }
                    _ => {}
                }
            })
            .size_full()
            .overflow_hidden()
            .bg(hsla(0., 0., 0.145, 1.))
            .cursor(match tool {
                Tool::Hand => CursorStyle::OpenHand,
                Tool::Move => CursorStyle::Arrow,
                Tool::Zoom
                | Tool::Brush
                | Tool::Eraser
                | Tool::Marquee
                | Tool::Ellipse
                | Tool::Lasso
                | Tool::Crop
                | Tool::Picker
                | Tool::Fill
                | Tool::Gradient => CursorStyle::Crosshair,
            })
            .on_scroll(move |e: &ScrollEvent, _, _| {
                let d = match e.delta {
                    ScrollDelta::Pixels(p) => (f32::from(p.x), f32::from(p.y)),
                    ScrollDelta::Lines(l) => (l.x * 40., l.y * 40.),
                };
                if e.modifiers.control || e.modifiers.platform || e.modifiers.alt {
                    let o = origin_scroll.get();
                    let at = (f32::from(e.position.x) - o.0, f32::from(e.position.y) - o.1);
                    doc.zoom_at((1.0018f32).powf(d.1), at);
                } else if e.modifiers.shift {
                    doc.pan_by(d.1, d.0);
                } else {
                    doc.pan_by(d.0, d.1);
                }
            })
            .child(tiles)
            .child(hover_tracker(doc));

            // Image edge, then overlays, then the brush cursor.
            let edge = div()
                .absolute()
                .left(px(pan_x - 1.))
                .top(px(pan_y - 1.))
                .w(px(w as f32 * zoom + 2.))
                .h(px(h as f32 * zoom + 2.))
                .border_1()
                .border_color(hsla(0., 0., 0., 0.7));
            let brush_cursor = cursor.filter(|_| matches!(tool, Tool::Brush | Tool::Eraser)).map(|(x, y)| {
                let r = (brush_size * zoom / 2.).max(2.);
                let (sx, sy) = to_screen((x, y));
                div()
                    .absolute()
                    .left(px(sx - r))
                    .top(px(sy - r))
                    .size(px(r * 2.))
                    .rounded_full()
                    .border_1()
                    .border_color(hsla(0., 0., 1., 0.85))
                    .child(div().size_full().rounded_full().border_1().border_color(hsla(0., 0., 0., 0.35)))
            });
            area.child(edge).child(marks).children(brush_cursor)
        }
    })
    .key(("canvas", doc.id as usize))
}

fn clamp_rect(r: Rect, w: u32, h: u32) -> Rect {
    let c = |p: (f32, f32)| (p.0.clamp(0., w as f32).round(), p.1.clamp(0., h as f32).round());
    Rect { from: c(r.from), to: c(r.to) }
}

/// Tracks the pointer over the canvas for the brush cursor and the status
/// bar.
fn hover_tracker(doc: Doc) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, _, _| {
                if phase != gpui::DispatchPhase::Bubble {
                    return;
                }
                let local =
                    (f32::from(e.position.x - bounds.origin.x), f32::from(e.position.y - bounds.origin.y));
                let next = bounds.contains(&e.position).then(|| doc.doc_point(local));
                if doc.cursor.get_untracked() != next {
                    doc.cursor.set(next);
                }
            });
        },
    )
    .absolute()
    .size_full()
}

fn backdrop_key(b: Backdrop) -> (u8, [u8; 4]) {
    match b {
        Backdrop::Checker => (0, [0; 4]),
        Backdrop::Solid(c) => (1, c),
        Backdrop::Transparent => (2, [0; 4]),
    }
}

/// A small live picture of `layer` (or of the whole image), for the layers
/// panel and the navigator.
pub fn thumbnail(
    layers: Vec<Layer>,
    preview: Option<(u64, Rc<Raster>)>,
    size_px: f32,
    which: Option<u64>,
) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            THUMBS.with(|cache| {
                let mut cache = cache.borrow_mut();
                let views: Vec<_> = layers
                    .iter()
                    .filter(|l| which.is_none_or(|id| l.id == id))
                    .map(|l| l.view(preview.as_ref()))
                    .collect();
                let Some(first) = views.iter().find(|v| v.raster.width() > 0) else { return };
                let (w, h) = (first.raster.width(), first.raster.height());
                let k = key(&(
                    size_px.to_bits(),
                    views
                        .iter()
                        .map(|v| {
                            let revs: Vec<u64> = (0..v.raster.tiles_y())
                                .flat_map(|ty| (0..v.raster.tiles_x()).map(move |tx| (tx, ty)))
                                .map(|(tx, ty)| v.raster.tile_rev(tx, ty))
                                .collect();
                            (
                                revs,
                                v.adjust.map_or(0, |a| a as *const _ as usize),
                                v.opacity.to_bits(),
                                v.blend,
                                v.visible,
                            )
                        })
                        .collect::<Vec<_>>(),
                ));
                let scale =
                    (f32::from(bounds.size.width) / w as f32).min(f32::from(bounds.size.height) / h as f32);
                let (dw, dh) = (w as f32 * scale, h as f32 * scale);
                let dest = Bounds::new(
                    point(
                        bounds.origin.x + (bounds.size.width - px(dw)) / 2.,
                        bounds.origin.y + (bounds.size.height - px(dh)) / 2.,
                    ),
                    size(px(dw), px(dh)),
                );
                cache.paint_in(window, k, dest, || {
                    let flat = if views.len() == 1 && views[0].adjust.is_none() {
                        (*views[0].raster).clone()
                    } else {
                        ripplet_prism::engine::flatten(&views)
                    };
                    let (tw, th, mut rgba) = ripplet_prism::filters::thumbnail(&flat, (size_px * 2.) as u32);
                    // Over a checkerboard, so transparency reads.
                    for (i, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        let (x, y) = ((i as u32 % tw) / 4, (i as u32 / tw) / 4);
                        let bg = if (x + y) % 2 == 0 { 200. } else { 150. };
                        let a = px[3] as f32 / 255.;
                        for c in &mut px[..3] {
                            *c = (*c as f32 * a + bg * (1. - a)) as u8;
                        }
                        px[3] = 255;
                    }
                    PixelBuffer::from_rgba(tw, th, rgba)
                });
            });
        },
    )
}

thread_local! {
    /// One cache for every thumbnail: a thumbnail not drawn in a frame is
    /// freed by the next `finish_thumbnails`.
    static THUMBS: RefCell<FrameImages> = RefCell::new(FrameImages::new());
}

/// Ends a frame's thumbnails (frees the ones not drawn). Painted last.
pub fn finish_thumbnails() -> impl IntoElement {
    canvas(|_, _, _| (), |_, (), window, _| THUMBS.with(|c| c.borrow_mut().finish(window)))
        .absolute()
        .size_0()
}
