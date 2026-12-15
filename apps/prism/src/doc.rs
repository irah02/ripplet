//! The open document: layers, tools, colours and view, as signals.

use std::rc::Rc;

use ripplet::prelude::*;
use ripplet::widgets::{hsv_to_hsla, parse_hex, to_hex};
use ripplet_prism::engine::{Backdrop, Blend, Color, Dab, LayerView, Raster, flatten};

/// One layer. Pixels are shared (`Rc`) and copied on first write, so undo
/// snapshots cost nothing until a layer is painted.
#[derive(Clone)]
pub struct Layer {
    pub id: u64,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    pub opacity: f32,
    pub blend: Blend,
    pub raster: Rc<Raster>,
}

impl PartialEq for Layer {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.name == other.name
            && self.visible == other.visible
            && self.locked == other.locked
            && self.opacity == other.opacity
            && self.blend == other.blend
            && Rc::ptr_eq(&self.raster, &other.raster)
    }
}

impl Layer {
    pub fn view(&self) -> LayerView<'_> {
        LayerView { raster: &self.raster, opacity: self.opacity, blend: self.blend, visible: self.visible }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Brush,
    Eraser,
    Fill,
    Gradient,
    Picker,
    Hand,
}

impl Tool {
    pub const ALL: [Tool; 6] =
        [Tool::Brush, Tool::Eraser, Tool::Fill, Tool::Gradient, Tool::Picker, Tool::Hand];

    pub fn label(self) -> &'static str {
        match self {
            Tool::Brush => "Brush",
            Tool::Eraser => "Eraser",
            Tool::Fill => "Fill",
            Tool::Gradient => "Gradient",
            Tool::Picker => "Eyedropper",
            Tool::Hand => "Hand",
        }
    }
    pub fn glyph(self) -> &'static str {
        match self {
            Tool::Brush => "✎",
            Tool::Eraser => "⌫",
            Tool::Fill => "◧",
            Tool::Gradient => "▤",
            Tool::Picker => "⊙",
            Tool::Hand => "✋",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Tool::Brush => "b",
            Tool::Eraser => "e",
            Tool::Fill => "f",
            Tool::Gradient => "g",
            Tool::Picker => "i",
            Tool::Hand => "h",
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            Tool::Brush => "brush",
            Tool::Eraser => "eraser",
            Tool::Fill => "fill",
            Tool::Gradient => "gradient",
            Tool::Picker => "picker",
            Tool::Hand => "hand",
        }
    }
}

/// Brush settings: a field-level store, so the size readout doesn't
/// re-render when hardness changes.
#[derive(Store, Clone, PartialEq)]
pub struct Brush {
    pub size: f32,
    pub hardness: f32,
    pub flow: f32,
    pub spacing: f32,
}

/// The document and the editor around it. `Copy`: hand it to every view.
#[derive(Clone, Copy)]
pub struct Doc {
    pub width: u32,
    pub height: u32,
    pub layers: Signal<Vec<Layer>>,
    pub active: Signal<u64>,
    next_id: Signal<u64>,
    pub tool: Signal<Tool>,
    pub color: Signal<Hsla>,
    pub secondary: Signal<Hsla>,
    pub brush: BrushStore,
    pub zoom: Signal<f32>,
    pub pan: Signal<(f32, f32)>,
    /// Keep the image fitted to the window, until the user zooms or pans.
    pub auto_fit: Signal<bool>,
    pub viewport: Signal<(f32, f32)>,
    pub cursor: Signal<Option<(f32, f32)>>,
    pub gradient: Signal<Vec<GradientStop>>,
    pub gradient_selected: Signal<Option<usize>>,
    pub curve: Signal<Vec<(f32, f32)>>,
    pub backdrop: Signal<Backdrop>,
    /// (tiles composited, tiles reused) in the last frame.
    pub tile_stats: Signal<(usize, usize)>,
    pub history: UndoHistory,
}

pub fn to_color(c: Hsla) -> Color {
    let rgb = c.to_rgb();
    let b = |x: f32| (x.clamp(0., 1.) * 255.).round() as u8;
    [b(rgb.r), b(rgb.g), b(rgb.b), b(rgb.a)]
}

pub fn from_color(c: Color) -> Hsla {
    gpui::Rgba { r: c[0] as f32 / 255., g: c[1] as f32 / 255., b: c[2] as f32 / 255., a: c[3] as f32 / 255. }
        .into()
}

pub fn parse_color(text: &str) -> Result<Color, String> {
    parse_hex(text).map(to_color).ok_or_else(|| format!("not a colour: `{text}` (use #rrggbb or #rrggbbaa)"))
}

