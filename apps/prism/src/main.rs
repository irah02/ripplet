//! Prism: a layered paint and image editor built on Ripplet.
//!
//! What it shows off:
//! - a tiled canvas composited on the CPU, where only changed tiles are
//!   re-rendered (`FrameImages::paint_in`) and panning/zooming re-renders none;
//! - layers with blend modes, opacity, lock and visibility, and undo that
//!   copies a layer's pixels only when a stroke first touches them;
//! - pro controls (colour picker, curves, gradient editor, scrubbable number
//!   fields), resizable panes, a history panel;
//! - every action as a command: menus, shortcuts, the palette, and MCP tools
//!   so an AI agent can paint (`prism --mcp`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod doc;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use doc::{Doc, Layer, Tool, color_hex, from_color, to_color};
use ripplet::gpui::{self, FontWeight, MouseButton, ScrollDelta, ScrollEvent, canvas};
use ripplet::paint::{FrameImages, PixelBuffer, key};
use ripplet::prelude::*;
use ripplet::ui::{Variant, button};
use ripplet_prism::engine::{Backdrop, Blend, TILE, composite_tile};

fn main() {
    App::new("Prism").app_id("dev.ripplet.Prism").size(1440., 900.).automation(true).run(|| {
        component(|| {
            let doc = Doc::new(1600, 1000);
            move |_, _| app(doc)
        })
    });
}

fn app(doc: Doc) -> Component {
    component_with(move |_, cx| {
        commands::register(doc);
        app_menus(cx, menus);
        let right = signal(300f32);
        move |_, _| {
            let t = use_theme();
            div()
                .size_full()
                .flex()
                .flex_col()
                .bg(t.background)
                .text_color(t.text)
                .text_sm()
                .child(top_bar(doc))
                .child(
                    div().flex_1().min_h_0().child(
                        split(
                            "main",
                            right,
                            div()
                                .size_full()
                                .flex()
                                .child(toolbar(doc))
                                .child(div().flex_1().min_w_0().child(canvas_view(doc))),
                            inspector(doc),
                        )
                        .size_second()
                        .min(240.)
                        .max(520.)
                        .reset_to(300.),
                    ),
                )
                .child(status_bar(doc))
                .child(command_palette())
        }
    })
}

fn menus() -> Vec<AppMenu> {
    let items = |ids: &[&str]| -> Vec<MenuItem> {
        ids.iter().map(|id| if *id == "-" { MenuItem::separator() } else { command::menu_item(id) }).collect()
    };
    let mut file = items(&["canvas.export", "canvas.import", "-"]);
    file.push(MenuItem::with_app("Quit", |_, cx| cx.quit()).hint(command::format_keys("mod-q")));
    vec![
        AppMenu::new("File", file),
        AppMenu::new("Edit", items(&["edit.undo", "edit.redo", "-", "color.swap"])),
        AppMenu::new(
            "Layer",
            items(&[
                "layer.new",
                "layer.duplicate",
                "layer.merge-down",
                "-",
                "layer.raise",
                "layer.lower",
                "-",
                "layer.delete",
            ]),
        ),
        AppMenu::new("Adjust", items(&["adjust.curves", "adjust.invert"])),
        AppMenu::new(
            "View",
            items(&[
                "view.zoom-in",
                "view.zoom-out",
                "view.fit",
                "view.actual",
                "-",
                "view.backdrop",
                "-",
                "palette.open",
            ]),
        ),
    ]
}

// ===========================================================================
// Chrome
// ===========================================================================

