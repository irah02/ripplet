//! The docked panels: Properties/Adjustments, Colour/Swatches,
//! Navigator/Histogram, Layers/History.

use std::rc::Rc;

use ripplet::gpui::{self, FontWeight, canvas, fill, point, size};
use ripplet::prelude::*;
use ripplet::ui::{Variant, button, icon_button};
use ripplet_prism::engine::Blend;
use ripplet_prism::filters::{Adjustment, histogram};

use crate::canvas::thumbnail;
use crate::doc::{Doc, Layer, Workspace, from_color};

pub fn muted_label(text: impl Into<SharedString>) -> Div {
    div().text_xs().text_color(use_theme().muted).child(text.into())
}

/// A panel group: a tab bar over the selected panel.
pub fn group<T: Clone + PartialEq + 'static>(
    id: &'static str,
    selected: Signal<T>,
    tabs: Vec<(T, &'static str)>,
    body: impl IntoElement,
) -> Div {
    let t = use_theme();
    div()
        .flex()
        .flex_col()
        .min_h_0()
        .bg(t.surface)
        .border_b_1()
        .border_color(t.border)
        .child(tab_bar(id, selected, tabs))
        .child(div().flex_1().min_h_0().child(body))
}

pub fn row_label(label: &'static str, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().w(px(76.)).flex_none().text_xs().text_color(use_theme().muted).child(label))
        .child(div().flex_1().min_w_0().child(control))
}

// ===========================================================================
// Properties
// ===========================================================================

/// The selected layer's properties: an adjustment layer's settings, or a
/// pixel layer's summary.
pub fn properties(ws: Workspace, doc: Doc) -> impl IntoElement {
    let t = use_theme();
    let layer = doc.active_layer();
    let body: AnyElement = match &layer {
        Some(l) if l.is_adjustment() => {
            adjustment_editor(doc, l.id, l.adjust.as_ref().unwrap().adjustment.clone()).into_any_element()
        }
        Some(l) => {
            let (w, h) = doc.size.get();
            let (transparent, _, mean) = l.raster.stats();
            let painted = (w as usize * h as usize).saturating_sub(transparent);
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().flex().items_center().gap_2().child(icon(Icon::Image)).child(div().font_weight(FontWeight::MEDIUM).child(l.name.clone())))
                .child(row_label("Kind", div().text_sm().child("Pixel layer")))
                .child(row_label("Size", div().text_sm().child(format!("{w} × {h} px"))))
                .child(row_label("Painted", div().text_sm().child(format!("{:.1}% of pixels", painted as f32 * 100. / (w * h).max(1) as f32))))
                .child(row_label(
                    "Mean colour",
                    div().flex().items_center().gap_2().child(div().size(px(14.)).rounded_sm().bg(from_color(mean))).child(div().text_sm().child(crate::doc::color_hex(mean))),
                ))
                .child(muted_label("Add an adjustment layer from the Adjustments tab to change colours without touching pixels."))
                .into_any_element()
        }
        None => muted_label("No layer selected").into_any_element(),
    };
    let _ = ws;
    div().p_3().flex().flex_col().gap_2().text_color(t.text).child(body)
}

