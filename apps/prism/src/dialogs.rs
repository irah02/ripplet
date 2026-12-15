//! Filters (with live preview) and the app's dialogs.

use std::rc::Rc;

use ripplet::prelude::*;
use ripplet::ui::{Variant, button};
use ripplet_prism::engine::Raster;
use ripplet_prism::filters;
use ripplet_prism::selection::{Mask, masked};

use crate::doc::{Doc, Workspace};
use crate::panels::{muted_label, row_label};

/// One numeric setting of a filter.
pub struct FilterParam {
    pub id: &'static str,
    pub label: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub step: f32,
}

/// A destructive filter, run through its dialog (with preview) or as a
/// command (`filter.<id>`).
pub struct FilterSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub description: &'static str,
    pub params: &'static [FilterParam],
    pub run: fn(&mut Raster, &[f32]),
}

const fn p(
    id: &'static str,
    label: &'static str,
    min: f32,
    max: f32,
    default: f32,
    step: f32,
) -> FilterParam {
    FilterParam { id, label, min, max, default, step }
}

pub static FILTERS: &[FilterSpec] = &[
    FilterSpec {
        id: "gaussian-blur",
        label: "Gaussian Blur",
        group: "Blur",
        description: "Softens the layer (or the selection).",
        params: &[p("radius", "Radius (px)", 0.5, 100., 4., 0.5)],
        run: |r, v| filters::gaussian_blur(r, v[0]),
    },
    FilterSpec {
        id: "motion-blur",
        label: "Motion Blur",
        group: "Blur",
        description: "Smears the layer along a direction.",
        params: &[
            p("angle", "Angle (°)", -180., 180., 0., 1.),
            p("distance", "Distance (px)", 1., 200., 20., 1.),
        ],
        run: |r, v| filters::motion_blur(r, v[0], v[1]),
    },
    FilterSpec {
        id: "unsharp-mask",
        label: "Unsharp Mask",
        group: "Sharpen",
        description: "Sharpens edges.",
        params: &[
            p("radius", "Radius (px)", 0.5, 50., 2., 0.5),
            p("amount", "Amount", 0., 5., 1., 0.05),
            p("threshold", "Threshold", 0., 255., 0., 1.),
        ],
        run: |r, v| filters::unsharp_mask(r, v[0], v[1], v[2] as u8),
    },
    FilterSpec {
        id: "add-noise",
        label: "Add Noise",
        group: "Noise",
        description: "Adds film-like grain.",
        params: &[
            p("amount", "Amount", 0., 1., 0.15, 0.01),
            p("monochrome", "Monochrome (0/1)", 0., 1., 1., 1.),
        ],
        run: |r, v| filters::add_noise(r, v[0], v[1] >= 0.5, 7),
    },
    FilterSpec {
        id: "pixelate",
        label: "Pixelate",
        group: "Stylize",
        description: "Turns the layer into large square cells.",
        params: &[p("cell", "Cell size (px)", 2., 128., 12., 1.)],
        run: |r, v| filters::pixelate(r, v[0] as u32),
    },
    FilterSpec {
        id: "emboss",
        label: "Emboss",
        group: "Stylize",
        description: "Raised-relief look.",
        params: &[],
        run: |r, _| filters::emboss(r),
    },
    FilterSpec {
        id: "find-edges",
        label: "Find Edges",
        group: "Stylize",
        description: "Outlines edges.",
        params: &[],
        run: |r, _| filters::find_edges(r),
    },
    FilterSpec {
        id: "vignette",
        label: "Vignette",
        group: "Stylize",
        description: "Darkens the corners.",
        params: &[p("amount", "Amount", 0., 1., 0.5, 0.01), p("softness", "Softness", 0., 1., 0.5, 0.01)],
        run: |r, v| filters::vignette(r, v[0], v[1]),
    },
];

pub fn filter(id: &str) -> Option<&'static FilterSpec> {
    FILTERS.iter().find(|f| f.id == id)
}