fn top_bar(doc: Doc) -> impl IntoElement {
    let t = use_theme();
    div()
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .h(px(36.))
        .border_b_1()
        .border_color(t.border)
        .bg(t.surface)
        .child(div().font_weight(FontWeight::BOLD).text_color(t.accent).child("◆ Prism"))
        .child(div().text_color(t.muted).child(format!("Untitled — {}×{}", doc.width, doc.height)))
        .child(div().flex_1())
        .child(
            div()
                .flex()
                .gap_1()
                .child(
                    button("undo", "↶", Variant::Ghost)
                        .on_click(|_, _, _| command::trigger("edit.undo", Args::new())),
                )
                .child(
                    button("redo", "↷", Variant::Ghost)
                        .on_click(|_, _, _| command::trigger("edit.redo", Args::new())),
                )
                .child(
                    button("zoom-out", "−", Variant::Ghost)
                        .on_click(|_, _, _| command::trigger("view.zoom-out", Args::new())),
                )
                .child(
                    div()
                        .w(px(56.))
                        .flex()
                        .justify_center()
                        .items_center()
                        .text_xs()
                        .child(format!("{:.0}%", doc.zoom.get() * 100.)),
                )
                .child(
                    button("zoom-in", "+", Variant::Ghost)
                        .on_click(|_, _, _| command::trigger("view.zoom-in", Args::new())),
                )
                .child(
                    button("fit", "Fit", Variant::Ghost)
                        .on_click(|_, _, _| command::trigger("view.fit", Args::new())),
                )
                .child(
                    button(
                        "palette",
                        format!("Commands  {}", command::format_keys("mod-shift-p")),
                        Variant::Ghost,
                    )
                    .on_click(|_, _, _| command::trigger("palette.open", Args::new())),
                ),
        )
}

fn toolbar(doc: Doc) -> impl IntoElement {
    let t = use_theme();
    let current = doc.tool.get();
    let (fg, bg) = (doc.color.get(), doc.secondary.get());
    div()
        .w(px(48.))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .items_center()
        .gap_1()
        .py_2()
        .border_r_1()
        .border_color(t.border)
        .bg(t.surface)
        .children(Tool::ALL.map(|tool| {
            let on = tool == current;
            div()
                .id(SharedString::from(format!("tool-{}", tool.id())))
                .debug_selector(move || format!("tool-{}", tool.id()))
                .size(px(36.))
                .rounded_md()
                .flex()
                .items_center()
                .justify_center()
                .text_lg()
                .cursor_pointer()
                .when(on, |d| d.bg(t.accent).text_color(t.accent_text))
                .when(!on, |d| d.hover(move |s| s.bg(t.border)))
                .tooltip(tooltip(format!("{} ({})", tool.label(), tool.key().to_uppercase())))
                .on_click(move |_, _, _| doc.tool.set(tool))
                .child(tool.glyph())
        }))
        .child(div().h(px(12.)))
        // Foreground / background colours, swap with X.
        .child(
            div()
                .id("swatches")
                .relative()
                .size(px(38.))
                .cursor_pointer()
                .tooltip(tooltip("Colours (X swaps)"))
                .on_click(|_, _, _| command::trigger("color.swap", Args::new()))
                .child(
                    div()
                        .absolute()
                        .right_0()
                        .bottom_0()
                        .size(px(24.))
                        .rounded_sm()
                        .border_1()
                        .border_color(t.border)
                        .bg(bg),
                )
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .size(px(24.))
                        .rounded_sm()
                        .border_1()
                        .border_color(t.text)
                        .bg(fg),
                ),
        )
}

fn status_bar(doc: Doc) -> impl IntoElement {
    let t = use_theme();
    let (rendered, reused) = doc.tile_stats.get();
    let cursor = doc.cursor.get().map(|(x, y)| (x.floor(), y.floor()));
    let pos = match cursor {
        Some((x, y)) if x >= 0. && y >= 0. && x < doc.width as f32 && y < doc.height as f32 => {
            let sample = doc.sample(x, y).map(color_hex).unwrap_or_else(|| "transparent".into());
            format!("{x:.0}, {y:.0}   {sample}")
        }
        _ => "—".into(),
    };
    let layer = doc.active_layer().map(|l| l.name).unwrap_or_default();
    div()
        .flex()
        .items_center()
        .gap_4()
        .px_3()
        .h(px(26.))
        .border_t_1()
        .border_color(t.border)
        .bg(t.surface)
        .text_xs()
        .text_color(t.muted)
        .child(doc.tool.get().label())
        .child(format!("Layer: {layer}"))
        .child(pos)
        .child(div().flex_1())
        .child(format!("tiles: {rendered} composited, {reused} cached"))
        .child(match doc.history.undo_label() {
            Some(l) => format!("Undo: {l}"),
            None => "Nothing to undo".into(),
        })
}