/// Editors for an adjustment layer's settings. Each control edits a local
/// signal; changes become the layer's new settings, one undo step per
/// control while you keep adjusting it.
fn adjustment_editor(doc: Doc, id: u64, adjustment: Adjustment) -> Component {
    let kind = adjustment.label();
    component(move || {
        let f = |v: f32| signal(v);
        let current = adjustment.clone();
        // Local copies of every field (only the ones of this kind are used).
        let (a, b, c, d, e) = match &current {
            Adjustment::Levels { in_black, in_white, gamma, out_black, out_white } => (
                f(*in_black as f32),
                f(*in_white as f32),
                f(*gamma),
                f(*out_black as f32),
                f(*out_white as f32),
            ),
            Adjustment::HueSaturation { hue, saturation, lightness } => {
                (f(*hue), f(*saturation), f(*lightness), f(0.), f(0.))
            }
            Adjustment::BrightnessContrast { brightness, contrast } => {
                (f(*brightness), f(*contrast), f(0.), f(0.), f(0.))
            }
            Adjustment::Vibrance { vibrance, saturation } => {
                (f(*vibrance), f(*saturation), f(0.), f(0.), f(0.))
            }
            Adjustment::Posterize { levels } => (f(*levels as f32), f(0.), f(0.), f(0.), f(0.)),
            Adjustment::Threshold { level } => (f(*level as f32), f(0.), f(0.), f(0.), f(0.)),
            _ => (f(0.), f(0.), f(0.), f(0.), f(0.)),
        };
        let curve = signal(match &current {
            Adjustment::Curves { points } => points.clone(),
            _ => vec![(0., 0.), (1., 1.)],
        });
        let balance = signal(match &current {
            Adjustment::ColorBalance { shadows, midtones, highlights } => [*shadows, *midtones, *highlights],
            _ => [[0.; 3]; 3],
        });
        let shades: [[Signal<f32>; 3]; 3] =
            std::array::from_fn(|i| std::array::from_fn(|j| signal(balance.get_untracked()[i][j])));
        let build = move || -> Adjustment {
            let u = |s: Signal<f32>| s.get().round().clamp(0., 255.) as u8;
            match &current {
                Adjustment::Curves { .. } => Adjustment::Curves { points: curve.get() },
                Adjustment::Levels { .. } => Adjustment::Levels {
                    in_black: u(a),
                    in_white: u(b).max(u(a).saturating_add(1)),
                    gamma: c.get().clamp(0.1, 9.99),
                    out_black: u(d),
                    out_white: u(e),
                },
                Adjustment::HueSaturation { .. } => {
                    Adjustment::HueSaturation { hue: a.get(), saturation: b.get(), lightness: c.get() }
                }
                Adjustment::BrightnessContrast { .. } => {
                    Adjustment::BrightnessContrast { brightness: a.get(), contrast: b.get() }
                }
                Adjustment::Vibrance { .. } => {
                    Adjustment::Vibrance { vibrance: a.get(), saturation: b.get() }
                }
                Adjustment::Posterize { .. } => Adjustment::Posterize { levels: u(a).max(2) },
                Adjustment::Threshold { .. } => Adjustment::Threshold { level: u(a) },
                Adjustment::ColorBalance { .. } => {
                    let v = |i: usize| [shades[i][0].get(), shades[i][1].get(), shades[i][2].get()];
                    Adjustment::ColorBalance { shadows: v(0), midtones: v(1), highlights: v(2) }
                }
                other => other.clone(),
            }
        };
        effect(move || {
            let next = build();
            untrack(|| {
                let same =
                    doc.find(id).ok().and_then(|l| l.adjust.map(|a| a.adjustment == next)).unwrap_or(true);
                if !same {
                    doc.history.transact_merging(format!("adjust-{id}"), format!("Edit {kind}"), || {
                        doc.set_adjustment(id, next)
                    });
                }
            });
        });
        move |_, _| {
            let sliders = |rows: Vec<(&'static str, Signal<f32>, std::ops::RangeInclusive<f32>, f32)>| {
                div().flex().flex_col().gap_3().children(rows.into_iter().map(|(label, s, range, step)| {
                    let shown = s.get();
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().flex().justify_between().child(muted_label(label)).child(
                            div().text_xs().child(if step >= 1. {
                                format!("{shown:.0}")
                            } else {
                                format!("{shown:.2}")
                            }),
                        ))
                        .child(slider(SharedString::from(format!("adj-{id}-{label}")), s, range).step(step))
                }))
            };
            let editor: AnyElement = match &adjustment {
                Adjustment::Curves { .. } => div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(curves(SharedString::from(format!("adj-curve-{id}")), curve))
                    .child(muted_label(
                        "Drag points; click the line to add one; drag a point out to remove it.",
                    ))
                    .into_any_element(),
                Adjustment::Levels { .. } => sliders(vec![
                    ("Input black", a, 0.0..=254.0, 1.),
                    ("Input white", b, 1.0..=255.0, 1.),
                    ("Gamma", c, 0.1..=4.0, 0.01),
                    ("Output black", d, 0.0..=255.0, 1.),
                    ("Output white", e, 0.0..=255.0, 1.),
                ])
                .into_any_element(),
                Adjustment::HueSaturation { .. } => sliders(vec![
                    ("Hue", a, -180.0..=180.0, 1.),
                    ("Saturation", b, -1.0..=1.0, 0.01),
                    ("Lightness", c, -1.0..=1.0, 0.01),
                ])
                .into_any_element(),
                Adjustment::BrightnessContrast { .. } => {
                    sliders(vec![("Brightness", a, -1.0..=1.0, 0.01), ("Contrast", b, -1.0..=1.0, 0.01)])
                        .into_any_element()
                }
                Adjustment::Vibrance { .. } => {
                    sliders(vec![("Vibrance", a, -1.0..=1.0, 0.01), ("Saturation", b, -1.0..=1.0, 0.01)])
                        .into_any_element()
                }
                Adjustment::Posterize { .. } => {
                    sliders(vec![("Levels", a, 2.0..=32.0, 1.)]).into_any_element()
                }
                Adjustment::Threshold { .. } => {
                    sliders(vec![("Level", a, 0.0..=255.0, 1.)]).into_any_element()
                }
                Adjustment::ColorBalance { .. } => div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(["Shadows", "Midtones", "Highlights"].into_iter().enumerate().map(
                        |(i, tone)| {
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(div().text_xs().font_weight(FontWeight::MEDIUM).child(tone))
                                .children(
                                    [("Cyan – Red", 0), ("Magenta – Green", 1), ("Yellow – Blue", 2)]
                                        .into_iter()
                                        .map(|(label, j)| {
                                            row_label(
                                                label,
                                                slider(
                                                    SharedString::from(format!("adj-{id}-cb-{i}-{j}")),
                                                    shades[i][j],
                                                    -1.0..=1.0,
                                                )
                                                .step(0.01),
                                            )
                                        }),
                                )
                        },
                    ))
                    .into_any_element(),
                _ => muted_label("This adjustment has no settings.").into_any_element(),
            };
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(icon(Icon::SlidersHorizontal))
                        .child(div().font_weight(FontWeight::MEDIUM).child(kind)),
                )
                .child(editor)
                .child(
                    button(
                        SharedString::from(format!("adj-reset-{id}")),
                        "Reset to defaults",
                        Variant::Ghost,
                    )
                    .on_click(move |_, _, _| {
                        if let Some(default) = Adjustment::defaults().into_iter().find(|x| x.label() == kind)
                        {
                            doc.history.transact(format!("Reset {kind}"), || doc.set_adjustment(id, default));
                        }
                    }),
                )
        }
    })
    .key(("adjust-editor", id as usize))
}