/// Which dialog is open.
#[derive(Clone, PartialEq)]
pub enum Dialog {
    NewDocument,
    ImageSize,
    Filter(&'static str),
}

/// Runs `spec` on the active layer of `doc` (inside the selection), as one
/// undo step.
pub fn apply_filter(doc: Doc, spec: &FilterSpec, values: &[f32]) -> Result<(), String> {
    let id = doc.active.get_untracked();
    let result = doc.history.transact(spec.label, || doc.paint(id, |r| (spec.run)(r, values)));
    doc.preview.set(None);
    result
}

pub fn dialogs(ws: Workspace, dialog: Signal<Option<Dialog>>) -> impl IntoElement {
    let open = signal_from(dialog);
    let title = match dialog.get() {
        Some(Dialog::NewDocument) => "New document",
        Some(Dialog::ImageSize) => "Image size",
        Some(Dialog::Filter(id)) => filter(id).map_or("Filter", |f| f.label),
        None => "",
    };
    modal(open, title, move || -> AnyElement {
        match dialog.get() {
            Some(Dialog::NewDocument) => new_document(ws, dialog).into_any_element(),
            Some(Dialog::ImageSize) => match ws.doc() {
                Some(doc) => image_size(doc, dialog).into_any_element(),
                None => div().into_any_element(),
            },
            Some(Dialog::Filter(id)) => match (ws.doc(), filter(id)) {
                (Some(doc), Some(spec)) => filter_dialog(doc, spec, dialog).into_any_element(),
                _ => div().into_any_element(),
            },
            None => div().into_any_element(),
        }
    })
}

/// A bool signal mirroring "a dialog is open", closing it when set false.
fn signal_from(dialog: Signal<Option<Dialog>>) -> Signal<bool> {
    thread_local! {
        static OPEN: std::cell::OnceCell<Signal<bool>> = const { std::cell::OnceCell::new() };
    }
    OPEN.with(|o| {
        *o.get_or_init(|| {
            let (root, open) = ripplet::reactive::Root::new(|| {
                let open = signal(false);
                effect(move || {
                    let is = dialog.with(Option::is_some);
                    untrack(|| {
                        if open.get() != is {
                            open.set(is);
                        }
                    });
                });
                effect(move || {
                    if !open.get() && untrack(|| dialog.with(Option::is_some)) {
                        // Closed by Escape or the backdrop: drop any preview.
                        untrack(|| {
                            for d in dialog_docs() {
                                d.preview.set(None);
                            }
                            dialog.set(None);
                        });
                    }
                });
                open
            });
            std::mem::forget(root);
            open
        })
    })
}

thread_local! {
    static WS: std::cell::Cell<Option<Workspace>> = const { std::cell::Cell::new(None) };
}

pub fn remember(ws: Workspace) {
    WS.with(|w| w.set(Some(ws)));
}

fn dialog_docs() -> Vec<Doc> {
    WS.with(|w| w.get()).map(|ws| ws.docs.get_untracked()).unwrap_or_default()
}

fn footer(cancel: impl Fn() + 'static, ok_label: &'static str, ok: impl Fn() + 'static) -> impl IntoElement {
    div()
        .flex()
        .justify_end()
        .gap_2()
        .pt_2()
        .child(button("dialog-cancel", "Cancel", Variant::Ghost).on_click(move |_, _, _| cancel()))
        .child(button("dialog-ok", ok_label, Variant::Primary).on_click(move |_, _, _| ok()))
}

// ---- New document ----------------------------------------------------------

const PRESETS: &[(&str, u32, u32)] = &[
    ("Default (1600 × 1000)", 1600, 1000),
    ("HD (1920 × 1080)", 1920, 1080),
    ("4K (3840 × 2160)", 3840, 2160),
    ("Square (2048 × 2048)", 2048, 2048),
    ("A4 at 150 dpi (1240 × 1754)", 1240, 1754),
    ("Icon (512 × 512)", 512, 512),
];

fn new_document(ws: Workspace, dialog: Signal<Option<Dialog>>) -> Component {
    component(move || {
        let name = signal(String::new());
        let preset = signal(0usize);
        let width = signal(1600f32);
        let height = signal(1000f32);
        let transparent = signal(false);
        effect(move || {
            let (_, w, h) = PRESETS[preset.get()];
            untrack(|| {
                width.set(w as f32);
                height.set(h as f32);
            });
        });
        move |_, _| {
            let create = move || {
                let n = name.get_untracked();
                let size = (
                    width.get_untracked().round().clamp(1., 8192.) as u32,
                    height.get_untracked().round().clamp(1., 8192.) as u32,
                );
                ws.new_document(
                    (!n.trim().is_empty()).then(|| n.trim().to_string()),
                    size,
                    transparent.get_untracked(),
                );
                dialog.set(None);
            };
            div()
                .w(px(380.))
                .flex()
                .flex_col()
                .gap_3()
                .child(row_label("Name", text_input(name).placeholder("Untitled").autofocus()))
                .child(row_label(
                    "Preset",
                    select(
                        "new-preset",
                        preset,
                        PRESETS.iter().enumerate().map(|(i, p)| (i, SharedString::from(p.0))).collect(),
                    ),
                ))
                .child(row_label("Width", number_field("new-width", width).range(1., 8192.).suffix("px")))
                .child(row_label("Height", number_field("new-height", height).range(1., 8192.).suffix("px")))
                .child(row_label("Background", checkbox("new-transparent", transparent, "Transparent")))
                .child(footer(move || dialog.set(None), "Create", create))
        }
    })
}

// ---- Image size --------------------------------------------------------------

fn image_size(doc: Doc, dialog: Signal<Option<Dialog>>) -> Component {
    component(move || {
        let (w0, h0) = doc.dims();
        let width = signal(w0 as f32);
        let height = signal(h0 as f32);
        let constrain = signal(true);
        let ratio = h0 as f32 / w0.max(1) as f32;
        // Keep the proportions while constrained.
        effect(move || {
            let w = width.get();
            if untrack(|| constrain.get()) {
                let h = (w * ratio).round().max(1.);
                untrack(|| {
                    if (height.get() - h).abs() >= 1. {
                        height.set(h);
                    }
                });
            }
        });
        effect(move || {
            let h = height.get();
            if untrack(|| constrain.get()) {
                let w = (h / ratio).round().max(1.);
                untrack(|| {
                    if (width.get() - w).abs() >= 1. {
                        width.set(w);
                    }
                });
            }
        });
        move |_, _| {
            let apply = move || {
                let size = (
                    width.get_untracked().round().clamp(1., 8192.) as u32,
                    height.get_untracked().round().clamp(1., 8192.) as u32,
                );
                doc.history
                    .transact("Image size", || doc.transform(size, |r| filters::resize(r, size.0, size.1)));
                dialog.set(None);
            };
            div()
                .w(px(340.))
                .flex()
                .flex_col()
                .gap_3()
                .child(muted_label(format!("Currently {w0} × {h0} px. Every layer is resampled.")))
                .child(row_label("Width", number_field("size-width", width).range(1., 8192.).suffix("px")))
                .child(row_label("Height", number_field("size-height", height).range(1., 8192.).suffix("px")))
                .child(row_label("", checkbox("size-constrain", constrain, "Constrain proportions")))
                .child(footer(move || dialog.set(None), "Resize", apply))
        }
    })
}

// ---- Filters -------------------------------------------------------------------

fn filter_dialog(doc: Doc, spec: &'static FilterSpec, dialog: Signal<Option<Dialog>>) -> Component {
    component(move || {
        let values: Vec<Signal<f32>> = spec.params.iter().map(|p| signal(p.default)).collect();
        let show_preview = signal(true);
        let busy = signal(false);
        let generation = Rc::new(std::cell::Cell::new(0u64));
        // Recompute the preview off the UI thread whenever a value changes;
        // only the newest result is shown.
        {
            let values = values.clone();
            let generation = generation.clone();
            effect(move || {
                let vals: Vec<f32> = values.iter().map(|v| v.get()).collect();
                let on = show_preview.get();
                untrack(|| {
                    let id = doc.active.get();
                    let g = generation.get() + 1;
                    generation.set(g);
                    if !on {
                        doc.preview.set(None);
                        return;
                    }
                    let Ok(layer) = doc.find(id) else { return };
                    if layer.is_adjustment() {
                        return;
                    }
                    let source: Raster = (*layer.raster).clone();
                    let mask: Option<Mask> = doc.selection.get().map(|m| (*m).clone());
                    busy.set(true);
                    let generation = generation.clone();
                    spawn_local(async move {
                        let result = spawn_background(async move {
                            let mut r = source;
                            masked(&mut r, mask.as_ref(), |r| (spec.run)(r, &vals));
                            r
                        })
                        .await;
                        if generation.get() == g {
                            busy.set(false);
                            doc.preview.set(Some((id, Rc::new(result))));
                        }
                    })
                    .detach();
                });
            });
        }
        on_cleanup(move || doc.preview.set(None));
        move |_, _| {
            let vals = values.clone();
            let apply = move || {
                let v: Vec<f32> = vals.iter().map(|s| s.get_untracked()).collect();
                if let Err(e) = apply_filter(doc, spec, &v) {
                    toast::error(e);
                }
                dialog.set(None);
            };
            div()
                .w(px(360.))
                .flex()
                .flex_col()
                .gap_3()
                .child(muted_label(spec.description))
                .children(spec.params.iter().zip(values.iter()).map(|(p, s)| {
                    let v = s.get();
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().flex().justify_between().child(muted_label(p.label)).child(
                            div().text_xs().child(if p.step >= 1. {
                                format!("{v:.0}")
                            } else {
                                format!("{v:.2}")
                            }),
                        ))
                        .child(
                            slider(SharedString::from(format!("filter-{}", p.id)), *s, p.min..=p.max)
                                .step(p.step),
                        )
                }))
                .when(spec.params.is_empty(), |d| d.child(muted_label("No settings.")))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(checkbox("filter-preview", show_preview, "Preview"))
                        .when(busy.get(), |d| d.child(muted_label("Rendering…"))),
                )
                .child(footer(
                    move || {
                        doc.preview.set(None);
                        dialog.set(None);
                    },
                    "Apply",
                    apply,
                ))
        }
    })
    .key(SharedString::from(format!("filter-dialog-{}", spec.id)))
}