pub fn color_hex(c: Color) -> String {
    to_hex(from_color(c))
}

use ripplet::gpui;

impl Doc {
    pub fn new(width: u32, height: u32) -> Doc {
        let history = UndoHistory::new().with_limit(60);
        let background = Layer {
            id: 1,
            name: "Background".into(),
            visible: true,
            locked: false,
            opacity: 1.,
            blend: Blend::Normal,
            raster: Rc::new(Raster::filled(width, height, [255, 255, 255, 255])),
        };
        let paint = Layer {
            id: 2,
            name: "Layer 1".into(),
            raster: Rc::new(Raster::new(width, height)),
            ..background.clone()
        };
        let doc = Doc {
            width,
            height,
            layers: history.track(signal(vec![background, paint])),
            active: history.track(signal(2)),
            next_id: signal(3),
            tool: signal(Tool::Brush),
            color: signal(hsv_to_hsla(0.58, 0.75, 0.85, 1.)),
            secondary: signal(hsla(0., 0., 1., 1.)),
            brush: field_store(Brush { size: 24., hardness: 0.6, flow: 0.9, spacing: 0.15 }),
            zoom: signal(1.),
            pan: signal((0., 0.)),
            auto_fit: signal(true),
            viewport: signal((800., 600.)),
            cursor: signal(None),
            gradient: signal(vec![
                GradientStop::new(0., hsv_to_hsla(0.62, 0.8, 0.35, 1.)),
                GradientStop::new(0.55, hsv_to_hsla(0.9, 0.55, 0.85, 1.)),
                GradientStop::new(1., hsv_to_hsla(0.1, 0.7, 1., 1.)),
            ]),
            gradient_selected: signal(None),
            curve: signal(vec![(0., 0.), (0.25, 0.2), (0.75, 0.8), (1., 1.)]),
            backdrop: signal(Backdrop::Checker),
            tile_stats: signal((0, 0)),
            history,
        };
        doc.history.clear();
        doc
    }

    // ---- layers ----------------------------------------------------------

    pub fn find(&self, id: u64) -> Result<Layer, String> {
        self.layers
            .with_untracked(|ls| ls.iter().find(|l| l.id == id).cloned())
            .ok_or(format!("no layer {id}"))
    }

    pub fn active_layer(&self) -> Option<Layer> {
        let id = self.active.get();
        self.layers.with(|ls| ls.iter().find(|l| l.id == id).cloned())
    }

    /// The layer a command targets: `id`, or the active one.
    pub fn target(&self, id: Option<u64>) -> Result<u64, String> {
        let id = id.unwrap_or_else(|| self.active.get_untracked());
        self.find(id).map(|l| l.id)
    }

    pub fn add_layer(&self, name: Option<String>, raster: Option<Raster>) -> u64 {
        let id = self.next_id.get_untracked();
        self.next_id.set(id + 1);
        let active = self.active.get_untracked();
        let layer = Layer {
            id,
            name: name.unwrap_or_else(|| format!("Layer {}", id - 1)),
            visible: true,
            locked: false,
            opacity: 1.,
            blend: Blend::Normal,
            raster: Rc::new(raster.unwrap_or_else(|| Raster::new(self.width, self.height))),
        };
        batch(|| {
            self.layers.update(|ls| {
                let at = ls.iter().position(|l| l.id == active).map_or(ls.len(), |i| i + 1);
                ls.insert(at, layer);
            });
            self.active.set(id);
        });
        id
    }

    pub fn delete_layer(&self, id: u64) -> Result<(), String> {
        if self.layers.with_untracked(Vec::len) <= 1 {
            return Err("can't delete the only layer".into());
        }
        let mut next = None;
        self.layers.update(|ls| {
            if let Some(i) = ls.iter().position(|l| l.id == id) {
                ls.remove(i);
                next = ls.get(i.saturating_sub(1)).map(|l| l.id);
            }
        });
        if self.active.get_untracked() == id
            && let Some(next) = next
        {
            self.active.set(next);
        }
        Ok(())
    }

    pub fn duplicate_layer(&self, id: u64) -> Result<u64, String> {
        let layer = self.find(id)?;
        let new = self.add_layer(Some(format!("{} copy", layer.name)), None);
        self.edit_layer(new, |l| {
            l.raster = layer.raster.clone();
            l.opacity = layer.opacity;
            l.blend = layer.blend;
        });
        Ok(new)
    }

    pub fn move_layer(&self, id: u64, up: bool) {
        self.layers.update(|ls| {
            if let Some(i) = ls.iter().position(|l| l.id == id) {
                let j = if up { i + 1 } else { i.wrapping_sub(1) };
                if j < ls.len() {
                    ls.swap(i, j);
                }
            }
        });
    }