/// Buttons that add an adjustment layer.
pub fn adjustments(doc: Doc) -> impl IntoElement {
    let t = use_theme();
    let icon_for = |a: &Adjustment| match a {
        Adjustment::Curves { .. } => Icon::Spline,
        Adjustment::Levels { .. } => Icon::SlidersVertical,
        Adjustment::HueSaturation { .. } => Icon::Palette,
        Adjustment::BrightnessContrast { .. } => Icon::SunMoon,
        Adjustment::Vibrance { .. } => Icon::Sparkles,
        Adjustment::BlackWhite => Icon::Contrast,
        Adjustment::Invert => Icon::RefreshCw,
        Adjustment::Posterize { .. } => Icon::Grid2x2,
        Adjustment::Threshold { .. } => Icon::Square,
        Adjustment::ColorBalance { .. } => Icon::SwatchBook,
        #[allow(unreachable_patterns)]
        _ => Icon::SlidersHorizontal,
    };
    div()
        .p_3()
        .flex()
        .flex_col()
        .gap_2()
        .child(muted_label("Add an adjustment layer (non-destructive)"))
        .child(div().flex().flex_wrap().gap_1().children(Adjustment::defaults().into_iter().enumerate().map(
            move |(i, a)| {
                let label = a.label();
                div()
                    .id(("add-adj", i))
                    .debug_selector(move || format!("add-adjustment-{i}"))
                    .w(px(122.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .text_sm()
                    .hover(move |s| s.bg(t.border))
                    .on_click(move |_, _, _| {
                        let a = a.clone();
                        doc.history.transact(format!("New {label} layer"), || doc.add_adjustment(a));
                    })
                    .child(div().text_color(t.muted).child(icon(icon_for(&Adjustment::defaults()[i]))))
                    .child(div().truncate().child(label))
            },
        )))
}

// ===========================================================================
// Colour and swatches
// ===========================================================================

pub fn color_panel(ws: Workspace) -> impl IntoElement {
    div().p_3().child(color_picker("color", ws.color))
}

const SWATCHES: &[&str] = &[
    "#000000", "#404040", "#808080", "#c0c0c0", "#ffffff", "#ff3b30", "#ff9500", "#ffcc00", "#34c759",
    "#00c7be", "#30b0c7", "#32ade6", "#007aff", "#5856d6", "#af52de", "#ff2d55", "#a2845e", "#1b1f4b",
    "#7a3e7a", "#f08a4b", "#ffd27a", "#2b1d3a", "#3a2346", "#e8d5b7", "#264653", "#2a9d8f", "#e9c46a",
    "#f4a261", "#e76f51", "#8ecae6",
];

pub fn swatches(ws: Workspace) -> impl IntoElement {
    let t = use_theme();
    div()
        .p_3()
        .flex()
        .flex_col()
        .gap_2()
        .child(div().flex().flex_wrap().gap_1().children(SWATCHES.iter().enumerate().map(move |(i, hex)| {
            let c = ripplet::widgets::parse_hex(hex).expect("valid swatch");
            div()
                .id(("swatch", i))
                .size(px(22.))
                .rounded_sm()
                .border_1()
                .border_color(t.border)
                .bg(c)
                .cursor_pointer()
                .tooltip(tooltip(*hex))
                .hover(|s| s.border_color(hsla(0., 0., 1., 0.8)))
                .on_click(
                    move |e, _, _| {
                        if e.modifiers().alt { ws.secondary.set(c) } else { ws.color.set(c) }
                    },
                )
        })))
        .child(muted_label("Click: foreground · Alt+click: background"))
}

// ===========================================================================
// Navigator and histogram
// ===========================================================================

pub fn navigator(doc: Doc) -> impl IntoElement {
    let t = use_theme();
    let layers = doc.layers.get();
    let preview = doc.preview.get();
    let (w, h) = doc.size.get();
    let zoom = doc.zoom.get();
    let (pan_x, pan_y) = doc.pan.get();
    let (vw, vh) = doc.viewport.get();
    // The visible part of the image, in fractions.
    let view = (
        -pan_x / (w as f32 * zoom),
        -pan_y / (h as f32 * zoom),
        vw / (w as f32 * zoom),
        vh / (h as f32 * zoom),
    );
    let box_w = 248.;
    let box_h = box_w * h as f32 / w.max(1) as f32;
    div()
        .p_3()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            drag_area("navigator", move |e, _, _| {
                if matches!(e.phase, DragPhase::Start | DragPhase::Move) {
                    let (fx, fy) = e.fraction();
                    let (w, h) = doc.dims();
                    doc.center_on(fx * w as f32, fy * h as f32);
                }
            })
            .w(px(box_w))
            .h(px(box_h.min(200.)))
            .bg(t.background)
            .cursor_pointer()
            .child(thumbnail(layers, preview, 250., None).size_full())
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        let (x, y, fw, fh) = view;
                        let bw = f32::from(bounds.size.width);
                        let bh = f32::from(bounds.size.height);
                        let (x0, y0) = ((x * bw).clamp(0., bw), (y * bh).clamp(0., bh));
                        let (x1, y1) = (((x + fw) * bw).clamp(0., bw), ((y + fh) * bh).clamp(0., bh));
                        let o = bounds.origin;
                        let red = hsla(0., 0.85, 0.55, 1.);
                        for (qx, qy, qw, qh) in [
                            (x0, y0, x1 - x0, 1.5),
                            (x0, y1 - 1.5, x1 - x0, 1.5),
                            (x0, y0, 1.5, y1 - y0),
                            (x1 - 1.5, y0, 1.5, y1 - y0),
                        ] {
                            window.paint_quad(fill(
                                gpui::Bounds::new(
                                    point(o.x + px(qx), o.y + px(qy)),
                                    size(px(qw.max(0.)), px(qh.max(0.))),
                                ),
                                red,
                            ));
                        }
                    },
                )
                .absolute()
                .size_full(),
            ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    icon_button("nav-out", Icon::ZoomOut, "Zoom out", false)
                        .on_click(move |_, _, _| doc.zoom_center(0.8)),
                )
                .child(div().flex_1().child(slider("nav-zoom", zoom_signal(doc), -4.6..=3.4)))
                .child(
                    icon_button("nav-in", Icon::ZoomIn, "Zoom in", false)
                        .on_click(move |_, _, _| doc.zoom_center(1.25)),
                )
                .child(div().w(px(44.)).text_xs().text_color(t.muted).child(format!("{:.0}%", zoom * 100.))),
        )
}