// ===========================================================================
// Canvas
// ===========================================================================

/// State of a stroke in progress.
#[derive(Default)]
struct Stroke {
    last: Option<(f32, f32)>,
    carry: f32,
    serial: u64,
    gradient_from: Option<(f32, f32)>,
    panning: bool,
}

fn canvas_view(doc: Doc) -> Component {
    component(move || {
        let images = Rc::new(RefCell::new(FrameImages::new()));
        let stroke = Rc::new(RefCell::new(Stroke::default()));
        let gradient_line = signal(None::<((f32, f32), (f32, f32))>);
        let stats = Rc::new(Cell::new((0usize, 0usize)));
        move |_, _| {
            let t = use_theme();
            let zoom = doc.zoom.get();
            let (pan_x, pan_y) = doc.pan.get();
            let layers = doc.layers.get();
            let backdrop = doc.backdrop.get();
            let tool = doc.tool.get();
            let cursor = doc.cursor.get();
            let brush_size = doc.brush.size.get();
            let (w, h) = (doc.width, doc.height);

            let images = images.clone();
            let stats_paint = stats.clone();
            let tiles = canvas(
                move |bounds, _, _| {
                    let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                    if doc.viewport.get_untracked() != size && size.0 > 0. {
                        doc.viewport.set(size);
                        if doc.auto_fit.get_untracked() {
                            doc.fit();
                        }
                    }
                },
                move |bounds, (), window, _| {
                    let origin = bounds.origin;
                    let views: Vec<_> = layers.iter().map(Layer::view).collect();
                    let mut images = images.borrow_mut();
                    let tile_px = TILE as f32 * zoom;
                    let (tx_n, ty_n) = (w.div_ceil(TILE), h.div_ceil(TILE));
                    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                        for ty in 0..ty_n {
                            for tx in 0..tx_n {
                                let x = pan_x + tx as f32 * tile_px;
                                let y = pan_y + ty as f32 * tile_px;
                                let tw = (w - tx * TILE).min(TILE) as f32 * zoom;
                                let th = (h - ty * TILE).min(TILE) as f32 * zoom;
                                let vw = f32::from(bounds.size.width);
                                let vh = f32::from(bounds.size.height);
                                if x + tw < 0. || y + th < 0. || x > vw || y > vh {
                                    continue; // off screen
                                }
                                // Everything that affects this tile's pixels.
                                let k = key(&(
                                    tx,
                                    ty,
                                    backdrop_key(backdrop),
                                    views
                                        .iter()
                                        .map(|l| {
                                            (
                                                l.raster.tile_rev(tx, ty),
                                                l.opacity.to_bits(),
                                                l.blend,
                                                l.visible,
                                            )
                                        })
                                        .collect::<Vec<_>>(),
                                ));
                                let tile_bounds = gpui::Bounds::new(
                                    gpui::point(origin.x + px(x), origin.y + px(y)),
                                    gpui::size(px(tw), px(th)),
                                );
                                images.paint_in(window, k, tile_bounds, || {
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
                        // Reported after the frame, not during paint.
                        spawn_local(async move { doc.tile_stats.set(s) }).detach();
                    }
                },
            )
            .absolute()
            .size_full();

            let stroke = stroke.clone();
            let area = drag_area("canvas", move |e, _, _| {
                let local = (f32::from(e.local.x), f32::from(e.local.y));
                let p = doc.doc_point(local);
                let mut s = stroke.borrow_mut();
                let tool = doc.tool.get_untracked();
                if e.phase == DragPhase::Start {
                    s.panning = tool == Tool::Hand
                        || e.button == MouseButton::Middle
                        || e.button == MouseButton::Right;
                    s.serial += 1;
                }
                if s.panning {
                    doc.pan_by(f32::from(e.delta.x), f32::from(e.delta.y));
                    return;
                }
                doc.cursor.set(Some(p));
                let report = |r: Result<(), String>| {
                    if let Err(msg) = r {
                        toast::error(msg);
                    }
                };
                match (tool, e.phase) {
                    (Tool::Brush | Tool::Eraser, phase) => {
                        let key = format!("stroke-{}", s.serial);
                        let label = if tool == Tool::Brush { "Brush stroke" } else { "Erase" };
                        if phase == DragPhase::End {
                            s.last = None;
                            doc.history.seal();
                            return;
                        }
                        let from = if phase == DragPhase::Start {
                            s.carry = 0.;
                            p
                        } else {
                            s.last.unwrap_or(p)
                        };
                        s.last = Some(p);
                        let dab = doc.dab(tool == Tool::Eraser);
                        let spacing = doc.brush.spacing.get_untracked();
                        let mut carry = s.carry;
                        let id = doc.active.get_untracked();
                        let result = doc.history.transact_merging(key, label, || {
                            doc.paint(id, |r| r.stroke_segment(from, p, &dab, spacing, &mut carry))
                        });
                        s.carry = carry;
                        if phase == DragPhase::Start {
                            report(result);
                        }
                    }
                    (Tool::Fill, DragPhase::Start) => {
                        if p.0 >= 0. && p.1 >= 0. && p.0 < w as f32 && p.1 < h as f32 {
                            let c = to_color(doc.color.get_untracked());
                            let id = doc.active.get_untracked();
                            report(doc.history.transact("Fill", || {
                                doc.paint(id, |r| _ = r.flood_fill(p.0 as u32, p.1 as u32, c, 24))
                            }));
                        }
                    }
                    (Tool::Picker, DragPhase::Start | DragPhase::Move) => {
                        if let Some(c) = doc.sample(p.0, p.1) {
                            doc.color.set(from_color(c));
                        }
                    }
                    (Tool::Gradient, DragPhase::Start) => {
                        s.gradient_from = Some(p);
                        gradient_line.set(Some((local, local)));
                    }
                    (Tool::Gradient, DragPhase::Move) => {
                        let start = gradient_line.get_untracked().map_or(local, |l| l.0);
                        gradient_line.set(Some((start, local)));
                    }
                    (Tool::Gradient, DragPhase::End) => {
                        gradient_line.set(None);
                        if let Some(from) = s.gradient_from.take() {
                            let stops = doc.gradient_stops();
                            let id = doc.active.get_untracked();
                            report(doc.history.transact("Gradient", || {
                                doc.paint(id, |r| r.linear_gradient(from, p, &stops))
                            }));
                        }
                    }
                    _ => {}
                }
            })
            .size_full()
            .overflow_hidden()
            .bg(gpui::hsla(0., 0., 0.13, 1.))
            .cursor(match tool {
                Tool::Hand => gpui::CursorStyle::OpenHand,
                Tool::Brush | Tool::Eraser => gpui::CursorStyle::Crosshair,
                _ => gpui::CursorStyle::Arrow,
            })
            .on_scroll(move |e: &ScrollEvent, _, _| {
                let d = match e.delta {
                    ScrollDelta::Pixels(p) => (f32::from(p.x), f32::from(p.y)),
                    ScrollDelta::Lines(l) => (l.x * 40., l.y * 40.),
                };
                if e.modifiers.control || e.modifiers.platform {
                    let at = canvas_point(doc, e.position);
                    doc.zoom_at((1.0015f32).powf(d.1), at);
                } else {
                    doc.pan_by(d.0, d.1);
                }
            })
            .child(tiles)
            .child(hover_tracker(doc));

            // Overlays: image border, brush outline, gradient line.
            let border = div()
                .absolute()
                .left(px(pan_x - 1.))
                .top(px(pan_y - 1.))
                .w(px(w as f32 * zoom + 2.))
                .h(px(h as f32 * zoom + 2.))
                .border_1()
                .border_color(gpui::hsla(0., 0., 0., 0.6));
            let outline = cursor.filter(|_| matches!(tool, Tool::Brush | Tool::Eraser)).map(|(x, y)| {
                let r = brush_size * zoom / 2.;
                let (sx, sy) = (pan_x + x * zoom, pan_y + y * zoom);
                div()
                    .absolute()
                    .left(px(sx - r))
                    .top(px(sy - r))
                    .size(px(r * 2.))
                    .rounded_full()
                    .border_1()
                    .border_color(gpui::hsla(0., 0., 1., 0.8))
            });
            let line = gradient_line.get().map(|(a, b)| {
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        let o = bounds.origin;
                        let mut path = gpui::PathBuilder::stroke(px(2.));
                        path.move_to(gpui::point(o.x + px(a.0), o.y + px(a.1)));
                        path.line_to(gpui::point(o.x + px(b.0), o.y + px(b.1)));
                        if let Ok(path) = path.build() {
                            window.paint_path(path, gpui::hsla(0., 0., 1., 0.9));
                        }
                    },
                )
                .absolute()
                .size_full()
            });
            area.child(border).children(outline).children(line).child(
                div()
                    .absolute()
                    .bottom_2()
                    .left_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(gpui::hsla(0., 0., 0., 0.55))
                    .text_xs()
                    .text_color(t.muted)
                    .child("Scroll to pan · Ctrl+scroll to zoom · right-drag pans"),
            )
        }
    })
}

/// Window position to canvas-local position (the canvas's bounds are
/// remembered by its hover tracker).
fn canvas_point(_doc: Doc, p: gpui::Point<gpui::Pixels>) -> (f32, f32) {
    let o = CANVAS_ORIGIN.with(|c| c.get());
    (f32::from(p.x) - o.0, f32::from(p.y) - o.1)
}

thread_local! {
    static CANVAS_ORIGIN: Cell<(f32, f32)> = const { Cell::new((0., 0.)) };
}

/// Tracks the pointer over the canvas for the brush outline and the
/// status bar, and remembers where the canvas is in the window.
fn hover_tracker(doc: Doc) -> impl IntoElement {
    canvas(
        |bounds, _, _| {
            CANVAS_ORIGIN.with(|c| c.set((f32::from(bounds.origin.x), f32::from(bounds.origin.y))))
        },
        move |bounds, (), window, _| {
            window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, _, _| {
                if phase != gpui::DispatchPhase::Bubble {
                    return;
                }
                let local =
                    (f32::from(e.position.x - bounds.origin.x), f32::from(e.position.y - bounds.origin.y));
                let inside = bounds.contains(&e.position);
                let next = inside.then(|| doc.doc_point(local));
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
        #[allow(unreachable_patterns)]
        _ => (3, [0; 4]),
    }
}

// ===========================================================================
// Inspector
// ===========================================================================

fn section(title: &'static str, body: impl IntoElement) -> impl IntoElement {
    let t = use_theme();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .border_b_1()
        .border_color(t.border)
        .child(
            div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(t.muted).child(title.to_uppercase()),
        )
        .child(body)
}

fn inspector(doc: Doc) -> impl IntoElement {
    let t = use_theme();
    let tool = doc.tool.get();
    div()
        .id("inspector")
        .size_full()
        .overflow_y_scroll()
        .bg(t.surface)
        .border_l_1()
        .border_color(t.border)
        .child(section("Colour", color_picker("color", doc.color).history(doc.history, "Colour")))
        .child(section("Brush", brush_panel(doc)))
        .when(tool == Tool::Gradient, |d| {
            d.child(section(
                "Gradient",
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(gradient_editor("gradient", doc.gradient, doc.gradient_selected))
                    .children(doc.gradient_selected.get().filter(|i| *i < doc.gradient.with(Vec::len)).map(|i| {
                        let color = signal_for_stop(doc, i);
                        color_picker(SharedString::from(format!("stop-{i}")), color).no_alpha()
                    }))
                    .child(div().text_xs().text_color(t.muted).child("Drag on the canvas to apply. Click the bar to add a stop, double-click a stop to remove it.")),
            ))
        })
        .child(section("Layers", layers_panel(doc)))
        .child(section(
            "Curves",
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(curves("curve", doc.curve))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(button("apply-curves", "Apply to layer", Variant::Primary).on_click(|_, _, _| command::trigger("adjust.curves", Args::new())))
                        .child(button("reset-curves", "Reset", Variant::Ghost).on_click(move |_, _, _| doc.curve.set(vec![(0., 0.), (1., 1.)]))),
                ),
        ))
        .child(section("History", history_panel(doc)))
}

/// A signal mirroring one gradient stop's colour, for its colour picker.
fn signal_for_stop(doc: Doc, i: usize) -> Signal<Hsla> {
    let color = signal(doc.gradient.with_untracked(|s| s[i].color));
    effect(move || {
        let c = color.get();
        let differs =
            ripplet::reactive::untrack(|| doc.gradient.with(|s| s.get(i).is_some_and(|s| s.color != c)));
        if differs {
            ripplet::reactive::untrack(|| doc.gradient.update(|s| s[i].color = c));
        }
    });
    color
}

fn brush_panel(doc: Doc) -> impl IntoElement {
    let b = doc.brush;
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(number_field("brush-size", b.size).label("Size").range(1., 1000.).suffix("px"))
        .child(labelled("Hardness", slider("brush-hardness", b.hardness, 0.0..=1.0)))
        .child(labelled("Flow", slider("brush-flow", b.flow, 0.02..=1.0)))
        .child(labelled("Spacing", slider("brush-spacing", b.spacing, 0.05..=1.0)))
}

fn labelled(label: &'static str, control: impl IntoElement) -> impl IntoElement {
    let t = use_theme();
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(div().w(px(64.)).text_xs().text_color(t.muted).child(label))
        .child(div().flex_1().child(control))
}

fn layers_panel(doc: Doc) -> impl IntoElement {
    let t = use_theme();
    let layers = doc.layers.get();
    let active = doc.active.get();
    let current = layers.iter().find(|l| l.id == active).cloned();
    let rows = layers.iter().rev().map(|l| {
        let (id, on, visible, locked) = (l.id, l.id == active, l.visible, l.locked);
        let row = div()
            .id(("layer", id as usize))
            .debug_selector(move || format!("layer-{id}"))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .h(px(32.))
            .rounded_md()
            .cursor_pointer()
            .when(on, |d| d.bg(t.border))
            .hover(move |s| s.bg(t.border))
            .on_click(move |_, _, _| doc.active.set(id))
            .child(
                div()
                    .id(("eye", id as usize))
                    .w(px(18.))
                    .text_color(if visible { t.text } else { t.muted })
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        doc.history.transact(if visible { "Hide layer" } else { "Show layer" }, || {
                            doc.edit_layer(id, |l| l.visible = !visible)
                        });
                    })
                    .child(if visible { "◉" } else { "○" }),
            )
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child(l.name.clone()),
            )
            .when(l.blend != Blend::Normal, |d| {
                d.child(div().text_xs().text_color(t.muted).child(l.blend.label()))
            })
            .when(l.opacity < 1., |d| {
                d.child(div().text_xs().text_color(t.muted).child(format!("{:.0}%", l.opacity * 100.)))
            })
            .child(
                div()
                    .id(("lock", id as usize))
                    .w(px(18.))
                    .text_color(if locked { t.accent } else { t.muted })
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        doc.history.transact(if locked { "Unlock layer" } else { "Lock layer" }, || {
                            doc.edit_layer(id, |l| l.locked = !locked)
                        });
                    })
                    .child(if locked { "🔒" } else { "·" }),
            );
        context_menu(("layer-menu", id as usize), row, move || {
            let with_layer = |cmd: &'static str| move || command::trigger(cmd, Args::new().with("layer", id));
            vec![
                MenuItem::new("Duplicate", with_layer("layer.duplicate")),
                MenuItem::new("Merge down", with_layer("layer.merge-down")),
                MenuItem::separator(),
                MenuItem::new("Move up", with_layer("layer.raise")),
                MenuItem::new("Move down", with_layer("layer.lower")),
                MenuItem::separator(),
                MenuItem::new("Delete", with_layer("layer.delete")).danger(),
            ]
        })
    });
    let props = current.map(|l| layer_props(doc, l));
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .gap_1()
                .child(
                    button("layer-add", "+ New", Variant::Ghost)
                        .on_click(|_, _, _| command::trigger("layer.new", Args::new())),
                )
                .child(
                    button("layer-dup", "Duplicate", Variant::Ghost)
                        .on_click(|_, _, _| command::trigger("layer.duplicate", Args::new())),
                )
                .child(
                    button("layer-del", "Delete", Variant::Ghost)
                        .on_click(|_, _, _| command::trigger("layer.delete", Args::new())),
                ),
        )
        .children(rows)
        .children(props)
}