    pub fn merge_down(&self, id: u64) -> Result<(), String> {
        let (i, below) = self
            .layers
            .with_untracked(|ls| {
                let i = ls.iter().position(|l| l.id == id)?;
                Some((i, ls.get(i.checked_sub(1)?)?.id))
            })
            .ok_or("nothing below to merge into")?;
        let top = self.layers.with_untracked(|ls| ls[i].clone());
        self.layers.update(|ls| {
            if let Some(b) = ls.iter_mut().find(|l| l.id == below) {
                Rc::make_mut(&mut b.raster).merge_from(&top.raster, top.opacity, top.blend);
            }
            ls.retain(|l| l.id != id);
        });
        self.active.set(below);
        Ok(())
    }

    pub fn edit_layer(&self, id: u64, f: impl FnOnce(&mut Layer)) {
        self.layers.update(|ls| {
            if let Some(l) = ls.iter_mut().find(|l| l.id == id) {
                f(l);
            }
        });
    }

    /// Changes a layer's pixels. Fails on a locked or hidden layer.
    pub fn paint(&self, id: u64, f: impl FnOnce(&mut Raster)) -> Result<(), String> {
        let layer = self.find(id)?;
        if layer.locked {
            return Err(format!("“{}” is locked", layer.name));
        }
        if !layer.visible {
            return Err(format!("“{}” is hidden", layer.name));
        }
        self.edit_layer(id, |l| f(Rc::make_mut(&mut l.raster)));
        Ok(())
    }

    // ---- pixels ------------------------------------------------------------

    pub fn dab(&self, erase: bool) -> Dab {
        let size = self.brush.size.get_untracked();
        Dab {
            radius: (size / 2.).max(0.5),
            hardness: self.brush.hardness.get_untracked(),
            color: to_color(self.color.get_untracked()),
            flow: self.brush.flow.get_untracked(),
            erase,
        }
    }

    /// The composited colour at a document point (topmost visible pixel).
    pub fn sample(&self, x: f32, y: f32) -> Option<Color> {
        if x < 0. || y < 0. || x >= self.width as f32 || y >= self.height as f32 {
            return None;
        }
        self.layers.with_untracked(|ls| {
            ls.iter()
                .rev()
                .filter(|l| l.visible)
                .map(|l| l.raster.pixel(x as u32, y as u32))
                .find(|p| p[3] > 0)
        })
    }

    pub fn flattened(&self) -> Raster {
        self.layers.with_untracked(|ls| {
            let views: Vec<_> = ls.iter().map(Layer::view).collect();
            flatten(&views)
        })
    }

    pub fn gradient_stops(&self) -> Vec<(f32, Color)> {
        self.gradient.get_untracked().iter().map(|s| (s.position, to_color(s.color))).collect()
    }

    // ---- view --------------------------------------------------------------

    /// Fits the image in the viewport with a margin.
    pub fn fit(&self) {
        let (vw, vh) = self.viewport.get_untracked();
        let z = ((vw - 48.) / self.width as f32).min((vh - 48.) / self.height as f32).clamp(0.02, 32.);
        batch(|| {
            self.zoom.set(z);
            self.pan.set(((vw - self.width as f32 * z) / 2., (vh - self.height as f32 * z) / 2.));
            self.auto_fit.set(true);
        });
    }

    /// Zooms by `factor` keeping the viewport point `at` fixed.
    pub fn zoom_at(&self, factor: f32, at: (f32, f32)) {
        let z = self.zoom.get_untracked();
        let nz = (z * factor).clamp(0.02, 32.);
        let (px, py) = self.pan.get_untracked();
        let k = nz / z;
        batch(|| {
            self.zoom.set(nz);
            self.pan.set((at.0 - (at.0 - px) * k, at.1 - (at.1 - py) * k));
            self.auto_fit.set(false);
        });
    }

    /// Pans the view by (dx, dy) screen pixels.
    pub fn pan_by(&self, dx: f32, dy: f32) {
        batch(|| {
            self.pan.update(|(x, y)| {
                *x += dx;
                *y += dy;
            });
            self.auto_fit.set(false);
        });
    }

    pub fn zoom_center(&self, factor: f32) {
        let (vw, vh) = self.viewport.get_untracked();
        self.zoom_at(factor, (vw / 2., vh / 2.));
    }

    /// Viewport point to document point.
    pub fn doc_point(&self, p: (f32, f32)) -> (f32, f32) {
        let z = self.zoom.get_untracked();
        let (px, py) = self.pan.get_untracked();
        ((p.0 - px) / z, (p.1 - py) / z)
    }
}