/// The zoom as a log-scale signal for a slider, synced both ways.
fn zoom_signal(doc: Doc) -> Signal<f32> {
    thread_local! {
        static ZOOMS: std::cell::RefCell<std::collections::HashMap<u64, Signal<f32>>> = Default::default();
    }
    ZOOMS.with(|z| {
        *z.borrow_mut().entry(doc.id).or_insert_with(|| {
            let (root, s) = ripplet::reactive::Root::new(|| {
                let s = signal(doc.zoom.get_untracked().ln());
                effect(move || {
                    let target = s.get();
                    untrack(|| {
                        if (doc.zoom.get().ln() - target).abs() > 1e-3 {
                            doc.zoom_to(target.exp());
                        }
                    });
                });
                effect(move || {
                    let z = doc.zoom.get().ln();
                    untrack(|| {
                        if (s.get() - z).abs() > 1e-3 {
                            s.set(z);
                        }
                    });
                });
                s
            });
            std::mem::forget(root);
            s
        })
    })
}

pub fn histogram_panel(doc: Doc) -> Component {
    component(move || {
        let channel = signal(0usize);
        // Recomputed when the image changes, not on every render.
        let data = memo(move |_| {
            doc.layers.with(|_| ());
            Rc::new(histogram(&untrack(|| doc.flattened())))
        });
        move |_, _| {
            let t = use_theme();
            let hist = data.get();
            let ch = channel.get();
            let bins: [u32; 256] = match ch {
                1 => hist.r,
                2 => hist.g,
                3 => hist.b,
                _ => hist.luma,
            };
            let color = match ch {
                1 => hsla(0., 0.8, 0.6, 0.85),
                2 => hsla(0.33, 0.7, 0.5, 0.85),
                3 => hsla(0.6, 0.8, 0.6, 0.85),
                _ => hsla(0., 0., 0.8, 0.85),
            };
            let max = bins.iter().copied().max().unwrap_or(1).max(1) as f32;
            let stat = |label: &'static str, value: String| {
                div().flex().justify_between().child(muted_label(label)).child(div().text_xs().child(value))
            };
            div()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(row_label(
                    "Channel",
                    select(
                        "hist-channel",
                        channel,
                        vec![
                            (0, "Luminosity".into()),
                            (1, "Red".into()),
                            (2, "Green".into()),
                            (3, "Blue".into()),
                        ],
                    ),
                ))
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| {
                            let o = bounds.origin;
                            let bw = f32::from(bounds.size.width) / 256.;
                            let bh = f32::from(bounds.size.height);
                            for (i, n) in bins.iter().enumerate() {
                                let hgt = (*n as f32 / max).sqrt() * bh;
                                window.paint_quad(fill(
                                    gpui::Bounds::new(
                                        point(o.x + px(i as f32 * bw), o.y + px(bh - hgt)),
                                        size(px(bw.max(1.)), px(hgt)),
                                    ),
                                    color,
                                ));
                            }
                        },
                    )
                    .w_full()
                    .h(px(96.))
                    .bg(t.background),
                )
                .child(stat("Mean", format!("{:.2}", hist.mean(&bins))))
                .child(stat("Std dev", format!("{:.2}", hist.std_dev(&bins))))
                .child(stat("Median", format!("{}", hist.median(&bins))))
                .child(stat("Pixels", format!("{}", hist.pixels)))
        }
    })
    .key(("histogram", doc.id as usize))
}

