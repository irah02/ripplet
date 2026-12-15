//! The Properties panel: a pixel layer's summary, or an adjustment layer's
//! settings with the image's histogram behind curves and levels.

use std::rc::Rc;

use ripplet::gpui::{self, FontWeight, canvas, fill, point, size};
use ripplet::prelude::*;
use ripplet_prism::engine::{Raster, flatten};
use ripplet_prism::filters::{Adjustment, Histogram, auto_levels, histogram};

use crate::doc::{Doc, color_hex, from_color};
use crate::panels::{muted_label, row_label};

pub fn properties(doc: Doc) -> impl IntoElement {
    let t = use_theme();
    let body: AnyElement = match doc.active_layer() {
        Some(l) if l.is_adjustment() => {
            adjustment_editor(doc, l.id, l.adjust.as_ref().expect("adjustment").adjustment.clone())
                .into_any_element()
        }
        Some(l) => {
            let (w, h) = doc.size.get();
            let (transparent, _, mean) = l.raster.stats();
            let painted = (w as usize * h as usize).saturating_sub(transparent);
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(header(Icon::Image, l.name.clone()))
                .child(row_label("Kind", div().child("Pixel layer")))
                .child(row_label("Size", div().child(format!("{w} × {h} px"))))
                .child(row_label(
                    "Painted",
                    div().child(format!("{:.1}% of pixels", painted as f32 * 100. / (w * h).max(1) as f32)),
                ))
                .child(row_label(
                    "Mean colour",
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().size(px(12.)).rounded_sm().bg(from_color(mean)))
                        .child(color_hex(mean)),
                ))
                .child(div().pt_1().child(muted_label(
                    "Add an adjustment layer from the Adjustments tab to change colours without touching pixels.",
                )))
                .into_any_element()
        }
        None => muted_label("No layer selected").into_any_element(),
    };
    div().p_3().flex().flex_col().gap_2().text_color(t.text).child(body)
}

pub fn header(ic: Icon, title: impl Into<SharedString>) -> Div {
    let t = use_theme();
    div()
        .flex()
        .items_center()
        .gap_2()
        .pb_2()
        .border_b_1()
        .border_color(t.border)
        .child(div().text_color(t.muted).child(icon(ic)))
        .child(div().font_weight(FontWeight::MEDIUM).child(title.into()))
}

/// Everything under layer `id`, flattened: what its adjustment sees.
fn below(doc: Doc, id: u64) -> Raster {
    doc.layers.with_untracked(|ls| {
        let i = ls.iter().position(|l| l.id == id).unwrap_or(ls.len());
        let views: Vec<_> = ls[..i].iter().map(|l| l.view(None)).collect();
        flatten(&views)
    })
}

/// The histogram of what's under layer `id`, recomputed only when those
/// layers change (not when this layer's own settings do).
fn histogram_below(doc: Doc, id: u64) -> Memo<Rc<Histogram>> {
    let key = derived(move || {
        doc.layers.with(|ls| {
            let i = ls.iter().position(|l| l.id == id).unwrap_or(ls.len());
            ls[..i]
                .iter()
                .map(|l| {
                    let adjust = l.adjust.as_ref().map_or(0, |a| Rc::as_ptr(a) as usize);
                    (Rc::as_ptr(&l.raster) as usize, adjust, l.opacity.to_bits(), l.visible, l.blend)
                })
                .collect::<Vec<_>>()
        })
    });
    derived(move || {
        key.with(|_| ());
        Rc::new(histogram(&untrack(|| below(doc, id))))
    })
}