/// Opacity and blend mode of the active layer, each change undoable.
fn layer_props(doc: Doc, layer: Layer) -> Component {
    let id = layer.id;
    component(move || {
        let opacity = signal(layer.opacity);
        let blend = signal(layer.blend);
        // The controls edit local signals; changes flow into the layer as
        // undoable steps (one per drag), and outside changes flow back.
        effect(move || {
            let o = opacity.get();
            ripplet::reactive::untrack(|| {
                if doc.find(id).is_ok_and(|l| l.opacity != o) {
                    doc.history.transact_merging(format!("opacity-{id}"), "Layer opacity", || {
                        doc.edit_layer(id, |l| l.opacity = o)
                    });
                }
            });
        });
        effect(move || {
            let b = blend.get();
            ripplet::reactive::untrack(|| {
                if doc.find(id).is_ok_and(|l| l.blend != b) {
                    doc.history.transact("Blend mode", || doc.edit_layer(id, |l| l.blend = b));
                    doc.history.seal();
                }
            });
        });
        effect(move || {
            if let Some(l) = doc.layers.with(|ls| ls.iter().find(|l| l.id == id).cloned()) {
                ripplet::reactive::untrack(|| {
                    if opacity.get() != l.opacity {
                        opacity.set(l.opacity);
                    }
                    if blend.get() != l.blend {
                        blend.set(l.blend);
                    }
                });
            }
        });
        move |_, _| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .pt_2()
                .child(labelled(
                    "Opacity",
                    slider(SharedString::from(format!("opacity-{id}")), opacity, 0.0..=1.0),
                ))
                .child(labelled(
                    "Blend",
                    select(
                        ("blend", id as usize),
                        blend,
                        Blend::ALL.iter().map(|b| (*b, SharedString::from(b.label()))).collect(),
                    ),
                ))
        }
    })
    .key(("layer-props", id as usize))
}