// ===========================================================================
// Layers
// ===========================================================================

pub fn layers_panel(ws: Workspace, doc: Doc) -> Component {
    component(move || {
        let renaming = signal(None::<u64>);
        let name = signal(String::new());
        let adj_menu = signal(false);
        let drag_from = signal(None::<(u64, usize)>);
        move |_, _| {
            let t = use_theme();
            let layers = doc.layers.get();
            let preview = doc.preview.get();
            let active = doc.active.get();
            let current = layers.iter().find(|l| l.id == active).cloned();
            let n = layers.len();
            let rows = layers.iter().enumerate().rev().map(|(index, l)| {
                layer_row(
                    ws,
                    doc,
                    l.clone(),
                    index,
                    n,
                    &layers,
                    preview.clone(),
                    l.id == active,
                    renaming,
                    name,
                    drag_from,
                )
            });
            let header = current.map(|l| layer_header(doc, l));
            div()
                .flex()
                .flex_col()
                .size_full()
                .children(header)
                .child(div().id("layer-rows").flex_1().min_h_0().overflow_y_scroll().px_1().children(rows))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap_1()
                        .px_2()
                        .py_1()
                        .border_t_1()
                        .border_color(t.border)
                        .child(menu(
                            "adj-menu",
                            adj_menu,
                            icon_button(
                                "layer-adjust",
                                Icon::SlidersHorizontal,
                                "New adjustment layer",
                                false,
                            )
                            .on_click(move |_, _, _| adj_menu.update(|o| *o = !*o)),
                            move || {
                                Adjustment::defaults()
                                    .into_iter()
                                    .map(|a| {
                                        let label = a.label();
                                        MenuItem::new(label, move || {
                                            let a = a.clone();
                                            doc.history.transact(format!("New {label} layer"), || {
                                                doc.add_adjustment(a)
                                            });
                                        })
                                    })
                                    .collect()
                            },
                        ))
                        .child(
                            icon_button("layer-add", Icon::Plus, "New layer", false)
                                .on_click(|_, _, _| command::trigger("layer.new", Args::new())),
                        )
                        .child(
                            icon_button("layer-dup", Icon::Copy, "Duplicate layer", false)
                                .on_click(|_, _, _| command::trigger("layer.duplicate", Args::new())),
                        )
                        .child(
                            icon_button("layer-merge", Icon::ArrowDown, "Merge down", false)
                                .on_click(|_, _, _| command::trigger("layer.merge-down", Args::new())),
                        )
                        .child(
                            icon_button("layer-del", Icon::Trash2, "Delete layer", false)
                                .on_click(|_, _, _| command::trigger("layer.delete", Args::new())),
                        ),
                )
        }
    })
    .key(("layers", doc.id as usize))
}