/// Editors for an adjustment layer. Each control edits a local signal; the
/// changes become the layer's settings, one undo step per control while
/// you keep adjusting it.
fn adjustment_editor(doc: Doc, id: u64, adjustment: Adjustment) -> Component {
    let kind = adjustment.label();
    component(move || {
        let f = |v: f32| signal(v);
        let current = adjustment.clone();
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
        let balance = match &current {
            Adjustment::ColorBalance { shadows, midtones, highlights } => [*shadows, *midtones, *highlights],
            _ => [[0.; 3]; 3],
        };
        let shades: [[Signal<f32>; 3]; 3] =
            std::array::from_fn(|i| std::array::from_fn(|j| signal(balance[i][j])));
        let build = move || -> Adjustment {
            let u = |s: Signal<f32>| s.get().round().clamp(0., 255.) as u8;
            match &current {
                Adjustment::Curves { .. } => Adjustment::Curves { points: curve.get() },
                Adjustment::Levels { .. } => Adjustment::Levels {
                    in_black: u(a),
                    in_white: u(b).max(u(a).saturating_add(2)),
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
        // "Adjustment visible" follows the layer (undo included).
        let visible = signal(doc.find(id).is_ok_and(|l| l.visible));
        effect(move || {
            let on = doc.layers.with(|ls| ls.iter().find(|l| l.id == id).is_some_and(|l| l.visible));
            untrack(|| {
                if visible.get() != on {
                    visible.set(on);
                }
            });
        });
        effect(move || {
            let on = visible.get();
            untrack(|| {
                if doc.find(id).is_ok_and(|l| l.visible != on) {
                    doc.history.transact(if on { "Show layer" } else { "Hide layer" }, || {
                        doc.edit_layer(id, |l| l.visible = on)
                    });
                }
            });
        });
        let hist = histogram_below(doc, id);
        move |_, _| {
            let t = use_theme();
            let editor: AnyElement = match &adjustment {
                Adjustment::Curves { .. } => div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        curves(SharedString::from(format!("adj-curve-{id}")), curve)
                            .histogram(move || hist.get().luma.to_vec())
                            .size(256.),
                    )
                    .child(muted_label(
                        "Click the curve to add a point; drag a point off the graph to remove it.",
                    ))
                    .into_any_element(),
                Adjustment::Levels { .. } => {
                    levels_editor(doc, id, hist, [a, c, b], [d, e]).into_any_element()
                }
                Adjustment::HueSaturation { .. } => sliders(
                    id,
                    vec![
                        ("Hue", a, -180.0..=180.0, 1.),
                        ("Saturation", b, -1.0..=1.0, 0.01),
                        ("Lightness", c, -1.0..=1.0, 0.01),
                    ],
                )
                .into_any_element(),
                Adjustment::BrightnessContrast { .. } => {
                    sliders(id, vec![("Brightness", a, -1.0..=1.0, 0.01), ("Contrast", b, -1.0..=1.0, 0.01)])
                        .into_any_element()
                }
                Adjustment::Vibrance { .. } => {
                    sliders(id, vec![("Vibrance", a, -1.0..=1.0, 0.01), ("Saturation", b, -1.0..=1.0, 0.01)])
                        .into_any_element()
                }
                Adjustment::Posterize { .. } => {
                    sliders(id, vec![("Levels", a, 2.0..=32.0, 1.)]).into_any_element()
                }
                Adjustment::Threshold { .. } => div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(histogram_view(hist.get().luma.to_vec(), 72.))
                    .child(sliders(id, vec![("Threshold level", a, 1.0..=255.0, 1.)]))
                    .into_any_element(),
                Adjustment::ColorBalance { .. } => div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(["Shadows", "Midtones", "Highlights"].into_iter().enumerate().map(
                        |(i, tone)| {
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().font_weight(FontWeight::MEDIUM).child(tone))
                                .children(
                                    [("Cyan", "Red", 0), ("Magenta", "Green", 1), ("Yellow", "Blue", 2)]
                                        .into_iter()
                                        .map(|(lo, hi, j)| {
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(div().w(px(52.)).text_color(t.muted).child(lo))
                                                .child(
                                                    div().flex_1().child(
                                                        slider(
                                                            SharedString::from(format!(
                                                                "adj-{id}-cb-{i}-{j}"
                                                            )),
                                                            shades[i][j],
                                                            -1.0..=1.0,
                                                        )
                                                        .step(0.01),
                                                    ),
                                                )
                                                .child(div().w(px(44.)).text_color(t.muted).child(hi))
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
                .child(header(Icon::SlidersHorizontal, kind))
                .child(editor)
                .child(div().flex().items_center().gap_4().child(checkbox(
                    ("adj-visible", id as usize),
                    visible,
                    "Adjustment visible",
                )))
                .child(
                    div()
                        .id(("adj-reset", id as usize))
                        .debug_selector(|| "adjustment-reset".into())
                        .h(t.scaled(30.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .border_1()
                        .border_color(t.muted.opacity(0.6))
                        .cursor_pointer()
                        .hover(move |s| s.bg(t.border))
                        .child("Reset to defaults")
                        .on_click(move |_, _, _| {
                            if let Some(default) =
                                Adjustment::defaults().into_iter().find(|x| x.label() == kind)
                            {
                                doc.history
                                    .transact(format!("Reset {kind}"), || doc.set_adjustment(id, default));
                            }
                        }),
                )
        }
    })
    .key(("adjust-editor", id as usize))
}

/// Labelled sliders with their value at the right.
fn sliders(id: u64, rows: Vec<(&'static str, Signal<f32>, std::ops::RangeInclusive<f32>, f32)>) -> Div {
    let t = use_theme();
    div().flex().flex_col().gap_3().children(rows.into_iter().map(move |(label, s, range, step)| {
        let digits = if step >= 1. { 0 } else { 2 };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_color(t.muted).child(label))
                    .child(
                        div().w(px(64.)).child(
                            number_field(SharedString::from(format!("adj-{id}-{label}-n")), s)
                                .precision(digits)
                                .step(step),
                        ),
                    ),
            )
            .child(slider(SharedString::from(format!("adj-{id}-{label}")), s, range).step(step))
    }))
}

/// A histogram as grey bars (square-root scale, so small counts show).
pub fn histogram_view(bins: Vec<u32>, height: f32) -> impl IntoElement {
    let t = use_theme();
    let bar = t.muted.opacity(0.8);
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let o = bounds.origin;
            let peak = bins.iter().copied().max().unwrap_or(0).max(1) as f32;
            let w = f32::from(bounds.size.width) / bins.len().max(1) as f32;
            let h = f32::from(bounds.size.height);
            for (i, n) in bins.iter().enumerate() {
                let bh = h * (*n as f32 / peak).sqrt();
                window.paint_quad(fill(
                    gpui::Bounds::new(
                        point(o.x + px(w * i as f32), o.y + px(h - bh)),
                        size(px(w + 0.5), px(bh)),
                    ),
                    bar,
                ));
            }
        },
    )
    .w_full()
    .h(px(height))
    .bg(t.background)
}

/// A draggable triangle marker under a track, at `fraction` of its width.
fn marker(fraction: f32, fill_color: Hsla) -> impl IntoElement {
    let t = use_theme();
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let o = bounds.origin;
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let mut path = gpui::PathBuilder::fill();
            path.move_to(point(o.x + px(w / 2.), o.y));
            path.line_to(point(o.x + px(w), o.y + px(h)));
            path.line_to(point(o.x, o.y + px(h)));
            path.close();
            if let Ok(p) = path.build() {
                window.paint_path(p, fill_color);
            }
            let mut edge = gpui::PathBuilder::stroke(px(1.));
            edge.move_to(point(o.x + px(w / 2.), o.y));
            edge.line_to(point(o.x + px(w), o.y + px(h)));
            edge.line_to(point(o.x, o.y + px(h)));
            edge.close();
            if let Ok(p) = edge.build() {
                window.paint_path(p, t.muted);
            }
        },
    )
    .absolute()
    .top_0()
    .left(gpui::relative(fraction))
    .ml(px(-6.))
    .w(px(12.))
    .h(px(10.))
}

/// The midtone marker's position between black and white for `gamma`:
/// the input that maps to middle grey.
fn gamma_fraction(gamma: f32) -> f32 {
    0.5f32.powf(gamma.max(0.01))
}

fn gamma_from_fraction(f: f32) -> f32 {
    (f.clamp(0.01, 0.99).ln() / 0.5f32.ln()).clamp(0.1, 9.99)
}

/// Levels: the histogram, input black/gamma/white markers and fields, the
/// output range, and Auto.
fn levels_editor(
    doc: Doc,
    id: u64,
    hist: Memo<Rc<Histogram>>,
    input: [Signal<f32>; 3],
    output: [Signal<f32>; 2],
) -> Div {
    let t = use_theme();
    let [black, gamma, white] = input;
    let [out_black, out_white] = output;
    let (lo, g, hi) = (black.get() / 255., gamma.get(), white.get() / 255.);
    let mid = lo + (hi - lo) * gamma_fraction(g);
    let input_track = drag_area(SharedString::from(format!("levels-in-{id}")), move |e, _, _| {
        let x = (e.fraction().0).clamp(0., 1.);
        let (lo, hi) = (black.get_untracked() / 255., white.get_untracked() / 255.);
        let mid = lo + (hi - lo) * gamma_fraction(gamma.get_untracked());
        // Grab the nearest marker at the start, then keep it.
        thread_local! { static GRAB: std::cell::Cell<u8> = const { std::cell::Cell::new(0) }; }
        if e.phase == DragPhase::Start {
            let d = [(lo - x).abs(), (mid - x).abs(), (hi - x).abs()];
            let i = (0..3).min_by(|a, b| d[*a].total_cmp(&d[*b])).unwrap_or(0) as u8;
            GRAB.with(|g| g.set(i));
        }
        match GRAB.with(|g| g.get()) {
            0 => black.set((x * 255.).min(white.get_untracked() - 2.).max(0.).round()),
            2 => white.set((x * 255.).max(black.get_untracked() + 2.).min(255.).round()),
            _ => {
                let f = (x - lo) / (hi - lo).max(0.01);
                gamma.set(gamma_from_fraction(f));
            }
        }
        if e.phase == DragPhase::End {
            doc.history.seal();
        }
    })
    .relative()
    .w_full()
    .h(px(12.))
    .child(marker(lo, hsla(0., 0., 0.05, 1.)))
    .child(marker(mid, hsla(0., 0., 0.5, 1.)))
    .child(marker(hi, hsla(0., 0., 0.97, 1.)));
    let (olo, ohi) = (out_black.get() / 255., out_white.get() / 255.);
    let output_track = drag_area(SharedString::from(format!("levels-out-{id}")), move |e, _, _| {
        let x = e.fraction().0.clamp(0., 1.) * 255.;
        thread_local! { static GRAB: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
        if e.phase == DragPhase::Start {
            let near_white = (x - out_white.get_untracked()).abs() < (x - out_black.get_untracked()).abs();
            GRAB.with(|g| g.set(near_white));
        }
        if GRAB.with(|g| g.get()) {
            out_white.set(x.round())
        } else {
            out_black.set(x.round())
        }
        if e.phase == DragPhase::End {
            doc.history.seal();
        }
    })
    .relative()
    .w_full()
    .h(px(12.))
    .child(marker(olo, hsla(0., 0., 0.05, 1.)))
    .child(marker(ohi, hsla(0., 0., 0.97, 1.)));
    let field = |name: &'static str, s: Signal<f32>, digits: usize, step: f32| {
        div().w(px(64.)).child(
            number_field(SharedString::from(format!("levels-{name}-{id}")), s).precision(digits).step(step),
        )
    };
    let auto = div()
        .id(("levels-auto", id as usize))
        .px_3()
        .h(t.scaled(24.))
        .flex()
        .items_center()
        .rounded_full()
        .border_1()
        .border_color(t.muted.opacity(0.6))
        .cursor_pointer()
        .hover(move |s| s.bg(t.border))
        .child("Auto")
        .on_click(move |_, _, _| {
            if let Adjustment::Levels { in_black, in_white, gamma: g, .. } = auto_levels(&below(doc, id)) {
                batch(|| {
                    black.set(in_black as f32);
                    white.set(in_white as f32);
                    gamma.set(g);
                });
            }
        });
    // The gamma field shows the familiar value (above 1 brightens).
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(div().flex().items_center().justify_between().child(muted_label("Input levels")).child(auto))
        .child(
            div()
                .px(px(6.))
                .flex()
                .flex_col()
                .child(histogram_view(hist.get().luma.to_vec(), 96.))
                .child(input_track),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .child(field("black", black, 0, 1.))
                .child(field("gamma", gamma, 2, 0.01))
                .child(field("white", white, 0, 1.)),
        )
        .child(muted_label("Output levels"))
        .child(
            div()
                .px(px(6.))
                .flex()
                .flex_col()
                .child(div().w_full().h(px(10.)).bg(gpui::linear_gradient(
                    90.,
                    gpui::linear_color_stop(hsla(0., 0., 0., 1.), 0.),
                    gpui::linear_color_stop(hsla(0., 0., 1., 1.), 1.),
                )))
                .child(output_track),
        )
        .child(div().flex().justify_between().child(field("out-black", out_black, 0, 1.)).child(field(
            "out-white",
            out_white,
            0,
            1.,
        )))
}