fn history_panel(doc: Doc) -> impl IntoElement {
    let t = use_theme();
    let steps = doc.history.steps();
    let n = steps.len();
    let row = |i: usize, label: SharedString, last: bool| {
        div()
            .id(("step", i))
            .px_2()
            .py_1()
            .rounded_sm()
            .cursor_pointer()
            .when(last, |d| d.bg(t.border).text_color(t.text))
            .when(!last, |d| d.text_color(t.muted))
            .hover(move |s| s.bg(t.border))
            // Click a step to go back to just after it.
            .on_click(move |_, _, _| {
                while doc.history.steps().len() > i {
                    if !doc.history.undo() {
                        break;
                    }
                }
            })
            .child(label)
    };
    div()
        .flex()
        .flex_col()
        .max_h(px(220.))
        .child(row(0, "Open".into(), n == 0))
        .children(steps.into_iter().enumerate().map(|(i, label)| row(i + 1, label, i + 1 == n)))
        .when(doc.history.can_redo(), |d| {
            d.child(
                div()
                    .px_2()
                    .pt_1()
                    .text_xs()
                    .text_color(t.muted)
                    .child(format!("{} to redo", command::format_keys("mod-shift-z"))),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripplet::automation::handle_mcp;
    use ripplet::testing::{click, drag, mount_app, press};

    fn painted(doc: Doc, id: u64) -> usize {
        let (transparent, _, _) = doc.find(id).unwrap().raster.stats();
        (doc.width * doc.height) as usize - transparent
    }

    #[gpui::test]
    fn brushing_paints_the_active_layer_and_undo_restores_it(cx: &mut gpui::TestAppContext) {
        let doc = Doc::new(400, 300);
        let cx = mount_app(cx, move || app(doc));
        let before = doc.find(2).unwrap().raster.clone();
        drag(cx, "canvas", (0.3, 0.4), (0.7, 0.6), 12);
        assert!(painted(doc, 2) > 500, "the stroke painted pixels");
        assert_eq!(painted(doc, 1), 400 * 300, "the background is untouched");
        assert_eq!(doc.history.steps(), ["Brush stroke"], "one undo step per stroke");
        doc.history.undo();
        assert!(Rc::ptr_eq(&doc.find(2).unwrap().raster, &before), "undo restores the same pixels");

        // Tools switch by key; the eraser is a separate undo step.
        drag(cx, "canvas", (0.3, 0.5), (0.7, 0.5), 8);
        let after_paint = painted(doc, 2);
        press(cx, "e");
        assert_eq!(doc.tool.get_untracked(), Tool::Eraser);
        drag(cx, "canvas", (0.3, 0.5), (0.7, 0.5), 8);
        assert!(painted(doc, 2) < after_paint);
        assert_eq!(doc.history.steps().len(), 2);
    }

    #[gpui::test]
    fn locked_layers_refuse_paint_and_layers_reorder(cx: &mut gpui::TestAppContext) {
        let doc = Doc::new(300, 200);
        let cx = mount_app(cx, move || app(doc));
        doc.edit_layer(2, |l| l.locked = true);
        drag(cx, "canvas", (0.3, 0.4), (0.7, 0.6), 6);
        assert_eq!(painted(doc, 2), 0);
        // New layer goes above the active one and becomes active.
        click(cx, "layer-add");
        assert_eq!(doc.active.get_untracked(), 3);
        let order = || doc.layers.with_untracked(|ls| ls.iter().map(|l| l.id).collect::<Vec<_>>());
        assert_eq!(order(), [1, 2, 3]);
        command::run("layer.lower", Args::new()).unwrap();
        assert_eq!(order(), [1, 3, 2]);
        doc.history.undo();
        assert_eq!(order(), [1, 2, 3]);
    }

    #[gpui::test]
    fn agents_paint_over_mcp(cx: &mut gpui::TestAppContext) {
        let doc = Doc::new(200, 100);
        let _cx = mount_app(cx, move || app(doc));
        let call = |name: &str, args: command::Value| {
            let reply = handle_mcp(&command::json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": { "name": name, "arguments": args }
            }))
            .unwrap();
            let result = &reply["result"];
            assert_eq!(result["isError"], false, "{name}: {result}");
            result["content"][0]["text"].as_str().unwrap().to_owned()
        };
        let created = call("layer_new", command::json!({ "name": "Sun" }));
        assert_eq!(created, r#"{"id":3}"#);
        call("draw_ellipse", command::json!({ "cx": 100, "cy": 50, "rx": 20, "ry": 20, "color": "#ff0000" }));
        let stats = call("canvas_stats", command::json!({}));
        assert!(stats.contains("\"mean\":\"#ff0000"), "{stats}"); // antialiased edges lower the mean alpha
        call("layer_set", command::json!({ "blend": "multiply", "opacity": 0.5 }));
        let layer = doc.find(3).unwrap();
        assert_eq!((layer.blend, layer.opacity), (Blend::Multiply, 0.5));
        // Bad input is a tool error the agent can read, not a crash.
        let reply = handle_mcp(&command::json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": "layer_set", "arguments": { "blend": "sparkle" } }
        }))
        .unwrap();
        assert_eq!(reply["result"]["isError"], true);
        assert!(reply["result"]["content"][0]["text"].as_str().unwrap().contains("unknown blend mode"));
        call("edit_undo", command::json!({}));
        assert_eq!(doc.find(3).unwrap().blend, Blend::Normal);
    }
}