/// Blend mode, opacity and lock of the active layer.
fn layer_header(doc: Doc, layer: Layer) -> Component {
    let id = layer.id;
    component(move || {
        let opacity = signal((layer.opacity * 100.).round());
        let blend = signal(layer.blend);
        effect(move || {
            let o = (opacity.get() / 100.).clamp(0., 1.);
            untrack(|| {
                if doc.find(id).is_ok_and(|l| (l.opacity - o).abs() > 1e-4) {
                    doc.history.transact_merging(format!("opacity-{id}"), "Layer opacity", || {
                        doc.edit_layer(id, |l| l.opacity = o)
                    });
                }
            });
        });
        effect(move || {
            let b = blend.get();
            untrack(|| {
                if doc.find(id).is_ok_and(|l| l.blend != b) {
                    doc.history.transact("Blend mode", || doc.edit_layer(id, |l| l.blend = b));
                }
            });
        });
        // Outside changes (undo, agents) flow back into the controls.
        effect(move || {
            if let Some(l) = doc.layers.with(|ls| ls.iter().find(|l| l.id == id).cloned()) {
                untrack(|| {
                    let o = (l.opacity * 100.).round();
                    if (opacity.get() / 100. - l.opacity).abs() > 0.006 {
                        opacity.set(o);
                    }
                    if blend.get() != l.blend {
                        blend.set(l.blend);
                    }
                });
            }
        });
        move |_, _| {
            let t = use_theme();
            let locked = doc.layers.with(|ls| ls.iter().find(|l| l.id == id).is_some_and(|l| l.locked));
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
                .border_b_1()
                .border_color(t.border)
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(div().flex_1().child(select(
                            ("blend", id as usize),
                            blend,
                            Blend::ALL.iter().map(|b| (*b, SharedString::from(b.label()))).collect(),
                        )))
                        .child(
                            div().w(px(132.)).child(
                                number_field(SharedString::from(format!("opacity-{id}")), opacity)
                                    .label("Opacity")
                                    .range(0., 100.)
                                    .suffix("%"),
                            ),
                        ),
                )
                .child(
                    div().flex().items_center().gap_2().child(muted_label("Lock")).child(
                        icon_button(
                            SharedString::from(format!("lock-{id}")),
                            if locked { Icon::Lock } else { Icon::LockOpen },
                            if locked { "Unlock layer" } else { "Lock layer" },
                            locked,
                        )
                        .on_click(move |_, _, _| {
                            doc.history.transact(if locked { "Unlock layer" } else { "Lock layer" }, || {
                                doc.edit_layer(id, |l| l.locked = !locked)
                            });
                        }),
                    ),
                )
        }
    })
    .key(("layer-header", id as usize))
}

#[allow(clippy::too_many_arguments)]
fn layer_row(
    ws: Workspace,
    doc: Doc,
    l: Layer,
    index: usize,
    count: usize,
    all: &[Layer],
    preview: Option<(u64, Rc<ripplet_prism::engine::Raster>)>,
    on: bool,
    renaming: Signal<Option<u64>>,
    name: Signal<String>,
    drag_from: Signal<Option<(u64, usize)>>,
) -> impl IntoElement {
    let t = use_theme();
    let id = l.id;
    let (visible, locked) = (l.visible, l.locked);
    let is_adj = l.is_adjustment();
    let kind = l.kind();
    let row_h = 44.;
    let picture: AnyElement = if is_adj {
        div()
            .size(px(34.))
            .flex_none()
            .rounded_md()
            .border_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .justify_center()
            .text_color(t.muted)
            .child(icon(Icon::SlidersHorizontal))
            .into_any_element()
    } else {
        div()
            .w(px(40.))
            .h(px(32.))
            .flex_none()
            .border_1()
            .border_color(if on { t.accent } else { t.border })
            .child(thumbnail(all.to_vec(), preview, 40., Some(id)).size_full())
            .into_any_element()
    };
    let title: AnyElement = if renaming.get() == Some(id) {
        div()
            .flex_1()
            .child(text_input(name).autofocus().on_submit(move |text| {
                let text = text.trim().to_string();
                if !text.is_empty() {
                    doc.history.transact("Rename layer", || doc.edit_layer(id, |l| l.name = text));
                }
                renaming.set(None);
            }))
            .into_any_element()
    } else {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .truncate()
                    .text_sm()
                    .when(on, |d| d.font_weight(FontWeight::MEDIUM))
                    .child(l.name.clone()),
            )
            .child(div().text_xs().text_color(t.muted).child(kind))
            .into_any_element()
    };
    let layer_name = l.name.clone();
    let row = drag_area(SharedString::from(format!("layer-{id}")), move |e, _, _| match e.phase {
        DragPhase::Start => {
            doc.active.set(id);
            drag_from.set(Some((id, index)));
            if e.click_count >= 2 {
                name.set(layer_name.clone());
                renaming.set(Some(id));
            }
        }
        DragPhase::Move => {
            // Rows are shown top-first: dragging down lowers the layer.
            if let Some((_, from)) = drag_from.get_untracked() {
                let steps = (f32::from(e.total().y) / row_h).round() as isize;
                let to = (from as isize - steps).clamp(0, count as isize - 1) as usize;
                let at = doc.layers.with_untracked(|ls| ls.iter().position(|l| l.id == id));
                if at != Some(to) {
                    doc.history.transact_merging(format!("reorder-{id}-{from}"), "Reorder layers", || {
                        doc.reorder(id, to)
                    });
                }
            }
        }
        DragPhase::End => {
            drag_from.set(None);
            doc.history.seal();
        }
        _ => {}
    })
    .flex()
    .items_center()
    .gap_2()
    .px_1()
    .h(px(row_h))
    .rounded_md()
    .when(on, |d| d.bg(t.accent.opacity(0.18)))
    .when(!on, |d| d.hover(move |s| s.bg(t.border.opacity(0.6))))
    .child(
        icon_button(
            SharedString::from(format!("eye-{id}")),
            if visible { Icon::Eye } else { Icon::EyeOff },
            if visible { "Hide layer" } else { "Show layer" },
            false,
        )
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            doc.history.transact(if visible { "Hide layer" } else { "Show layer" }, || {
                doc.edit_layer(id, |l| l.visible = !visible)
            });
        }),
    )
    .child(picture)
    .child(title)
    .when(locked, |d| d.child(div().text_color(t.muted).pr_1().child(icon(Icon::Lock).size(px(13.)))));
    let _ = ws;
    context_menu(("layer-menu", id as usize), row, move || {
        let with_layer = |cmd: &'static str| move || command::trigger(cmd, Args::new().with("layer", id));
        vec![
            MenuItem::new("Rename…", move || {
                name.set(doc.find(id).map(|l| l.name).unwrap_or_default());
                renaming.set(Some(id));
            }),
            MenuItem::new("Duplicate", with_layer("layer.duplicate")),
            MenuItem::new("Merge down", with_layer("layer.merge-down")),
            MenuItem::separator(),
            MenuItem::new("Move up", with_layer("layer.raise")),
            MenuItem::new("Move down", with_layer("layer.lower")),
            MenuItem::separator(),
            MenuItem::new("Delete", with_layer("layer.delete")).danger(),
        ]
    })
}

// ===========================================================================
// History
// ===========================================================================

pub fn history_panel(doc: Doc) -> impl IntoElement {
    let t = use_theme();
    let steps = doc.history.steps();
    let n = steps.len();
    let row = |i: usize, label: SharedString, last: bool, icon_kind: Icon| {
        div()
            .id(("step", i))
            .debug_selector(move || format!("history-{i}"))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .h(px(28.))
            .rounded_md()
            .cursor_pointer()
            .text_sm()
            .when(last, |d| d.bg(t.accent.opacity(0.18)).text_color(t.text))
            .when(!last, |d| d.text_color(t.muted))
            .hover(move |s| s.bg(t.border.opacity(0.6)))
            // Click a step to go back to just after it.
            .on_click(move |_, _, _| {
                while doc.history.steps().len() > i {
                    if !doc.history.undo() {
                        break;
                    }
                }
            })
            .child(icon(icon_kind).size(px(14.)))
            .child(label)
    };
    let icon_for = |label: &str| {
        let l = label.to_lowercase();
        if l.contains("brush") {
            Icon::Brush
        } else if l.contains("erase") {
            Icon::Eraser
        } else if l.contains("marquee") || l.contains("select") || l.contains("lasso") {
            Icon::SquareDashed
        } else if l.contains("layer") {
            Icon::Layers
        } else if l.contains("fill") || l.contains("bucket") {
            Icon::PaintBucket
        } else if l.contains("gradient") {
            Icon::Blend
        } else if l.contains("move") {
            Icon::Move
        } else if l.contains("crop") {
            Icon::Crop
        } else {
            Icon::History
        }
    };
    div()
        .id("history-rows")
        .size_full()
        .overflow_y_scroll()
        .p_1()
        .child(row(0, "Open".into(), n == 0, Icon::FileImage))
        .children(steps.into_iter().enumerate().map(|(i, label)| {
            let ic = icon_for(&label);
            row(i + 1, label, i + 1 == n, ic)
        }))
        .when(doc.history.can_redo(), |d| {
            d.child(
                div()
                    .px_2()
                    .pt_1()
                    .child(muted_label(format!("{} to redo", command::format_keys("mod-shift-z")))),
            )
        })
}
