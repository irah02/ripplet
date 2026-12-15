//! Filters, adjustments and image operations.

use crate::engine::{Color, Raster, lut_from};

/// A destructive or non-destructive (layer) image adjustment.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Adjustment {
    /// Tone curve through `(x, y)` control points in `0..=1`, interpolated
    /// with a monotone cubic (Fritsch-Carlson) spline.
    Curves {
        /// Control points, sorted by x.
        points: Vec<(f32, f32)>,
    },
    /// Input/output levels with gamma correction.
    Levels {
        /// Input black point.
        in_black: u8,
        /// Input white point.
        in_white: u8,
        /// Gamma correction (1.0 is neutral).
        gamma: f32,
        /// Output black point.
        out_black: u8,
        /// Output white point.
        out_white: u8,
    },
    /// Hue rotation and saturation/lightness scaling in HSL space.
    HueSaturation {
        /// Hue rotation in degrees, `-180..=180`.
        hue: f32,
        /// Saturation adjustment, `-1..=1`.
        saturation: f32,
        /// Lightness adjustment, `-1..=1`.
        lightness: f32,
    },
    /// Simple brightness shift and contrast around mid-grey.
    BrightnessContrast {
        /// Brightness adjustment, `-1..=1`.
        brightness: f32,
        /// Contrast adjustment, `-1..=1`.
        contrast: f32,
    },
    /// Vibrance (weights low-saturation pixels more) and saturation.
    Vibrance {
        /// Vibrance adjustment, `-1..=1`.
        vibrance: f32,
        /// Saturation adjustment, `-1..=1`.
        saturation: f32,
    },
    /// Converts to grayscale using Rec. 709 luma.
    BlackWhite,
    /// Inverts the RGB channels.
    Invert,
    /// Reduces the number of shades per channel.
    Posterize {
        /// Number of output levels per channel.
        levels: u8,
    },
    /// Converts to black or white based on Rec. 709 luma.
    Threshold {
        /// Luma threshold `0..=255`.
        level: u8,
    },
    /// Colour balance shifts for shadows, midtones and highlights.
    ColorBalance {
        /// Shadow shift per channel (r, g, b), `-1..=1`.
        shadows: [f32; 3],
        /// Midtone shift per channel (r, g, b), `-1..=1`.
        midtones: [f32; 3],
        /// Highlight shift per channel (r, g, b), `-1..=1`.
        highlights: [f32; 3],
    },
}

impl Adjustment {
    /// Human-readable name of the adjustment.
    pub fn label(&self) -> &'static str {
        match self {
            Adjustment::Curves { .. } => "Curves",
            Adjustment::Levels { .. } => "Levels",
            Adjustment::HueSaturation { .. } => "Hue/Saturation",
            Adjustment::BrightnessContrast { .. } => "Brightness/Contrast",
            Adjustment::Vibrance { .. } => "Vibrance",
            Adjustment::BlackWhite => "Black & White",
            Adjustment::Invert => "Invert",
            Adjustment::Posterize { .. } => "Posterize",
            Adjustment::Threshold { .. } => "Threshold",
            Adjustment::ColorBalance { .. } => "Color Balance",
        }
    }

    /// One of each adjustment, with neutral settings where possible.
    pub fn defaults() -> Vec<Adjustment> {
        vec![
            Adjustment::Curves { points: vec![(0.0, 0.0), (1.0, 1.0)] },
            Adjustment::Levels { in_black: 0, in_white: 255, gamma: 1.0, out_black: 0, out_white: 255 },
            Adjustment::HueSaturation { hue: 0.0, saturation: 0.0, lightness: 0.0 },
            Adjustment::BrightnessContrast { brightness: 0.0, contrast: 0.0 },
            Adjustment::Vibrance { vibrance: 0.0, saturation: 0.0 },
            Adjustment::BlackWhite,
            Adjustment::Invert,
            Adjustment::Posterize { levels: 255 },
            Adjustment::Threshold { level: 128 },
            Adjustment::ColorBalance { shadows: [0.0; 3], midtones: [0.0; 3], highlights: [0.0; 3] },
        ]
    }

    /// Whether applying this adjustment is guaranteed to leave every pixel
    /// unchanged.
    pub fn is_identity(&self) -> bool {
        match self {
            Adjustment::Curves { points } => curves_is_identity(points),
            Adjustment::Levels { in_black, in_white, gamma, out_black, out_white } => {
                *in_black == 0
                    && *in_white == 255
                    && (*gamma - 1.0).abs() < 1e-6
                    && *out_black == 0
                    && *out_white == 255
            }
            Adjustment::HueSaturation { hue, saturation, lightness } => {
                hue.abs() < 1e-6 && saturation.abs() < 1e-6 && lightness.abs() < 1e-6
            }
            Adjustment::BrightnessContrast { brightness, contrast } => {
                brightness.abs() < 1e-6 && contrast.abs() < 1e-6
            }
            Adjustment::Vibrance { vibrance, saturation } => vibrance.abs() < 1e-6 && saturation.abs() < 1e-6,
            Adjustment::BlackWhite => false,
            Adjustment::Invert => false,
            Adjustment::Posterize { levels } => *levels == 255,
            Adjustment::Threshold { .. } => false,
            Adjustment::ColorBalance { shadows, midtones, highlights } => {
                shadows.iter().chain(midtones).chain(highlights).all(|v| v.abs() < 1e-6)
            }
        }
    }

    /// Precompiles this adjustment into lookup tables and/or ready-to-run
    /// parameters for fast repeated application.
    pub fn compile(&self) -> Compiled {
        let kind = match self {
            Adjustment::Curves { points } => {
                if self.is_identity() {
                    CompiledKind::Identity
                } else {
                    CompiledKind::Lut(curves_lut(points))
                }
            }
            Adjustment::Levels { in_black, in_white, gamma, out_black, out_white } => {
                if self.is_identity() {
                    CompiledKind::Identity
                } else {
                    CompiledKind::Lut(levels_lut(*in_black, *in_white, *gamma, *out_black, *out_white))
                }
            }
            Adjustment::HueSaturation { hue, saturation, lightness } => {
                let hue = finite(*hue, 0.0).rem_euclid(360.0);
                let saturation = finite(*saturation, 0.0).clamp(-1.0, 1.0);
                let lightness = finite(*lightness, 0.0).clamp(-1.0, 1.0);
                if hue.abs() < 1e-6 && saturation.abs() < 1e-6 && lightness.abs() < 1e-6 {
                    CompiledKind::Identity
                } else {
                    let sat_factor = 1.0 + saturation;
                    let (light_a, light_b) =
                        if lightness >= 0.0 { (1.0 - lightness, lightness) } else { (1.0 + lightness, 0.0) };
                    CompiledKind::HueSatLight {
                        hue6: hue / 60.0,
                        sat_factor,
                        light_scale: 0.5 * light_a,
                        light_offset: light_b * 255.0,
                    }
                }
            }
            Adjustment::BrightnessContrast { brightness, contrast } => {
                if self.is_identity() {
                    CompiledKind::Identity
                } else {
                    CompiledKind::Lut(brightness_contrast_lut(*brightness, *contrast))
                }
            }
            Adjustment::Vibrance { vibrance, saturation } => {
                let vibrance = finite(*vibrance, 0.0).clamp(-1.0, 1.0);
                let saturation = finite(*saturation, 0.0).clamp(-1.0, 1.0);
                if vibrance.abs() < 1e-6 && saturation.abs() < 1e-6 {
                    CompiledKind::Identity
                } else {
                    CompiledKind::Vibrance { vibrance, base: 1.0 + saturation + vibrance }
                }
            }
            Adjustment::BlackWhite => CompiledKind::BlackWhite,
            Adjustment::Invert => CompiledKind::Lut(invert_lut()),
            Adjustment::Posterize { levels } => {
                if self.is_identity() {
                    CompiledKind::Identity
                } else {
                    CompiledKind::Lut(posterize_lut(*levels))
                }
            }
            Adjustment::Threshold { level } => CompiledKind::Threshold { level: *level },
            Adjustment::ColorBalance { shadows, midtones, highlights } => {
                let shadows = shadows.map(|v| finite(v, 0.0).clamp(-1.0, 1.0));
                let midtones = midtones.map(|v| finite(v, 0.0).clamp(-1.0, 1.0));
                let highlights = highlights.map(|v| finite(v, 0.0).clamp(-1.0, 1.0));
                if shadows.iter().chain(&midtones).chain(&highlights).all(|v| v.abs() < 1e-6) {
                    CompiledKind::Identity
                } else {
                    CompiledKind::ColorBalance(Box::new(color_balance_tables(shadows, midtones, highlights)))
                }
            }
        };
        Compiled { kind }
    }
}

/// A compiled, cheap-to-apply form of an [`Adjustment`].
#[derive(Clone, Debug)]
pub struct Compiled {
    kind: CompiledKind,
}

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
enum CompiledKind {
    Identity,
    Lut([u8; 256]),
    HueSatLight { hue6: f32, sat_factor: f32, light_scale: f32, light_offset: f32 },
    Vibrance { vibrance: f32, base: f32 },
    BlackWhite,
    Threshold { level: u8 },
    ColorBalance(Box<ColorBalanceTables>),
}

#[derive(Clone, Debug)]
struct ColorBalanceTables {
    shifts: [[i16; 256]; 3],
}

impl Compiled {
    /// Applies the compiled adjustment to RGBA straight-alpha pixels in place.
    /// Alpha is left unchanged and fully transparent pixels are skipped.
    pub fn apply(&self, rgba: &mut [u8]) {
        self.apply_layout(rgba, false);
    }

    /// Applies the compiled adjustment to BGRA straight-alpha bytes in place.
    /// Alpha is left unchanged and fully transparent pixels are skipped.
    pub fn apply_bgra(&self, bgra: &mut [u8]) {
        self.apply_layout(bgra, true);
    }

    fn apply_layout(&self, bytes: &mut [u8], bgra: bool) {
        match &self.kind {
            CompiledKind::Identity => {}
            CompiledKind::Lut(lut) => {
                let (ri, bi) = if bgra { (2usize, 0usize) } else { (0usize, 2usize) };
                for px in bytes.as_chunks_mut::<4>().0 {
                    if px[3] == 0 {
                        continue;
                    }
                    px[ri] = lut[px[ri] as usize];
                    px[1] = lut[px[1] as usize];
                    px[bi] = lut[px[bi] as usize];
                }
            }
            CompiledKind::HueSatLight { hue6, sat_factor, light_scale, light_offset } => {
                let (h6, sf, ls, lo) = (*hue6, *sat_factor, *light_scale, *light_offset);
                #[cfg(target_arch = "x86_64")]
                apply_hue_sat_light_bytes(bytes, bgra, h6, sf, ls, lo);
                #[cfg(not(target_arch = "x86_64"))]
                map_rgb_channels(bytes, bgra, |r, g, b| hue_sat_light_rgb(r, g, b, h6, sf, ls, lo));
            }
            CompiledKind::Vibrance { vibrance, base } => {
                let (v, base) = (*vibrance, *base);
                map_rgb_channels(bytes, bgra, |r, g, b| vibrance_rgb(r, g, b, v, base));
            }
            CompiledKind::BlackWhite => {
                map_rgb_channels(bytes, bgra, |r, g, b| {
                    let l = rgb_luma(r, g, b);
                    [l, l, l]
                });
            }
            CompiledKind::Threshold { level } => {
                let level = *level as u32;
                map_rgb_channels(bytes, bgra, |r, g, b| {
                    let sum = r as u32 * 2126 + g as u32 * 7152 + b as u32 * 722 + 5000;
                    let v = if sum >= level * 10000 { 255 } else { 0 };
                    [v, v, v]
                });
            }
            CompiledKind::ColorBalance(tables) => {
                let (ri, bi) = if bgra { (2usize, 0usize) } else { (0usize, 2usize) };
                for px in bytes.as_chunks_mut::<4>().0 {
                    if px[3] == 0 {
                        continue;
                    }
                    let l = rgb_luma(px[ri], px[1], px[bi]) as usize;
                    px[ri] = (px[ri] as i32 + tables.shifts[0][l] as i32).clamp(0, 255) as u8;
                    px[1] = (px[1] as i32 + tables.shifts[1][l] as i32).clamp(0, 255) as u8;
                    px[bi] = (px[bi] as i32 + tables.shifts[2][l] as i32).clamp(0, 255) as u8;
                }
            }
        }
    }

    fn transform_rgb(&self, r: u8, g: u8, b: u8) -> [u8; 3] {
        match &self.kind {
            CompiledKind::Identity => [r, g, b],
            CompiledKind::Lut(lut) => [lut[r as usize], lut[g as usize], lut[b as usize]],
            CompiledKind::HueSatLight { hue6, sat_factor, light_scale, light_offset } => {
                hue_sat_light_rgb(r, g, b, *hue6, *sat_factor, *light_scale, *light_offset)
            }
            CompiledKind::Vibrance { vibrance, base } => vibrance_rgb(r, g, b, *vibrance, *base),
            CompiledKind::BlackWhite => {
                let l = rgb_luma(r, g, b);
                [l, l, l]
            }
            CompiledKind::Threshold { level } => {
                let sum = r as u32 * 2126 + g as u32 * 7152 + b as u32 * 722 + 5000;
                let v = if sum >= *level as u32 * 10000 { 255 } else { 0 };
                [v, v, v]
            }
            CompiledKind::ColorBalance(tables) => color_balance_rgb(r, g, b, tables),
        }
    }

    fn transform_pixel(&self, old: Color) -> Color {
        if old[3] == 0 {
            return old;
        }
        let rgb = self.transform_rgb(old[0], old[1], old[2]);
        [rgb[0], rgb[1], rgb[2], old[3]]
    }
}

/// Applies an adjustment destructively to `raster`, bumping only tiles whose
/// pixels actually changed.
pub fn apply(raster: &mut Raster, adj: &Adjustment) {
    if adj.is_identity() {
        return;
    }
    let compiled = adj.compile();
    if matches!(&compiled.kind, CompiledKind::Identity) {
        return;
    }
    raster.map_all(|_, _, old| {
        if old[3] == 0 {
            return None;
        }
        let new = compiled.transform_pixel(old);
        if new == old { None } else { Some(new) }
    });
}

fn finite(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

fn identity_lut() -> [u8; 256] {
    std::array::from_fn(|i| i as u8)
}

fn invert_lut() -> [u8; 256] {
    std::array::from_fn(|i| 255 - i as u8)
}

fn curves_is_identity(points: &[(f32, f32)]) -> bool {
    let pts = normalized_curve_points(points);
    if pts.len() < 2 {
        return true;
    }
    let (x0, y0) = pts[0];
    let (xn, yn) = pts[pts.len() - 1];
    if x0.abs() > 1e-5 || y0.abs() > 1e-5 || (xn - 1.0).abs() > 1e-5 || (yn - 1.0).abs() > 1e-5 {
        return false;
    }
    pts.iter().all(|&(x, y)| (x - y).abs() < 1e-5)
}

fn normalized_curve_points(points: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut pts: Vec<(f32, f32)> = points
        .iter()
        .copied()
        .filter(|&(x, y)| x.is_finite() && y.is_finite())
        .map(|(x, y)| (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)))
        .collect();
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut dedup: Vec<(f32, f32)> = Vec::with_capacity(pts.len());
    for p in pts {
        if let Some(last) = dedup.last_mut()
            && (p.0 - last.0).abs() <= 1e-7
        {
            *last = p;
            continue;
        }
        dedup.push(p);
    }
    dedup
}

fn curves_lut(points: &[(f32, f32)]) -> [u8; 256] {
    let pts = normalized_curve_points(points);
    let n = pts.len();
    if n < 2 {
        return identity_lut();
    }
    let xs: Vec<f32> = pts.iter().map(|p| p.0).collect();
    let ys: Vec<f32> = pts.iter().map(|p| p.1).collect();
    let mut d = vec![0.0f32; n - 1];
    for (i, slope) in d.iter_mut().enumerate() {
        let dx = xs[i + 1] - xs[i];
        *slope = if dx > 0.0 { (ys[i + 1] - ys[i]) / dx } else { 0.0 };
    }
    let mut m = vec![0.0f32; n];
    if n == 2 {
        m[0] = d[0];
        m[1] = d[0];
    } else {
        m[0] = d[0];
        m[n - 1] = d[n - 2];
        for i in 1..n - 1 {
            m[i] = if d[i - 1] * d[i] <= 0.0 { 0.0 } else { (d[i - 1] + d[i]) * 0.5 };
        }
        for i in 0..n - 1 {
            if d[i].abs() < 1e-12 {
                m[i] = 0.0;
                m[i + 1] = 0.0;
            } else {
                let a = m[i] / d[i];
                let b = m[i + 1] / d[i];
                if a < 0.0 || b < 0.0 {
                    m[i] = 0.0;
                    m[i + 1] = 0.0;
                } else {
                    let s = a * a + b * b;
                    if s > 9.0 {
                        let tau = 3.0 / s.sqrt();
                        m[i] = tau * a * d[i];
                        m[i + 1] = tau * b * d[i];
                    }
                }
            }
        }
    }
    let mut lut = [0u8; 256];
    for (idx, entry) in lut.iter_mut().enumerate() {
        let x = idx as f32 / 255.0;
        let y = if x <= xs[0] {
            ys[0]
        } else if x >= xs[n - 1] {
            ys[n - 1]
        } else {
            let mut k = 0usize;
            while k + 2 < n && x > xs[k + 1] {
                k += 1;
            }
            let h = xs[k + 1] - xs[k];
            let t = if h > 0.0 { (x - xs[k]) / h } else { 0.0 };
            let t2 = t * t;
            let t3 = t2 * t;
            let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
            let h10 = t3 - 2.0 * t2 + t;
            let h01 = -2.0 * t3 + 3.0 * t2;
            let h11 = t3 - t2;
            h00 * ys[k] + h10 * h * m[k] + h01 * ys[k + 1] + h11 * h * m[k + 1]
        };
        let y = if y.is_nan() { 0.0 } else { y.clamp(0.0, 1.0) };
        *entry = (y * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    lut
}

fn levels_lut(in_black: u8, in_white: u8, gamma: f32, out_black: u8, out_white: u8) -> [u8; 256] {
    if in_black == 0 && in_white == 255 && (gamma - 1.0).abs() < 1e-6 && out_black == 0 && out_white == 255 {
        return identity_lut();
    }
    let gamma = if gamma.is_finite() && gamma > 0.0 { gamma } else { 1.0 };
    let inv_gamma = 1.0 / gamma;
    let black = in_black as f32 / 255.0;
    let white = in_white as f32 / 255.0;
    let out_black = out_black as f32 / 255.0;
    let out_white = out_white as f32 / 255.0;
    let ascending = in_white > in_black;
    lut_from(|v| {
        let t = if ascending {
            ((v - black) / (white - black)).clamp(0.0, 1.0)
        } else if v >= white {
            1.0
        } else {
            0.0
        };
        let t = if (gamma - 1.0).abs() < 1e-6 { t } else { t.powf(inv_gamma) };
        out_black + t * (out_white - out_black)
    })
}

fn brightness_contrast_lut(brightness: f32, contrast: f32) -> [u8; 256] {
    let brightness = finite(brightness, 0.0).clamp(-1.0, 1.0);
    let contrast = finite(contrast, 0.0).clamp(-1.0, 1.0);
    if brightness.abs() < 1e-6 && contrast.abs() < 1e-6 {
        return identity_lut();
    }
    let factor = if contrast >= 1.0 {
        1000.0
    } else if contrast <= -1.0 {
        0.001
    } else {
        (1.0 + contrast) / (1.0 - contrast)
    };
    lut_from(|v| {
        let x = v + brightness;
        (x - 0.5) * factor + 0.5
    })
}

fn posterize_lut(levels: u8) -> [u8; 256] {
    if levels == 255 {
        return identity_lut();
    }
    if levels <= 1 {
        return [0u8; 256];
    }
    let steps = (levels - 1) as f32;
    lut_from(|v| ((v * steps).round()) / steps)
}

#[inline]
fn map_rgb_channels(bytes: &mut [u8], bgra: bool, f: impl Fn(u8, u8, u8) -> [u8; 3]) {
    let (ri, bi) = if bgra { (2usize, 0usize) } else { (0usize, 2usize) };
    for px in bytes.as_chunks_mut::<4>().0 {
        if px[3] == 0 {
            continue;
        }
        let out = f(px[ri], px[1], px[bi]);
        px[ri] = out[0];
        px[1] = out[1];
        px[bi] = out[2];
    }
}

#[inline]
fn rgb_luma(r: u8, g: u8, b: u8) -> u8 {
    ((r as u32 * 2126 + g as u32 * 7152 + b as u32 * 722 + 5000) / 10000) as u8
}

const INV_D: [f32; 256] = {
    let mut table = [0.0f32; 256];
    let mut i = 1usize;
    while i < 256 {
        table[i] = 1.0 / i as f32;
        i += 1;
    }
    table
};

#[inline]
fn hue_sat_light_rgb(
    r: u8,
    g: u8,
    b: u8,
    hue6: f32,
    sat_factor: f32,
    light_scale: f32,
    light_offset: f32,
) -> [u8; 3] {
    let max_i = r.max(g).max(b);
    let min_i = r.min(g).min(b);
    let d_i = max_i - min_i;
    let lo_sum = max_i as usize + min_i as usize;
    let denom = lo_sum.min(510 - lo_sum);
    let l = (lo_sum as f32 * light_scale + light_offset).clamp(0.0, 255.0);
    let s = (d_i as f32 * INV_D[denom] * sat_factor).min(1.0);
    let a = s * l.min(255.0 - l);
    let inv_d = INV_D[d_i as usize];
    let rf = r as f32;
    let gf = g as f32;
    let bf = b as f32;
    let is_r = r >= g && r >= b;
    let is_g = !is_r && g >= b;
    let mr = is_r as u8 as f32;
    let mg = is_g as u8 as f32;
    let mb = 1.0 - mr - mg;
    let h_r = (gf - bf) * inv_d + 6.0 * ((is_r && g < b) as u8 as f32);
    let h_g = (bf - rf) * inv_d + 2.0;
    let h_b = (rf - gf) * inv_d + 4.0;
    let mut h = h_r * mr + h_g * mg + h_b * mb + hue6;
    if h >= 6.0 {
        h -= 6.0;
    }
    let sector = h as usize;
    let frac = h - sector as f32;
    let sign = (1i32 - 2 * ((sector & 1) as i32)) as f32;
    let mid = l + a * ((2.0 * frac - 1.0) * sign);
    let hi = (l + a + 0.5) as u8;
    let lo = (l - a + 0.5) as u8;
    let md = (mid + 0.5) as u8;
    match sector {
        0 => [hi, md, lo],
        1 => [md, hi, lo],
        2 => [lo, hi, md],
        3 => [lo, md, hi],
        4 => [md, lo, hi],
        _ => [hi, lo, md],
    }
}

/// Vectorised 4-pixel-at-a-time Hue/Saturation/Lightness loop for x86-64
/// (SSE2 is part of the baseline ISA). Returns the number of pixels handled.
#[cfg(target_arch = "x86_64")]
fn apply_hue_sat_light_sse2(
    bytes: &mut [u8],
    bgra: bool,
    hue6: f32,
    sat_factor: f32,
    light_scale: f32,
    light_offset: f32,
) -> usize {
    use std::arch::x86_64::*;
    let pixels = bytes.len() / 4;
    let groups = pixels / 4;
    if groups == 0 {
        return 0;
    }
    // SAFETY: SSE2 is part of the x86-64 baseline ISA, and `groups` is bounded
    // by `bytes.len() / 16`, so every 16-byte load/store stays in bounds.
    unsafe {
        let mask_ff = _mm_set1_epi32(0xff);
        let one_f = _mm_set1_ps(1.0);
        let half = _mm_set1_ps(0.5);
        let v255 = _mm_set1_ps(255.0);
        let v510 = _mm_set1_ps(510.0);
        let six = _mm_set1_ps(6.0);
        let two = _mm_set1_ps(2.0);
        let four = _mm_set1_ps(4.0);
        let one_i = _mm_set1_epi32(1);
        let hue6v = _mm_set1_ps(hue6);
        let satv = _mm_set1_ps(sat_factor);
        let lscale = _mm_set1_ps(light_scale);
        let loff = _mm_set1_ps(light_offset);
        for g in 0..groups {
            let ptr = bytes.as_mut_ptr().add(g * 16) as *mut __m128i;
            let raw = _mm_loadu_si128(ptr);
            let c0 = _mm_cvtepi32_ps(_mm_and_si128(raw, mask_ff));
            let c1 = _mm_cvtepi32_ps(_mm_and_si128(_mm_srli_epi32(raw, 8), mask_ff));
            let c2 = _mm_cvtepi32_ps(_mm_and_si128(_mm_srli_epi32(raw, 16), mask_ff));
            let alpha_i = _mm_srli_epi32(raw, 24);
            let (rv, gv, bv) = if bgra { (c2, c1, c0) } else { (c0, c1, c2) };
            let maxv = _mm_max_ps(_mm_max_ps(rv, gv), bv);
            let minv = _mm_min_ps(_mm_min_ps(rv, gv), bv);
            let d = _mm_sub_ps(maxv, minv);
            let lo_sum = _mm_add_ps(maxv, minv);
            let denom = _mm_min_ps(lo_sum, _mm_sub_ps(v510, lo_sum));
            let l = _mm_add_ps(_mm_mul_ps(lo_sum, lscale), loff);
            let l = _mm_min_ps(_mm_max_ps(l, _mm_setzero_ps()), v255);
            let inv_denom = _mm_div_ps(one_f, _mm_max_ps(denom, one_f));
            let s = _mm_min_ps(_mm_mul_ps(_mm_mul_ps(d, inv_denom), satv), one_f);
            let a = _mm_mul_ps(s, _mm_min_ps(l, _mm_sub_ps(v255, l)));
            let inv_d = _mm_div_ps(one_f, _mm_max_ps(d, one_f));
            let is_r = _mm_and_ps(_mm_cmpge_ps(rv, gv), _mm_cmpge_ps(rv, bv));
            let is_g = _mm_andnot_ps(is_r, _mm_cmpge_ps(gv, bv));
            let wrap_r = _mm_and_ps(is_r, _mm_cmplt_ps(gv, bv));
            let h_r = _mm_add_ps(_mm_mul_ps(_mm_sub_ps(gv, bv), inv_d), _mm_and_ps(wrap_r, six));
            let h_g = _mm_add_ps(_mm_mul_ps(_mm_sub_ps(bv, rv), inv_d), two);
            let h_b = _mm_add_ps(_mm_mul_ps(_mm_sub_ps(rv, gv), inv_d), four);
            let not_rg = _mm_or_ps(is_r, is_g);
            let h_base = _mm_or_ps(
                _mm_and_ps(is_r, h_r),
                _mm_or_ps(_mm_and_ps(is_g, h_g), _mm_andnot_ps(not_rg, h_b)),
            );
            let h = _mm_add_ps(h_base, hue6v);
            let h = _mm_sub_ps(h, _mm_and_ps(_mm_cmpge_ps(h, six), six));
            let sector = _mm_cvttps_epi32(h);
            let frac = _mm_sub_ps(h, _mm_cvtepi32_ps(sector));
            let odd = _mm_and_si128(sector, one_i);
            let sign = _mm_sub_ps(one_f, _mm_mul_ps(two, _mm_cvtepi32_ps(odd)));
            let m = _mm_mul_ps(_mm_sub_ps(_mm_mul_ps(two, frac), one_f), sign);
            let mid = _mm_add_ps(l, _mm_mul_ps(a, m));
            let hi = _mm_add_ps(l, a);
            let lo = _mm_sub_ps(l, a);
            let hi_i = _mm_cvttps_epi32(_mm_add_ps(hi, half));
            let lo_i = _mm_cvttps_epi32(_mm_add_ps(lo, half));
            let mid_i = _mm_cvttps_epi32(_mm_add_ps(mid, half));
            let eq = |n: i32| _mm_cmpeq_epi32(sector, _mm_set1_epi32(n));
            let m0 = eq(0);
            let m1 = eq(1);
            let m2 = eq(2);
            let m3 = eq(3);
            let m4 = eq(4);
            let m5 = eq(5);
            let select = |mask: __m128i, yes: __m128i, no: __m128i| {
                _mm_or_si128(_mm_and_si128(mask, yes), _mm_andnot_si128(mask, no))
            };
            let hi_r = _mm_or_si128(m0, m5);
            let hi_g = _mm_or_si128(m1, m2);
            let hi_b = _mm_or_si128(m3, m4);
            let mid_r = _mm_or_si128(m1, m4);
            let mid_g = _mm_or_si128(m0, m3);
            let mid_b = _mm_or_si128(m2, m5);
            let out_r = select(hi_r, hi_i, select(mid_r, mid_i, lo_i));
            let out_g = select(hi_g, hi_i, select(mid_g, mid_i, lo_i));
            let out_b = select(hi_b, hi_i, select(mid_b, mid_i, lo_i));
            let (p0, p1, p2) = if bgra { (out_b, out_g, out_r) } else { (out_r, out_g, out_b) };
            let rg16 = _mm_packs_epi32(p0, p1);
            let ba16 = _mm_packs_epi32(p2, alpha_i);
            let planar = _mm_packus_epi16(rg16, ba16);
            let t0 = _mm_unpacklo_epi8(planar, _mm_srli_si128(planar, 4));
            let t1 = _mm_unpacklo_epi8(_mm_srli_si128(planar, 8), _mm_srli_si128(planar, 12));
            let result = _mm_unpacklo_epi16(t0, t1);
            let transparent = _mm_cmpeq_epi32(alpha_i, _mm_setzero_si128());
            let kept = _mm_or_si128(_mm_andnot_si128(transparent, result), _mm_and_si128(transparent, raw));
            _mm_storeu_si128(ptr, kept);
        }
    }
    groups * 4
}

#[cfg(target_arch = "x86_64")]
fn apply_hue_sat_light_bytes(
    bytes: &mut [u8],
    bgra: bool,
    hue6: f32,
    sat_factor: f32,
    light_scale: f32,
    light_offset: f32,
) {
    let done = apply_hue_sat_light_sse2(bytes, bgra, hue6, sat_factor, light_scale, light_offset);
    let (ri, bi) = if bgra { (2usize, 0usize) } else { (0usize, 2usize) };
    for px in bytes[done * 4..].as_chunks_mut::<4>().0 {
        if px[3] == 0 {
            continue;
        }
        let out = hue_sat_light_rgb(px[ri], px[1], px[bi], hue6, sat_factor, light_scale, light_offset);
        px[ri] = out[0];
        px[1] = out[1];
        px[bi] = out[2];
    }
}

#[inline]
fn vibrance_rgb(r: u8, g: u8, b: u8, vibrance: f32, base: f32) -> [u8; 3] {
    let rf = r as f32;
    let gf = g as f32;
    let bf = b as f32;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let current_sat = (max - min) / max.max(1e-6);
    let factor = (base - vibrance * current_sat).max(0.0);
    let luma = 0.2126 * rf + 0.7152 * gf + 0.0722 * bf;
    let adjust = |c: f32| ((luma + (c - luma) * factor).clamp(0.0, 255.0) + 0.5) as u8;
    [adjust(rf), adjust(gf), adjust(bf)]
}

fn color_balance_tables(shadows: [f32; 3], midtones: [f32; 3], highlights: [f32; 3]) -> ColorBalanceTables {
    let mut shifts = [[0i16; 256]; 3];
    for (l_idx, luma) in (0..256usize).enumerate() {
        let l = l_idx as f32 / 255.0;
        let ws = (1.0 - l) * (1.0 - l);
        let wh = l * l;
        let wm = 1.0 - ws - wh;
        for (c, channel_shifts) in shifts.iter_mut().enumerate() {
            let shift = shadows[c] * ws + midtones[c] * wm + highlights[c] * wh;
            channel_shifts[luma] = (shift * 255.0).round().clamp(-255.0, 255.0) as i16;
        }
    }
    ColorBalanceTables { shifts }
}

#[inline]
fn color_balance_rgb(r: u8, g: u8, b: u8, tables: &ColorBalanceTables) -> [u8; 3] {
    let l = rgb_luma(r, g, b) as usize;
    let adjust = |c: u8, delta: i16| (c as i32 + delta as i32).clamp(0, 255) as u8;
    [adjust(r, tables.shifts[0][l]), adjust(g, tables.shifts[1][l]), adjust(b, tables.shifts[2][l])]
}

// ===== Filters =====

/// Applies a separable Gaussian-like blur using three box-blur passes.
///
/// `radius` is the Gaussian standard deviation in pixels. Blurring happens in
/// premultiplied alpha space, so transparent pixels do not darken their
/// neighbours.
pub fn gaussian_blur(raster: &mut Raster, radius: f32) {
    let w = raster.width() as usize;
    let h = raster.height() as usize;
    if w == 0 || h == 0 || !radius.is_finite() || radius <= 0.0 {
        return;
    }
    let max_dim = raster.width().max(raster.height()) as f32;
    let sigma = radius.min(max_dim);
    if sigma <= 0.0 {
        return;
    }
    let radii = boxes_for_gauss(sigma);
    if radii.iter().all(|&r| r == 0) {
        return;
    }
    let mut buf = premultiply_rgba(raster.data());
    for &r in &radii {
        let r = r as usize;
        if r == 0 {
            continue;
        }
        box_blur_horizontal(&mut buf, w, h, r);
        box_blur_vertical(&mut buf, w, h, r);
    }
    write_unpremultiplied(raster, &buf);
}

/// Sharpens using an unsharp mask: `original + amount * (original - blurred)`
/// where the difference exceeds `threshold` (in 0..=255 units). Alpha is kept.
pub fn unsharp_mask(raster: &mut Raster, radius: f32, amount: f32, threshold: u8) {
    let amount = if amount.is_finite() { amount.clamp(0.0, 5.0) } else { return };
    if amount <= 0.0 || raster.width() == 0 || raster.height() == 0 {
        return;
    }
    let mut blurred = raster.clone();
    gaussian_blur(&mut blurred, radius);
    let src = raster.data();
    let blur_data = blurred.data();
    let mut out = vec![0u8; src.len()];
    let threshold = threshold as f32;
    for (i, dst) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let si = i * 4;
        let s = [src[si], src[si + 1], src[si + 2], src[si + 3]];
        if s[3] == 0 {
            dst.copy_from_slice(&s);
            continue;
        }
        let mut rgb = [s[0], s[1], s[2]];
        for (channel, &blurred_c) in rgb.iter_mut().zip(&blur_data[si..si + 3]) {
            let diff = *channel as f32 - blurred_c as f32;
            if diff.abs() > threshold {
                *channel = (*channel as f32 + amount * diff).round().clamp(0.0, 255.0) as u8;
            }
        }
        dst.copy_from_slice(&[rgb[0], rgb[1], rgb[2], s[3]]);
    }
    write_pixels(raster, &out);
}

struct XorShift64 {
    state: u64,
}

impl XorShift64 {
    fn new(seed: u64) -> Self {
        Self { state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed } }
    }

    #[inline]
    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    #[inline]
    fn next_signed(&mut self) -> f32 {
        let unit = ((self.next_u64() >> 40) as f32) * (1.0 / 16_777_216.0);
        unit * 2.0 - 1.0
    }
}

/// Adds deterministic uniform noise to the RGB channels, leaving alpha alone.
///
/// `amount` is clamped to `0..=1`; at 1.0 a channel can shift by up to 128
/// levels in either direction. When `monochrome` is true the same offset is
/// applied to all three channels.
pub fn add_noise(raster: &mut Raster, amount: f32, monochrome: bool, seed: u64) {
    if !amount.is_finite() || amount <= 0.0 || raster.width() == 0 || raster.height() == 0 {
        return;
    }
    let amplitude = amount.clamp(0.0, 1.0) * 128.0;
    if amplitude <= 0.0 {
        return;
    }
    let mut rng = XorShift64::new(seed);
    raster.map_all(|_, _, old| {
        if old[3] == 0 {
            return None;
        }
        let (dr, dg, db) = if monochrome {
            let d = rng.next_signed() * amplitude;
            (d, d, d)
        } else {
            (rng.next_signed() * amplitude, rng.next_signed() * amplitude, rng.next_signed() * amplitude)
        };
        let new = [
            (old[0] as f32 + dr).round().clamp(0.0, 255.0) as u8,
            (old[1] as f32 + dg).round().clamp(0.0, 255.0) as u8,
            (old[2] as f32 + db).round().clamp(0.0, 255.0) as u8,
            old[3],
        ];
        if new == old { None } else { Some(new) }
    });
}

/// Replaces each `cell x cell` block with its premultiplied average colour.
pub fn pixelate(raster: &mut Raster, cell: u32) {
    if cell <= 1 || raster.width() == 0 || raster.height() == 0 {
        return;
    }
    let w = raster.width();
    let h = raster.height();
    let cells_x = w.div_ceil(cell);
    let cells_y = h.div_ceil(cell);
    let src = raster.data();
    let mut colors = vec![[0u8; 4]; cells_x as usize * cells_y as usize];
    for cy in 0..cells_y {
        let y0 = cy * cell;
        let y1 = (y0 + cell).min(h);
        for cx in 0..cells_x {
            let x0 = cx * cell;
            let x1 = (x0 + cell).min(w);
            let mut sum_a = 0u64;
            let mut sum_rgba = [0u64; 3];
            for y in y0..y1 {
                let row = y as usize * w as usize;
                for x in x0..x1 {
                    let i = (row + x as usize) * 4;
                    let a = src[i + 3] as u64;
                    if a == 0 {
                        continue;
                    }
                    sum_a += a;
                    sum_rgba[0] += src[i] as u64 * a;
                    sum_rgba[1] += src[i + 1] as u64 * a;
                    sum_rgba[2] += src[i + 2] as u64 * a;
                }
            }
            let total = ((x1 - x0) as u64) * ((y1 - y0) as u64);
            let index = cy as usize * cells_x as usize + cx as usize;
            if sum_a == 0 || total == 0 {
                colors[index] = [0, 0, 0, 0];
            } else {
                let alpha = ((sum_a + total / 2) / total) as u8;
                if alpha == 0 {
                    colors[index] = [0, 0, 0, 0];
                } else {
                    let color = |s: u64| ((s + sum_a / 2) / sum_a).min(255) as u8;
                    colors[index] = [color(sum_rgba[0]), color(sum_rgba[1]), color(sum_rgba[2]), alpha];
                }
            }
        }
    }
    let cx = cells_x as usize;
    raster.map_all(|x, y, _| Some(colors[y as usize / cell as usize * cx + x as usize / cell as usize]));
}

/// Applies a directional motion blur along `angle_deg` over `distance` pixels,
/// integrated in premultiplied alpha space.
pub fn motion_blur(raster: &mut Raster, angle_deg: f32, distance: f32) {
    let w = raster.width() as usize;
    let h = raster.height() as usize;
    if w == 0 || h == 0 || !angle_deg.is_finite() || !distance.is_finite() || distance <= 0.0 {
        return;
    }
    let max_dist = ((w as f32 * w as f32) + (h as f32 * h as f32)).sqrt();
    let dist = distance.min(max_dist);
    if dist < 0.25 {
        return;
    }
    let rad = angle_deg.to_radians();
    let (sin, cos) = rad.sin_cos();
    let mut buf = premultiply_rgba(raster.data());
    if sin.abs() < 1e-3 {
        let radius = (dist.round() as usize) / 2;
        if radius >= 1 {
            box_blur_horizontal(&mut buf, w, h, radius);
            write_unpremultiplied(raster, &buf);
            return;
        }
    } else if cos.abs() < 1e-3 {
        let radius = (dist.round() as usize) / 2;
        if radius >= 1 {
            box_blur_vertical(&mut buf, w, h, radius);
            write_unpremultiplied(raster, &buf);
            return;
        }
    }
    let dx = cos * dist;
    let dy = sin * dist;
    let desired = (dist.ceil() as usize).saturating_add(1).max(2);
    let samples = desired.min(256);
    let mut off_x = Vec::with_capacity(samples);
    let mut off_y = Vec::with_capacity(samples);
    for i in 0..samples {
        let t = if samples > 1 { i as f32 / (samples - 1) as f32 - 0.5 } else { 0.0 };
        off_x.push((dx * t * 256.0).round() as i64);
        off_y.push((dy * t * 256.0).round() as i64);
    }
    let stride = w * 4;
    let wm1 = (w - 1) as i64;
    let hm1 = (h - 1) as i64;
    let inv = (1u64 << 40) / samples as u64;
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0u64; 4];
            for s in 0..samples {
                let sx = x as i64 * 256 + off_x[s];
                let sy = y as i64 * 256 + off_y[s];
                let x0 = sx >> 8;
                let fx = (sx & 255) as u32;
                let (ix0, ix1, wx0, wx1) = if x0 < 0 {
                    (0usize, 0usize, 256u32, 0u32)
                } else if x0 >= wm1 {
                    (w - 1, w - 1, 256, 0)
                } else {
                    let a = x0 as usize;
                    (a, a + 1, 256 - fx, fx)
                };
                let y0 = sy >> 8;
                let fy = (sy & 255) as u32;
                let (iy0, iy1, wy0, wy1) = if y0 < 0 {
                    (0usize, 0usize, 256u32, 0u32)
                } else if y0 >= hm1 {
                    (h - 1, h - 1, 256, 0)
                } else {
                    let a = y0 as usize;
                    (a, a + 1, 256 - fy, fy)
                };
                let b00 = iy0 * stride + ix0 * 4;
                let b01 = iy0 * stride + ix1 * 4;
                let b10 = iy1 * stride + ix0 * 4;
                let b11 = iy1 * stride + ix1 * 4;
                let w00 = (wx0 * wy0) as u64;
                let w01 = (wx1 * wy0) as u64;
                let w10 = (wx0 * wy1) as u64;
                let w11 = (wx1 * wy1) as u64;
                for (c, slot) in acc.iter_mut().enumerate() {
                    let v = buf[b00 + c] as u64 * w00
                        + buf[b01 + c] as u64 * w01
                        + buf[b10 + c] as u64 * w10
                        + buf[b11 + c] as u64 * w11;
                    *slot += (v + 32768) >> 16;
                }
            }
            let mut q = [0u16; 4];
            for (slot, &a) in q.iter_mut().zip(&acc) {
                *slot = ((a * inv + (1u64 << 39)) >> 40).min(65535) as u16;
            }
            let px = unpremultiply_q16(q);
            let o = (y * w + x) * 4;
            out[o..o + 4].copy_from_slice(&px);
        }
    }
    write_pixels(raster, &out);
}

/// Applies a classic 3x3 emboss kernel to the Rec. 709 luma of each pixel,
/// producing a grey relief image. Alpha is kept.
pub fn emboss(raster: &mut Raster) {
    let w = raster.width() as usize;
    let h = raster.height() as usize;
    if w == 0 || h == 0 {
        return;
    }
    let src = raster.data();
    let luma = luma_plane(raster);
    let mut out = vec![0u8; src.len()];
    const KERNEL: [i32; 9] = [-2, -1, 0, -1, 0, 1, 0, 1, 2];
    for y in 0..h {
        for x in 0..w {
            let si = (y * w + x) * 4;
            let alpha = src[si + 3];
            if alpha == 0 {
                out[si..si + 4].copy_from_slice(&src[si..si + 4]);
                continue;
            }
            let mut sum = 0i32;
            // Straightforward clamped 3x3 convolution.
            for (k_idx, &k) in KERNEL.iter().enumerate() {
                let ky = k_idx / 3;
                let kx = k_idx % 3;
                let sy = (y + ky).saturating_sub(1).min(h - 1);
                let sx = (x + kx).saturating_sub(1).min(w - 1);
                sum += k * luma[sy * w + sx] as i32;
            }
            let v = (sum + 128).clamp(0, 255) as u8;
            out[si..si + 4].copy_from_slice(&[v, v, v, alpha]);
        }
    }
    write_pixels(raster, &out);
}

/// Detects edges with a 3x3 Sobel operator on Rec. 709 luma, producing a grey
/// edge-magnitude image. Alpha is kept.
pub fn find_edges(raster: &mut Raster) {
    let w = raster.width() as usize;
    let h = raster.height() as usize;
    if w == 0 || h == 0 {
        return;
    }
    let src = raster.data();
    let luma = luma_plane(raster);
    let mut out = vec![0u8; src.len()];
    const KX: [i32; 9] = [-1, 0, 1, -2, 0, 2, -1, 0, 1];
    const KY: [i32; 9] = [-1, -2, -1, 0, 0, 0, 1, 2, 1];
    for y in 0..h {
        for x in 0..w {
            let si = (y * w + x) * 4;
            let alpha = src[si + 3];
            if alpha == 0 {
                out[si..si + 4].copy_from_slice(&src[si..si + 4]);
                continue;
            }
            let mut gx = 0i32;
            let mut gy = 0i32;
            for (k_idx, (&kx, &ky)) in KX.iter().zip(&KY).enumerate() {
                let dy = k_idx / 3;
                let dx = k_idx % 3;
                let sy = (y + dy).saturating_sub(1).min(h - 1);
                let sx = (x + dx).saturating_sub(1).min(w - 1);
                let v = luma[sy * w + sx] as i32;
                gx += kx * v;
                gy += ky * v;
            }
            let mag = ((gx * gx + gy * gy) as f32).sqrt().min(255.0) as u8;
            out[si..si + 4].copy_from_slice(&[mag, mag, mag, alpha]);
        }
    }
    write_pixels(raster, &out);
}

/// Applies a soft vignette, darkening pixels toward the corners by up to
/// `amount` (`0..=1`). `softness` (`0..=1`) controls how gradually the falloff
/// begins from the centre. Alpha is kept.
pub fn vignette(raster: &mut Raster, amount: f32, softness: f32) {
    if !amount.is_finite() || !softness.is_finite() {
        return;
    }
    let amount = amount.clamp(0.0, 1.0);
    if amount <= 0.0 || raster.width() == 0 || raster.height() == 0 {
        return;
    }
    let w = raster.width();
    let h = raster.height();
    let soft = softness.clamp(0.0, 1.0);
    let inner = 1.0 - soft;
    let inv_w = if w > 1 { 2.0 / (w - 1) as f32 } else { 0.0 };
    let off_w = if w > 1 { 1.0 } else { 0.0 };
    let inv_h = if h > 1 { 2.0 / (h - 1) as f32 } else { 0.0 };
    let off_h = if h > 1 { 1.0 } else { 0.0 };
    raster.map_all(|x, y, old| {
        if old[3] == 0 {
            return None;
        }
        let dx = x as f32 * inv_w - off_w;
        let dy = y as f32 * inv_h - off_h;
        let r = ((dx * dx + dy * dy) * 0.5).sqrt();
        let t =
            if soft <= 0.0 { if r >= 1.0 { 1.0 } else { 0.0 } } else { ((r - inner) / soft).clamp(0.0, 1.0) };
        let falloff = t * t * (3.0 - 2.0 * t);
        let factor = 1.0 - amount * falloff;
        let new = [
            (old[0] as f32 * factor).round().clamp(0.0, 255.0) as u8,
            (old[1] as f32 * factor).round().clamp(0.0, 255.0) as u8,
            (old[2] as f32 * factor).round().clamp(0.0, 255.0) as u8,
            old[3],
        ];
        if new == old { None } else { Some(new) }
    });
}

// ===== Image ops =====

/// Per-channel and luma histogram of the non-transparent pixels in a raster.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Histogram {
    /// Counts for the red channel.
    pub r: [u32; 256],
    /// Counts for the green channel.
    pub g: [u32; 256],
    /// Counts for the blue channel.
    pub b: [u32; 256],
    /// Counts for Rec. 709 luma.
    pub luma: [u32; 256],
    /// Number of non-transparent pixels counted.
    pub pixels: u64,
}

/// Builds the histogram of `raster`, ignoring fully transparent pixels.
pub fn histogram(raster: &Raster) -> Histogram {
    let mut hist = Histogram { r: [0u32; 256], g: [0u32; 256], b: [0u32; 256], luma: [0u32; 256], pixels: 0 };
    for px in raster.data().as_chunks::<4>().0 {
        if px[3] == 0 {
            continue;
        }
        hist.r[px[0] as usize] += 1;
        hist.g[px[1] as usize] += 1;
        hist.b[px[2] as usize] += 1;
        hist.luma[rgb_luma(px[0], px[1], px[2]) as usize] += 1;
        hist.pixels += 1;
    }
    hist
}

impl Histogram {
    /// Mean value of a histogram channel, or 0.0 when it is empty.
    pub fn mean(&self, ch: &[u32; 256]) -> f32 {
        let mut total = 0u64;
        let mut sum = 0u64;
        for (i, &count) in ch.iter().enumerate() {
            total += count as u64;
            sum += count as u64 * i as u64;
        }
        if total == 0 { 0.0 } else { (sum as f64 / total as f64) as f32 }
    }

    /// Population standard deviation of a histogram channel, or 0.0 when it
    /// is empty.
    pub fn std_dev(&self, ch: &[u32; 256]) -> f32 {
        let mut total = 0u64;
        let mut sum = 0u64;
        for (i, &count) in ch.iter().enumerate() {
            total += count as u64;
            sum += count as u64 * i as u64;
        }
        if total == 0 {
            return 0.0;
        }
        let mean = sum as f64 / total as f64;
        let mut variance = 0.0f64;
        for (i, &count) in ch.iter().enumerate() {
            if count != 0 {
                let d = i as f64 - mean;
                variance += count as f64 * d * d;
            }
        }
        (variance / total as f64).max(0.0).sqrt() as f32
    }

    /// Median value (lower median for an even count) of a histogram channel,
    /// or 0 when it is empty.
    pub fn median(&self, ch: &[u32; 256]) -> u8 {
        let total: u64 = ch.iter().map(|&count| count as u64).sum();
        if total == 0 {
            return 0;
        }
        let target = total.div_ceil(2);
        let mut cumulative = 0u64;
        for (i, &count) in ch.iter().enumerate() {
            cumulative += count as u64;
            if cumulative >= target {
                return i as u8;
            }
        }
        255
    }
}

/// Computes a neutral Levels adjustment that clips the darkest and brightest
/// 0.5% of non-transparent luma values for automatic contrast.
pub fn auto_levels(raster: &Raster) -> Adjustment {
    let neutral = Adjustment::Levels { in_black: 0, in_white: 255, gamma: 1.0, out_black: 0, out_white: 255 };
    let hist = histogram(raster);
    if hist.pixels == 0 {
        return neutral;
    }
    let clip = ((hist.pixels as f64) * 0.005).floor() as u64;
    let mut cumulative = 0u64;
    let mut lo = 0usize;
    for (i, &count) in hist.luma.iter().enumerate() {
        cumulative += count as u64;
        if cumulative > clip {
            lo = i;
            break;
        }
    }
    let mut cumulative = 0u64;
    let mut hi = 255usize;
    for (i, &count) in hist.luma.iter().enumerate().rev() {
        cumulative += count as u64;
        if cumulative > clip {
            hi = i;
            break;
        }
    }
    if hi <= lo {
        return neutral;
    }
    Adjustment::Levels { in_black: lo as u8, in_white: hi as u8, gamma: 1.0, out_black: 0, out_white: 255 }
}

/// Translates the raster by `(dx, dy)` without wrapping; uncovered pixels are
/// fully transparent.
pub fn translate(raster: &Raster, dx: i32, dy: i32) -> Raster {
    let w = raster.width() as i64;
    let h = raster.height() as i64;
    let mut out = vec![0u8; (w * h * 4) as usize];
    let dx = dx as i64;
    let dy = dy as i64;
    let count = w - dx.abs();
    if count > 0 {
        let src_x0 = if dx >= 0 { 0 } else { -dx };
        let dst_x0 = if dx >= 0 { dx } else { 0 };
        let src = raster.data();
        for y in 0..h {
            let sy = y - dy;
            if !(0..h).contains(&sy) {
                continue;
            }
            let src_start = ((sy * w + src_x0) * 4) as usize;
            let dst_start = ((y * w + dst_x0) * 4) as usize;
            let len = (count * 4) as usize;
            out[dst_start..dst_start + len].copy_from_slice(&src[src_start..src_start + len]);
        }
    }
    Raster::from_rgba(raster.width(), raster.height(), out).expect("translated raster buffer length")
}

/// Crops the rectangle `(x, y, w, h)`, clipping it to the raster bounds. A
/// rectangle completely outside the raster yields an empty `0x0` raster.
pub fn crop(raster: &Raster, x: u32, y: u32, w: u32, h: u32) -> Raster {
    let rw = raster.width();
    let rh = raster.height();
    if x >= rw || y >= rh || w == 0 || h == 0 {
        return Raster::new(0, 0);
    }
    let cw = w.min(rw - x);
    let ch = h.min(rh - y);
    let mut out = vec![0u8; cw as usize * ch as usize * 4];
    let src = raster.data();
    let src_stride = rw as usize * 4;
    let row_bytes = cw as usize * 4;
    for row in 0..ch as usize {
        let src_start = (y as usize + row) * src_stride + x as usize * 4;
        let dst_start = row * row_bytes;
        out[dst_start..dst_start + row_bytes].copy_from_slice(&src[src_start..src_start + row_bytes]);
    }
    Raster::from_rgba(cw, ch, out).expect("cropped raster buffer length")
}

struct AxisTaps {
    offsets: Vec<usize>,
    indices: Vec<u32>,
    weights: Vec<f32>,
}

fn axis_taps(src: usize, dst: usize) -> AxisTaps {
    let mut offsets = Vec::with_capacity(dst + 1);
    let mut indices = Vec::new();
    let mut weights = Vec::new();
    offsets.push(0);
    if src == 0 || dst == 0 {
        offsets.resize(dst + 1, 0);
        return AxisTaps { offsets, indices, weights };
    }
    let down = dst <= src;
    let scale = src as f64 / dst as f64;
    let mut local: Vec<(u32, f32)> = Vec::new();
    for i in 0..dst {
        local.clear();
        if down {
            let a = i as f64 * scale;
            let b = (i + 1) as f64 * scale;
            let j0 = (a.floor() as usize).min(src - 1);
            let j1 = (b.ceil() as usize).min(src);
            for j in j0..j1 {
                let lo = a.max(j as f64);
                let hi = b.min((j + 1) as f64);
                if hi > lo {
                    let wgt = ((hi - lo) / scale) as f32;
                    if wgt > 0.0 {
                        local.push((j as u32, wgt));
                    }
                }
            }
            if local.is_empty() {
                indices.push(j0 as u32);
                weights.push(1.0);
            } else {
                let sum: f32 = local.iter().map(|&(_, w)| w).sum();
                let inv = if sum > 0.0 { 1.0 / sum } else { 1.0 };
                for &(j, wgt) in &local {
                    indices.push(j);
                    weights.push(wgt * inv);
                }
            }
        } else {
            let pos = (i as f64 + 0.5) * scale - 0.5;
            let clamped = pos.clamp(0.0, (src - 1) as f64);
            let j0 = clamped.floor() as usize;
            let j1 = (j0 + 1).min(src - 1);
            let frac = (clamped - j0 as f64) as f32;
            if j0 == j1 || frac <= 0.0 {
                indices.push(j0 as u32);
                weights.push(1.0);
            } else {
                indices.push(j0 as u32);
                weights.push(1.0 - frac);
                indices.push(j1 as u32);
                weights.push(frac);
            }
        }
        offsets.push(indices.len());
    }
    AxisTaps { offsets, indices, weights }
}

/// Resizes the raster to `w x h`, using an area box filter when shrinking and
/// bilinear interpolation when growing. Resampling is done in premultiplied
/// alpha space.
pub fn resize(raster: &Raster, w: u32, h: u32) -> Raster {
    let sw = raster.width() as usize;
    let sh = raster.height() as usize;
    let dw = w as usize;
    let dh = h as usize;
    if dw == 0 || dh == 0 || sw == 0 || sh == 0 {
        return Raster::new(w, h);
    }
    if dw == sw && dh == sh {
        return raster.clone();
    }
    let xt = axis_taps(sw, dw);
    let yt = axis_taps(sh, dh);
    let src = raster.data();
    let row_stride = sw * 4;
    let mut out = vec![0u8; dw * dh * 4];
    for oy in 0..dh {
        let y_start = yt.offsets[oy];
        let y_end = yt.offsets[oy + 1];
        for ox in 0..dw {
            let x_start = xt.offsets[ox];
            let x_end = xt.offsets[ox + 1];
            let mut acc = [0.0f32; 4];
            for yi in y_start..y_end {
                let sy = yt.indices[yi] as usize;
                let wy = yt.weights[yi];
                let row = sy * row_stride;
                for xi in x_start..x_end {
                    let sx = xt.indices[xi] as usize;
                    let weight = wy * xt.weights[xi];
                    let i = row + sx * 4;
                    let a = src[i + 3] as f32;
                    if a > 0.0 {
                        let wa = a * weight;
                        acc[0] += src[i] as f32 * wa;
                        acc[1] += src[i + 1] as f32 * wa;
                        acc[2] += src[i + 2] as f32 * wa;
                        acc[3] += wa;
                    }
                }
            }
            let o = (oy * dw + ox) * 4;
            if acc[3] > 1e-6 {
                let alpha = acc[3].round().clamp(0.0, 255.0) as u8;
                if alpha != 0 {
                    let inv = 1.0 / acc[3];
                    out[o] = (acc[0] * inv).round().clamp(0.0, 255.0) as u8;
                    out[o + 1] = (acc[1] * inv).round().clamp(0.0, 255.0) as u8;
                    out[o + 2] = (acc[2] * inv).round().clamp(0.0, 255.0) as u8;
                    out[o + 3] = alpha;
                }
            }
        }
    }
    Raster::from_rgba(w, h, out).expect("resized raster buffer length")
}

/// Mirrors the raster horizontally (left to right).
pub fn flip_horizontal(raster: &Raster) -> Raster {
    let w = raster.width() as usize;
    let h = raster.height() as usize;
    let src = raster.data();
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let si = (y * w + x) * 4;
            let di = (y * w + (w - 1 - x)) * 4;
            out[di..di + 4].copy_from_slice(&src[si..si + 4]);
        }
    }
    Raster::from_rgba(raster.width(), raster.height(), out).expect("flipped raster buffer length")
}

/// Mirrors the raster vertically (top to bottom).
pub fn flip_vertical(raster: &Raster) -> Raster {
    let w = raster.width() as usize;
    let h = raster.height() as usize;
    let src = raster.data();
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let si = y * w * 4;
        let di = (h - 1 - y) * w * 4;
        out[di..di + w * 4].copy_from_slice(&src[si..si + w * 4]);
    }
    Raster::from_rgba(raster.width(), raster.height(), out).expect("flipped raster buffer length")
}

/// Rotates the raster by 90 degrees clockwise or counter-clockwise, swapping
/// width and height.
pub fn rotate_90(raster: &Raster, clockwise: bool) -> Raster {
    let sw = raster.width() as usize;
    let sh = raster.height() as usize;
    let dw = sh;
    let dh = sw;
    let src = raster.data();
    let mut out = vec![0u8; dw * dh * 4];
    for y in 0..sh {
        for x in 0..sw {
            let (dx, dy) = if clockwise { (sh - 1 - y, x) } else { (y, sw - 1 - x) };
            let si = (y * sw + x) * 4;
            let di = (dy * dw + dx) * 4;
            out[di..di + 4].copy_from_slice(&src[si..si + 4]);
        }
    }
    Raster::from_rgba(dw as u32, dh as u32, out).expect("rotated raster buffer length")
}

/// Produces a box-filtered RGBA thumbnail that fits within `max x max`,
/// preserving aspect ratio. Images already within the limit are returned
/// unchanged and are never upscaled.
pub fn thumbnail(raster: &Raster, max: u32) -> (u32, u32, Vec<u8>) {
    let w = raster.width();
    let h = raster.height();
    if w == 0 || h == 0 || max == 0 {
        return (0, 0, Vec::new());
    }
    if w.max(h) <= max {
        return (w, h, raster.data().to_vec());
    }
    let (tw, th) = if w >= h {
        let tw = max;
        let th = ((h as u64 * tw as u64 + w as u64 / 2) / w as u64).clamp(1, max as u64) as u32;
        (tw, th)
    } else {
        let th = max;
        let tw = ((w as u64 * th as u64 + h as u64 / 2) / h as u64).clamp(1, max as u64) as u32;
        (tw, th)
    };
    let src = raster.data();
    let sx = w as f64 / tw as f64;
    let sy = h as f64 / th as f64;
    let nsx = (sx.ceil() as usize).clamp(1, 4);
    let nsy = (sy.ceil() as usize).clamp(1, 4);
    let sample_count = (nsx * nsy) as f32;
    let row_stride = w as usize * 4;
    let mut out = vec![0u8; tw as usize * th as usize * 4];
    for oy in 0..th as usize {
        let fy0 = oy as f64 * sy;
        for ox in 0..tw as usize {
            let fx0 = ox as f64 * sx;
            let mut acc = [0.0f32; 4];
            for ky in 0..nsy {
                let fy = fy0 + (ky as f64 + 0.5) * sy / nsy as f64;
                let syi = (fy.floor() as usize).min(h as usize - 1);
                let row = syi * row_stride;
                for kx in 0..nsx {
                    let fx = fx0 + (kx as f64 + 0.5) * sx / nsx as f64;
                    let sxi = (fx.floor() as usize).min(w as usize - 1);
                    let i = row + sxi * 4;
                    let a = src[i + 3] as f32;
                    if a > 0.0 {
                        acc[0] += src[i] as f32 * a;
                        acc[1] += src[i + 1] as f32 * a;
                        acc[2] += src[i + 2] as f32 * a;
                        acc[3] += a;
                    }
                }
            }
            let o = (oy * tw as usize + ox) * 4;
            if acc[3] > 0.0 {
                let alpha = (acc[3] / sample_count).round().clamp(0.0, 255.0) as u8;
                if alpha != 0 {
                    let inv = 1.0 / acc[3];
                    out[o] = (acc[0] * inv).round().clamp(0.0, 255.0) as u8;
                    out[o + 1] = (acc[1] * inv).round().clamp(0.0, 255.0) as u8;
                    out[o + 2] = (acc[2] * inv).round().clamp(0.0, 255.0) as u8;
                    out[o + 3] = alpha;
                }
            }
        }
    }
    (tw, th, out)
}

// ===== Shared helpers =====

fn write_pixels(raster: &mut Raster, out: &[u8]) {
    let w = raster.width() as usize;
    raster.map_all(|x, y, _| {
        let i = (y as usize * w + x as usize) * 4;
        Some([out[i], out[i + 1], out[i + 2], out[i + 3]])
    });
}

fn luma_plane(raster: &Raster) -> Vec<u8> {
    raster.data().as_chunks::<4>().0.iter().map(|p| rgb_luma(p[0], p[1], p[2])).collect()
}

fn boxes_for_gauss(sigma: f32) -> [u32; 3] {
    const N: f32 = 3.0;
    let w_ideal = (12.0 * sigma * sigma / N + 1.0).sqrt();
    let mut wl = w_ideal.floor() as i32;
    if wl % 2 == 0 {
        wl -= 1;
    }
    wl = wl.max(1);
    let wu = wl + 2;
    let m_ideal = (12.0 * sigma * sigma - N * (wl * wl) as f32 - 4.0 * N * wl as f32 - 3.0 * N)
        / (-4.0 * wl as f32 - 4.0);
    let m = m_ideal.round().clamp(0.0, N) as i32;
    let mut radii = [0u32; 3];
    for (i, r) in radii.iter_mut().enumerate() {
        let width = if (i as i32) < m { wl } else { wu };
        *r = ((width - 1) / 2).max(0) as u32;
    }
    if radii.iter().all(|&r| r == 0) {
        radii[2] = 1;
    }
    radii
}

#[inline]
fn premult_channel(c: u8, a: u32) -> u16 {
    ((c as u32 * a * 257 + 127) / 255) as u16
}

fn premultiply_rgba(data: &[u8]) -> Vec<u16> {
    let mut buf = vec![0u16; data.len()];
    for (src, dst) in data.as_chunks::<4>().0.iter().zip(buf.as_chunks_mut::<4>().0) {
        let a = src[3] as u32;
        dst[3] = (a * 257) as u16;
        if a != 0 {
            dst[0] = premult_channel(src[0], a);
            dst[1] = premult_channel(src[1], a);
            dst[2] = premult_channel(src[2], a);
        }
    }
    buf
}

#[inline]
fn unpremultiply_q16(q: [u16; 4]) -> Color {
    let a = q[3] as u32;
    if a == 0 {
        return [0, 0, 0, 0];
    }
    let alpha = ((a * 255 + 32767) / 65535) as u8;
    if alpha == 0 {
        return [0, 0, 0, 0];
    }
    let channel = |v: u16| ((v as u32 * 255 + a / 2) / a).min(255) as u8;
    [channel(q[0]), channel(q[1]), channel(q[2]), alpha]
}

fn write_unpremultiplied(raster: &mut Raster, buf: &[u16]) {
    let mut out = vec![0u8; buf.len()];
    for (q, dst) in buf.as_chunks::<4>().0.iter().zip(out.as_chunks_mut::<4>().0) {
        let px = unpremultiply_q16([q[0], q[1], q[2], q[3]]);
        dst.copy_from_slice(&px);
    }
    write_pixels(raster, &out);
}

fn box_blur_line(data: &mut [u16], n: usize, radius: usize, tmp: &mut [u16]) {
    if n <= 1 {
        return;
    }
    let r = radius.min(n - 1);
    if r == 0 {
        return;
    }
    let win = (2 * r + 1) as u64;
    let inv = (1u64 << 40) / win;
    let last = n - 1;
    let mut sums = [0u64; 4];
    {
        let first = &data[..4];
        for (sum, &v) in sums.iter_mut().zip(first) {
            *sum = (r as u64 + 1) * v as u64;
        }
    }
    for i in 1..=r {
        let base = i.min(last) * 4;
        for (sum, &v) in sums.iter_mut().zip(&data[base..base + 4]) {
            *sum += v as u64;
        }
    }
    for x in 0..n {
        let base = x * 4;
        for (dst, &sum) in tmp[base..base + 4].iter_mut().zip(&sums) {
            *dst = ((sum * inv + (1u64 << 39)) >> 40).min(65535) as u16;
        }
        if x + 1 < n {
            let enter_base = (x.saturating_add(1).saturating_add(r)).min(last) * 4;
            let leave_idx = x.saturating_sub(r);
            let leave_base = leave_idx * 4;
            let enter = &data[enter_base..enter_base + 4];
            let leave = &data[leave_base..leave_base + 4];
            for ((sum, &e), &l) in sums.iter_mut().zip(enter).zip(leave) {
                *sum += e as u64;
                *sum -= l as u64;
            }
        }
    }
    data.copy_from_slice(&tmp[..n * 4]);
}

fn box_blur_horizontal(buf: &mut [u16], w: usize, h: usize, radius: usize) {
    if radius == 0 || w == 0 || h == 0 {
        return;
    }
    let mut tmp = vec![0u16; w * 4];
    let stride = w * 4;
    for y in 0..h {
        let start = y * stride;
        box_blur_line(&mut buf[start..start + stride], w, radius, &mut tmp);
    }
}

fn box_blur_vertical(buf: &mut [u16], w: usize, h: usize, radius: usize) {
    if radius == 0 || w == 0 || h == 0 {
        return;
    }
    const BLOCK: usize = 16;
    let stride = w * 4;
    let height_stride = h * 4;
    let max_cols = BLOCK.min(w);
    let mut tmp = vec![0u16; height_stride];
    let mut block = vec![0u16; max_cols * height_stride];
    let mut x0 = 0usize;
    while x0 < w {
        let cols = (w - x0).min(BLOCK);
        for y in 0..h {
            let row_src = y * stride;
            for c in 0..cols {
                let src = row_src + (x0 + c) * 4;
                let dst = (c * h + y) * 4;
                block[dst..dst + 4].copy_from_slice(&buf[src..src + 4]);
            }
        }
        for c in 0..cols {
            let start = c * height_stride;
            box_blur_line(&mut block[start..start + height_stride], h, radius, &mut tmp);
        }
        for y in 0..h {
            let row_dst = y * stride;
            for c in 0..cols {
                let src = (c * h + y) * 4;
                let dst = row_dst + (x0 + c) * 4;
                buf[dst..dst + 4].copy_from_slice(&block[src..src + 4]);
            }
        }
        x0 += cols;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::TILE;
    use std::collections::BTreeSet;

    #[test]
    fn adjustment_serde_bounds_compile() {
        fn assert_round_trip_bounds<T: serde::Serialize + serde::de::DeserializeOwned>() {}
        assert_round_trip_bounds::<Adjustment>();
    }

    #[test]
    fn defaults_labels_and_identities() {
        let defaults = Adjustment::defaults();
        assert_eq!(defaults.len(), 10);
        let labels: BTreeSet<&str> = defaults.iter().map(Adjustment::label).collect();
        assert_eq!(labels.len(), 10);
        assert_eq!(defaults[0].label(), "Curves");
        assert_eq!(defaults[1].label(), "Levels");
        assert_eq!(defaults[2].label(), "Hue/Saturation");
        let identities: Vec<bool> = defaults.iter().map(Adjustment::is_identity).collect();
        assert_eq!(identities, vec![true, true, true, true, true, false, false, true, false, true]);
        let raster = test_gradient(23, 17);
        let before = raster.data().to_vec();
        for adj in defaults.iter().filter(|a| a.is_identity()) {
            let mut destructive = raster.clone();
            apply(&mut destructive, adj);
            assert_eq!(destructive.data(), &before[..], "apply changed for {}", adj.label());
            let mut bytes = before.clone();
            adj.compile().apply(&mut bytes);
            assert_eq!(bytes, before, "compiled changed for {}", adj.label());
        }
    }

    #[test]
    fn invert_twice_restores_original() {
        let mut raster = test_gradient(9, 7);
        let original = raster.data().to_vec();
        apply(&mut raster, &Adjustment::Invert);
        assert_ne!(raster.data(), &original[..]);
        for (i, px) in raster.data().as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(px[3], original[i * 4 + 3]);
        }
        apply(&mut raster, &Adjustment::Invert);
        assert_eq!(raster.data(), &original[..]);
    }

    #[test]
    fn levels_maps_endpoints_and_gamma() {
        let adj =
            Adjustment::Levels { in_black: 20, in_white: 220, gamma: 1.0, out_black: 10, out_white: 240 };
        let compiled = adj.compile();
        let mut bytes = Vec::with_capacity(256 * 4);
        for i in 0..=255u8 {
            bytes.extend_from_slice(&[i, i, i, 255]);
        }
        compiled.apply(&mut bytes);
        let value = |i: usize| bytes[i * 4];
        assert_eq!(value(0), 10);
        assert_eq!(value(20), 10);
        assert_eq!(value(219), 239);
        assert_eq!(value(220), 240);
        assert_eq!(value(255), 240);
        assert!((value(120) as i32 - 125).abs() <= 1);

        let gamma_adj =
            Adjustment::Levels { in_black: 0, in_white: 255, gamma: 2.0, out_black: 0, out_white: 255 };
        let mut gray = vec![128, 128, 128, 255];
        gamma_adj.compile().apply(&mut gray);
        assert!(gray[0] > 170);
    }

    #[test]
    fn hue_saturation_turns_red_into_green() {
        let adj = Adjustment::HueSaturation { hue: 120.0, saturation: 0.0, lightness: 0.0 };
        let mut raster = Raster::filled(1, 1, [255, 0, 0, 200]);
        apply(&mut raster, &adj);
        let px = raster.pixel(0, 0);
        assert!((px[0] as i32) <= 2, "red should be ~0, got {px:?}");
        assert!((px[1] as i32 - 255).abs() <= 2, "green should be ~255, got {px:?}");
        assert!((px[2] as i32) <= 2, "blue should be ~0, got {px:?}");
        assert_eq!(px[3], 200);

        let mut neg = Raster::filled(1, 1, [255, 0, 0, 255]);
        apply(&mut neg, &Adjustment::HueSaturation { hue: -120.0, saturation: 0.0, lightness: 0.0 });
        let px = neg.pixel(0, 0);
        assert!(px[2] > 250 && px[0] < 3 && px[1] < 3, "expected blue, got {px:?}");
    }

    #[test]
    fn threshold_uses_luma_and_keeps_alpha() {
        let adj = Adjustment::Threshold { level: 128 };
        let mut raster =
            Raster::from_rgba(3, 1, vec![200, 0, 0, 128, 0, 255, 0, 200, 240, 240, 240, 77]).unwrap();
        apply(&mut raster, &adj);
        assert_eq!(raster.pixel(0, 0), [0, 0, 0, 128]);
        assert_eq!(raster.pixel(1, 0), [255, 255, 255, 200]);
        assert_eq!(raster.pixel(2, 0), [255, 255, 255, 77]);
    }

    #[test]
    fn posterize_has_requested_number_of_levels() {
        let mut bytes = Vec::with_capacity(256 * 4);
        for i in 0..=255u8 {
            bytes.extend_from_slice(&[i, i, i, 255]);
        }
        Adjustment::Posterize { levels: 4 }.compile().apply(&mut bytes);
        let levels: BTreeSet<u8> = bytes.as_chunks::<4>().0.iter().map(|p| p[0]).collect();
        assert_eq!(levels.len(), 4);
        assert_eq!(levels, BTreeSet::from([0, 85, 170, 255]));

        let mut one = vec![12, 200, 99, 255];
        Adjustment::Posterize { levels: 1 }.compile().apply(&mut one);
        assert_eq!(&one[..3], &[0, 0, 0]);
    }

    #[test]
    fn curves_pass_through_control_points() {
        let adj = Adjustment::Curves { points: vec![(0.0, 0.0), (0.25, 0.5), (0.75, 0.5), (1.0, 1.0)] };
        let mut bytes = Vec::with_capacity(256 * 4);
        for i in 0..=255u8 {
            bytes.extend_from_slice(&[i, i, i, 255]);
        }
        adj.compile().apply(&mut bytes);
        let value = |i: usize| bytes[i * 4];
        assert_eq!(value(0), 0);
        assert_eq!(value(255), 255);
        assert!((value(64) as i32 - 128).abs() <= 3, "got {}", value(64));
        assert!((value(191) as i32 - 128).abs() <= 3, "got {}", value(191));
        // Monotone on the rising section.
        assert!(value(10) <= value(30) && value(30) <= value(60));
    }

    #[test]
    fn compiled_apply_and_bgra_match() {
        let adj = Adjustment::HueSaturation { hue: 60.0, saturation: 0.2, lightness: 0.1 };
        let compiled = adj.compile();
        let mut rgba = vec![200, 50, 20, 128, 10, 220, 90, 255, 77, 77, 77, 255, 1, 2, 3, 0];
        let mut bgra = rgba.clone();
        for px in bgra.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        compiled.apply(&mut rgba);
        compiled.apply_bgra(&mut bgra);
        for px in bgra.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        assert_eq!(rgba, bgra);
        assert_eq!(rgba[3], 128);
        assert_eq!(rgba[7], 255);
        assert_eq!(&rgba[12..16], &[1, 2, 3, 0]);
    }

    #[test]
    fn compiled_hue_sat_matches_scalar_on_many_pixels() {
        let adjustments = [
            Adjustment::HueSaturation { hue: 45.0, saturation: 0.4, lightness: 0.25 },
            Adjustment::HueSaturation { hue: -90.0, saturation: -0.5, lightness: -0.4 },
            Adjustment::HueSaturation { hue: 180.0, saturation: 1.0, lightness: 0.0 },
            Adjustment::HueSaturation { hue: 120.0, saturation: 0.0, lightness: 1.0 },
        ];
        let mut bytes = Vec::with_capacity(257 * 4);
        for i in 0..257u32 {
            let r = (i * 37 % 256) as u8;
            let g = (i * 71 % 256) as u8;
            let b = (i * 113 % 256) as u8;
            let a = if i % 29 == 0 { 0 } else { (i % 256) as u8 };
            bytes.extend_from_slice(&[r, g, b, a]);
        }
        for adj in &adjustments {
            let compiled = adj.compile();
            let mut expected = bytes.clone();
            for px in expected.as_chunks_mut::<4>().0 {
                let old = *px;
                *px = compiled.transform_pixel(old);
            }
            let mut actual = bytes.clone();
            compiled.apply(&mut actual);
            assert_eq!(actual, expected, "RGBA mismatch for {adj:?}");

            let mut bgra = bytes.clone();
            for px in bgra.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
            let mut bgra_expected = bgra.clone();
            for px in bgra_expected.as_chunks_mut::<4>().0 {
                let old = *px;
                *px = compiled.transform_pixel([old[2], old[1], old[0], old[3]]);
                px.swap(0, 2);
            }
            compiled.apply_bgra(&mut bgra);
            assert_eq!(bgra, bgra_expected, "BGRA mismatch for {adj:?}");
        }
    }

    #[test]
    fn other_adjustments_work_and_keep_alpha() {
        let base = Raster::from_rgba(
            4,
            1,
            vec![
                100, 150, 200, 111, //
                10, 20, 30, 222, //
                200, 50, 50, 255, //
                77, 77, 77, 0,
            ],
        )
        .unwrap();

        let mut gray = base.clone();
        apply(&mut gray, &Adjustment::BlackWhite);
        assert_eq!(gray.pixel(0, 0)[0], gray.pixel(0, 0)[1]);
        assert_eq!(gray.pixel(0, 0)[1], gray.pixel(0, 0)[2]);
        assert_eq!(gray.pixel(0, 0)[3], 111);

        let mut bright = base.clone();
        apply(&mut bright, &Adjustment::BrightnessContrast { brightness: 0.3, contrast: 0.0 });
        assert!(bright.pixel(0, 0)[0] > 100);
        assert_eq!(bright.pixel(0, 0)[3], 111);
        let mut dark = base.clone();
        apply(&mut dark, &Adjustment::BrightnessContrast { brightness: 0.0, contrast: 0.5 });
        assert!(dark.pixel(0, 0)[0] < 100);
        assert!(dark.pixel(2, 0)[0] > 200 || dark.pixel(2, 0)[0] == 255);

        let mut vivid = base.clone();
        apply(&mut vivid, &Adjustment::Vibrance { vibrance: 0.8, saturation: 0.0 });
        let before_spread = base.pixel(0, 0)[2] as i32 - base.pixel(0, 0)[0] as i32;
        let after_spread = vivid.pixel(0, 0)[2] as i32 - vivid.pixel(0, 0)[0] as i32;
        assert!(after_spread > before_spread);
        assert_eq!(vivid.pixel(0, 0)[3], 111);
        assert_eq!(vivid.pixel(3, 0), [77, 77, 77, 0]);

        let mut balanced = base.clone();
        apply(
            &mut balanced,
            &Adjustment::ColorBalance { shadows: [0.5, 0.0, 0.0], midtones: [0.0; 3], highlights: [0.0; 3] },
        );
        assert!(balanced.pixel(1, 0)[0] > 10 || balanced.pixel(1, 0)[0] == 255);
        assert_eq!(balanced.pixel(1, 0)[3], 222);
    }

    #[test]
    fn apply_bumps_only_changed_tiles() {
        let mut data = vec![0u8; (TILE * 2 * TILE * 4) as usize];
        for y in 0..TILE {
            for x in 0..TILE {
                let i = ((y * TILE * 2 + x) * 4) as usize;
                data[i..i + 4].copy_from_slice(&[100, 100, 100, 255]);
            }
        }
        let mut raster = Raster::from_rgba(TILE * 2, TILE, data).unwrap();
        let left_before = raster.tile_rev(0, 0);
        let right_before = raster.tile_rev(1, 0);
        apply(&mut raster, &Adjustment::Invert);
        assert!(raster.tile_rev(0, 0) > left_before);
        assert_eq!(raster.tile_rev(1, 0), right_before);
        assert_eq!(raster.pixel(0, 0), [155, 155, 155, 255]);
    }

    #[test]
    fn gaussian_blur_single_pixel_has_no_black_halo_and_spreads() {
        let mut data = vec![0u8; 31 * 31 * 4];
        let center = (15 * 31 + 15) * 4;
        data[center..center + 4].copy_from_slice(&[255, 0, 0, 255]);
        let mut raster = Raster::from_rgba(31, 31, data).unwrap();
        gaussian_blur(&mut raster, 3.0);
        assert!(raster.pixel(15, 15)[3] < 255);
        assert!(raster.pixel(18, 15)[3] > 0);
        let mut alpha_sum = 0u64;
        for y in 0..31 {
            for x in 0..31 {
                let px = raster.pixel(x, y);
                alpha_sum += px[3] as u64;
                if px[3] > 0 {
                    assert_eq!(px[0], 255, "pixel ({x},{y}) darkened to {px:?}");
                    assert_eq!(px[1], 0);
                    assert_eq!(px[2], 0);
                } else {
                    assert_eq!(px, [0, 0, 0, 0]);
                }
            }
        }
        assert!((alpha_sum as i64 - 255).abs() < 40, "alpha sum {alpha_sum}");
    }

    #[test]
    fn gaussian_blur_preserves_average_and_ignores_zero_radius() {
        let mut flat = Raster::filled(32, 32, [123, 45, 67, 255]);
        gaussian_blur(&mut flat, 4.0);
        for y in 0..32 {
            for x in 0..32 {
                let px = flat.pixel(x, y);
                assert!((px[0] as i32 - 123).abs() <= 1);
                assert!((px[1] as i32 - 45).abs() <= 1);
                assert!((px[2] as i32 - 67).abs() <= 1);
                assert_eq!(px[3], 255);
            }
        }
        let mut unchanged = test_gradient(20, 20);
        let before = unchanged.data().to_vec();
        gaussian_blur(&mut unchanged, 0.0);
        assert_eq!(unchanged.data(), &before[..]);
    }

    #[test]
    fn unsharp_mask_sharpens_edges_and_keeps_flat_images() {
        let mut flat = Raster::filled(16, 16, [80, 90, 100, 128]);
        gaussian_blur_flat_noop(&mut flat);
        unsharp_mask(&mut flat, 2.0, 1.5, 0);
        for y in 0..16 {
            for x in 0..16 {
                assert_eq!(flat.pixel(x, y), [80, 90, 100, 128]);
            }
        }

        let mut data = vec![0u8; 16 * 16 * 4];
        for y in 0..16 {
            for x in 0..16 {
                let v = if x < 8 { 100 } else { 160 };
                let i = (y * 16 + x) * 4;
                data[i..i + 4].copy_from_slice(&[v, v, v, 200]);
            }
        }
        let mut edge = Raster::from_rgba(16, 16, data).unwrap();
        let before = edge.data().to_vec();
        unsharp_mask(&mut edge, 2.0, 2.0, 255);
        assert_eq!(edge.data(), &before[..], "threshold 255 should skip");
        unsharp_mask(&mut edge, 2.0, 2.0, 0);
        assert_eq!(edge.pixel(0, 8)[3], 200);
        assert!(edge.pixel(7, 8)[0] < 100);
        assert!(edge.pixel(8, 8)[0] > 160);
    }

    fn gaussian_blur_flat_noop(raster: &mut Raster) {
        // A flat image should survive a Gaussian blur unchanged.
        let mut copy = raster.clone();
        gaussian_blur(&mut copy, 2.0);
        assert_eq!(copy.data(), raster.data());
        gaussian_blur(raster, 0.0);
    }

    #[test]
    fn noise_is_deterministic_and_monochrome_shares_delta() {
        let base = Raster::filled(16, 16, [128, 128, 128, 200]);
        let mut a = base.clone();
        let mut b = base.clone();
        add_noise(&mut a, 0.3, false, 42);
        add_noise(&mut b, 0.3, false, 42);
        assert_eq!(a.data(), b.data());
        assert_ne!(a.data(), base.data());
        let mut c = base.clone();
        add_noise(&mut c, 0.3, false, 43);
        assert_ne!(a.data(), c.data());
        for px in a.data().as_chunks::<4>().0 {
            assert_eq!(px[3], 200);
        }

        let gray = Raster::filled(8, 8, [128, 128, 128, 255]);
        let mut mono = gray.clone();
        add_noise(&mut mono, 0.1, true, 7);
        let mut changed = false;
        for px in mono.data().as_chunks::<4>().0 {
            let dr = px[0] as i32 - 128;
            let dg = px[1] as i32 - 128;
            let db = px[2] as i32 - 128;
            assert_eq!(dr, dg);
            assert_eq!(dg, db);
            if dr != 0 {
                changed = true;
            }
        }
        assert!(changed);

        let mut zero = gray.clone();
        add_noise(&mut zero, 0.0, false, 1);
        assert_eq!(zero.data(), gray.data());
    }

    #[test]
    fn pixelate_cells_are_uniform_and_averaged() {
        let mut data = vec![0u8; 8 * 8 * 4];
        for y in 0..8 {
            for x in 0..8 {
                let i = (y * 8 + x) * 4;
                let v = (x * 7 + y * 13) as u8;
                data[i..i + 4].copy_from_slice(&[v, v / 2, 200, 255]);
            }
        }
        let source = data.clone();
        let mut raster = Raster::from_rgba(8, 8, data).unwrap();
        pixelate(&mut raster, 4);
        for cy in 0..2u32 {
            for cx in 0..2u32 {
                let expected = raster.pixel(cx * 4, cy * 4);
                for y in cy * 4..cy * 4 + 4 {
                    for x in cx * 4..cx * 4 + 4 {
                        assert_eq!(raster.pixel(x, y), expected, "cell ({cx},{cy}) not uniform");
                    }
                }
                // Check green average roughly.
                let mut sum = 0u32;
                for y in cy * 4..cy * 4 + 4 {
                    for x in cx * 4..cx * 4 + 4 {
                        let i = ((y * 8 + x) * 4) as usize;
                        sum += source[i + 1] as u32;
                    }
                }
                let avg = (sum + 8) / 16;
                assert!((expected[1] as u32).abs_diff(avg) <= 1);
            }
        }
        let mut tiny = test_gradient(5, 5);
        let before = tiny.data().to_vec();
        pixelate(&mut tiny, 1);
        assert_eq!(tiny.data(), &before[..]);
    }

    #[test]
    fn motion_blur_spreads_along_angle_and_keeps_colour() {
        let mut data = vec![0u8; 31 * 31 * 4];
        for px in data.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[0, 0, 0, 255]);
        }
        for y in 0..31 {
            let i = (y * 31 + 15) * 4;
            data[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
        let mut raster = Raster::from_rgba(31, 31, data).unwrap();
        motion_blur(&mut raster, 0.0, 6.0);
        assert!(raster.pixel(17, 15)[0] > 0);
        assert_eq!(raster.pixel(25, 15)[0], 0);
        assert_eq!(raster.pixel(15, 15), raster.pixel(15, 5));
        assert_eq!(raster.pixel(15, 15)[3], 255);

        let mut red_data = vec![0u8; 21 * 21 * 4];
        let center = (10 * 21 + 10) * 4;
        red_data[center..center + 4].copy_from_slice(&[255, 0, 0, 255]);
        let mut red = Raster::from_rgba(21, 21, red_data).unwrap();
        motion_blur(&mut red, 0.0, 5.0);
        for y in 0..21 {
            for x in 0..21 {
                let px = red.pixel(x, y);
                if px[3] > 0 {
                    assert_eq!(px[0], 255);
                    assert_eq!(px[1], 0);
                    assert_eq!(px[2], 0);
                }
            }
        }
    }

    #[test]
    fn emboss_and_find_edges_apply_3x3_kernels_and_keep_alpha() {
        let mut flat = Raster::filled(5, 5, [100, 150, 200, 128]);
        emboss(&mut flat);
        for y in 0..5 {
            for x in 0..5 {
                assert_eq!(flat.pixel(x, y), [128, 128, 128, 128]);
            }
        }
        let mut flat_edges = Raster::filled(5, 5, [100, 150, 200, 128]);
        find_edges(&mut flat_edges);
        for y in 0..5 {
            for x in 0..5 {
                assert_eq!(flat_edges.pixel(x, y), [0, 0, 0, 128]);
            }
        }

        let mut data = vec![0u8; 5 * 5 * 4];
        for y in 0..5 {
            for x in 0..5 {
                let v = if x < 2 { 0 } else { 255 };
                let i = (y * 5 + x) * 4;
                data[i..i + 4].copy_from_slice(&[v, v, v, 200]);
            }
        }
        let mut edges = Raster::from_rgba(5, 5, data).unwrap();
        find_edges(&mut edges);
        assert_eq!(edges.pixel(0, 0), [0, 0, 0, 200]);
        assert!(edges.pixel(2, 2)[0] > 0);
        assert_eq!(edges.pixel(2, 2)[3], 200);
        assert_eq!(edges.pixel(2, 2)[0], edges.pixel(2, 2)[1]);
    }

    #[test]
    fn vignette_darkens_corners_and_keeps_center_and_alpha() {
        let mut raster = Raster::filled(21, 21, [200, 200, 200, 180]);
        vignette(&mut raster, 0.8, 0.5);
        assert_eq!(raster.pixel(10, 10), [200, 200, 200, 180]);
        let corner = raster.pixel(0, 0);
        assert!(corner[0] < 100);
        assert_eq!(corner[3], 180);

        let mut untouched = test_gradient(9, 9);
        let before = untouched.data().to_vec();
        vignette(&mut untouched, 0.0, 0.5);
        assert_eq!(untouched.data(), &before[..]);
    }

    #[test]
    fn histogram_counts_and_statistics() {
        let data = vec![
            0, 0, 0, 255, //
            255, 255, 255, 255, //
            100, 100, 100, 128, //
            50, 50, 50, 0, //
        ];
        let raster = Raster::from_rgba(4, 1, data).unwrap();
        let hist = histogram(&raster);
        assert_eq!(hist.pixels, 3);
        assert_eq!(hist.r[0], 1);
        assert_eq!(hist.r[100], 1);
        assert_eq!(hist.r[255], 1);
        assert_eq!(hist.r[50], 0);
        assert_eq!(hist.luma[100], 1);
        assert!((hist.mean(&hist.r) - 118.333).abs() < 0.05);
        assert_eq!(hist.median(&hist.r), 100);
        assert!(hist.std_dev(&hist.r) > 100.0);
        assert_eq!(hist.mean(&[0u32; 256]), 0.0);
        assert_eq!(hist.std_dev(&[0u32; 256]), 0.0);
        assert_eq!(hist.median(&[0u32; 256]), 0);

        let colored = Raster::from_rgba(3, 1, vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255]).unwrap();
        let ch = histogram(&colored);
        assert_eq!(ch.luma[54], 1);
        assert_eq!(ch.luma[182], 1);
        assert_eq!(ch.luma[18], 1);
    }

    #[test]
    fn auto_levels_clips_luma_tails() {
        let w = 1000u32;
        let mut data = vec![0u8; w as usize * 4];
        for i in 0..w {
            let v: u8 = if i < 5 {
                0
            } else if i >= 995 {
                255
            } else {
                (50 + ((i - 5) % 151)) as u8
            };
            let idx = i as usize * 4;
            data[idx..idx + 4].copy_from_slice(&[v, v, v, 255]);
        }
        let raster = Raster::from_rgba(w, 1, data).unwrap();
        let adj = auto_levels(&raster);
        match adj {
            Adjustment::Levels { in_black, in_white, gamma, out_black, out_white } => {
                assert_eq!(in_black, 50);
                assert_eq!(in_white, 200);
                assert!((gamma - 1.0).abs() < 1e-6);
                assert_eq!(out_black, 0);
                assert_eq!(out_white, 255);
            }
            other => panic!("expected Levels, got {other:?}"),
        }
        let mut stretched = raster.clone();
        apply(&mut stretched, &adj);
        assert_eq!(stretched.pixel(5, 0)[0], 0);
        assert_eq!(stretched.pixel(155, 0)[0], 255);

        let empty = Raster::new(4, 4);
        assert!(auto_levels(&empty).is_identity());
    }

    #[test]
    fn translate_keeps_size_and_fills_transparent() {
        let mut data = vec![0u8; 3 * 3 * 4];
        data[0..4].copy_from_slice(&[255, 0, 0, 255]);
        let raster = Raster::from_rgba(3, 3, data).unwrap();
        let moved = translate(&raster, 1, 2);
        assert_eq!((moved.width(), moved.height()), (3, 3));
        assert_eq!(moved.pixel(1, 2), [255, 0, 0, 255]);
        assert_eq!(moved.pixel(0, 0), [0, 0, 0, 0]);
        assert_eq!(moved.pixel(1, 1), [0, 0, 0, 0]);
        let gone = translate(&raster, -1, 0);
        assert_eq!((gone.width(), gone.height()), (3, 3));
        assert_eq!(gone.pixel(0, 0), [0, 0, 0, 0]);
        let far = translate(&raster, 100, -100);
        for y in 0..3 {
            for x in 0..3 {
                assert_eq!(far.pixel(x, y), [0, 0, 0, 0]);
            }
        }
    }

    #[test]
    fn crop_copies_region_and_clips() {
        let mut data = vec![0u8; 4 * 3 * 4];
        for y in 0..3u32 {
            for x in 0..4u32 {
                let i = ((y * 4 + x) * 4) as usize;
                data[i..i + 4].copy_from_slice(&[x as u8 * 10, y as u8 * 10, 5, 255]);
            }
        }
        let raster = Raster::from_rgba(4, 3, data).unwrap();
        let cropped = crop(&raster, 1, 1, 2, 2);
        assert_eq!((cropped.width(), cropped.height()), (2, 2));
        assert_eq!(cropped.pixel(0, 0), [10, 10, 5, 255]);
        assert_eq!(cropped.pixel(1, 0), [20, 10, 5, 255]);
        assert_eq!(cropped.pixel(0, 1), [10, 20, 5, 255]);
        assert_eq!(cropped.pixel(1, 1), [20, 20, 5, 255]);
        let clipped = crop(&raster, 3, 2, 10, 10);
        assert_eq!((clipped.width(), clipped.height()), (1, 1));
        assert_eq!(clipped.pixel(0, 0), [30, 20, 5, 255]);
        let outside = crop(&raster, 9, 9, 2, 2);
        assert_eq!((outside.width(), outside.height()), (0, 0));
    }

    #[test]
    fn resize_box_downscale_and_bilinear_upscale() {
        let mut data = vec![0u8; 4 * 4 * 4];
        for y in 0..4u32 {
            for x in 0..4u32 {
                let v = if x < 2 && y < 2 {
                    40
                } else if x >= 2 && y < 2 {
                    80
                } else if x < 2 {
                    120
                } else {
                    200
                };
                let i = ((y * 4 + x) * 4) as usize;
                data[i..i + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        let raster = Raster::from_rgba(4, 4, data).unwrap();
        let small = resize(&raster, 2, 2);
        assert_eq!((small.width(), small.height()), (2, 2));
        assert_eq!(small.pixel(0, 0), [40, 40, 40, 255]);
        assert_eq!(small.pixel(1, 0), [80, 80, 80, 255]);
        assert_eq!(small.pixel(0, 1), [120, 120, 120, 255]);
        assert_eq!(small.pixel(1, 1), [200, 200, 200, 255]);

        let large = resize(&raster, 8, 8);
        assert_eq!((large.width(), large.height()), (8, 8));
        assert_eq!(large.pixel(0, 0), [40, 40, 40, 255]);
        assert_eq!(large.pixel(7, 0), [80, 80, 80, 255]);
        assert_eq!(large.pixel(0, 7), [120, 120, 120, 255]);
        assert_eq!(large.pixel(7, 7), [200, 200, 200, 255]);
        for y in 0..8 {
            for x in 0..8 {
                let px = large.pixel(x, y);
                assert!(px[0] >= 40 && px[0] <= 200, "pixel ({x},{y}) {px:?}");
                assert_eq!(px[0], px[1]);
                assert_eq!(px[1], px[2]);
                assert_eq!(px[3], 255);
            }
        }

        // Premultiplied: transparent neighbours do not darken the result.
        let mixed = Raster::from_rgba(2, 1, vec![0, 0, 0, 0, 200, 100, 50, 255]).unwrap();
        let half = resize(&mixed, 1, 1);
        let px = half.pixel(0, 0);
        assert_eq!(px[0], 200);
        assert_eq!(px[1], 100);
        assert_eq!(px[2], 50);
        assert!((px[3] as i32 - 128).abs() <= 1);
    }

    #[test]
    fn flip_and_rotate_transform_pixels() {
        let raster = Raster::from_rgba(
            2,
            3,
            vec![
                1, 1, 1, 255, 2, 2, 2, 255, //
                3, 3, 3, 255, 4, 4, 4, 255, //
                5, 5, 5, 255, 6, 6, 6, 255,
            ],
        )
        .unwrap();

        let h = flip_horizontal(&raster);
        assert_eq!((h.width(), h.height()), (2, 3));
        assert_eq!(h.pixel(0, 0)[0], 2);
        assert_eq!(h.pixel(1, 0)[0], 1);
        assert_eq!(h.pixel(0, 2)[0], 6);

        let v = flip_vertical(&raster);
        assert_eq!((v.width(), v.height()), (2, 3));
        assert_eq!(v.pixel(0, 0)[0], 5);
        assert_eq!(v.pixel(1, 2)[0], 2);

        let cw = rotate_90(&raster, true);
        assert_eq!((cw.width(), cw.height()), (3, 2));
        assert_eq!(cw.pixel(2, 0)[0], 1);
        assert_eq!(cw.pixel(2, 1)[0], 2);
        assert_eq!(cw.pixel(0, 0)[0], 5);
        assert_eq!(cw.pixel(0, 1)[0], 6);

        let ccw = rotate_90(&raster, false);
        assert_eq!((ccw.width(), ccw.height()), (3, 2));
        assert_eq!(ccw.pixel(0, 1)[0], 1);
        assert_eq!(ccw.pixel(0, 0)[0], 2);
        assert_eq!(ccw.pixel(2, 1)[0], 5);
        assert_eq!(ccw.pixel(2, 0)[0], 6);

        let round_trip = rotate_90(&rotate_90(&rotate_90(&rotate_90(&raster, true), true), true), true);
        assert_eq!(round_trip.data(), raster.data());
    }

    #[test]
    fn thumbnail_fits_max_and_box_filters() {
        let w = 100u32;
        let h = 50u32;
        let mut data = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                data[i..i + 4].copy_from_slice(&[100, 150, 200, 255]);
            }
        }
        let raster = Raster::from_rgba(w, h, data).unwrap();
        let (tw, th, bytes) = thumbnail(&raster, 25);
        assert_eq!((tw, th), (25, 13));
        assert_eq!(bytes.len(), (tw * th * 4) as usize);
        for px in bytes.as_chunks::<4>().0 {
            assert_eq!(px, &[100, 150, 200, 255]);
        }

        let tall = Raster::filled(50, 100, [10, 20, 30, 255]);
        let (tw, th, _) = thumbnail(&tall, 10);
        assert_eq!((tw, th), (5, 10));

        let small = Raster::filled(8, 4, [1, 2, 3, 255]);
        let (sw, sh, small_bytes) = thumbnail(&small, 100);
        assert_eq!((sw, sh), (8, 4));
        assert_eq!(small_bytes, small.data());

        assert_eq!(thumbnail(&small, 0).0, 0);
    }

    #[test]
    #[ignore]
    fn timing_gaussian_blur_4000x3000_radius_20() {
        let mut raster = Raster::filled(4000, 3000, [120, 130, 140, 255]);
        let start = std::time::Instant::now();
        gaussian_blur(&mut raster, 20.0);
        let elapsed = start.elapsed();
        eprintln!("gaussian_blur 4000x3000 radius 20 took {elapsed:?}");
        assert_eq!(raster.pixel(100, 100)[3], 255);
        assert!(elapsed.as_secs_f32() < 10.0, "gaussian_blur too slow: {elapsed:?}");
    }

    fn test_gradient(width: u32, height: u32) -> Raster {
        let mut data = vec![0u8; width as usize * height as usize * 4];
        for y in 0..height {
            for x in 0..width {
                let i = ((y * width + x) * 4) as usize;
                data[i..i + 4].copy_from_slice(&[
                    (x * 17 + y * 5) as u8,
                    (y * 23 + x * 3) as u8,
                    (x * 7 + y * 11) as u8,
                    255,
                ]);
            }
        }
        Raster::from_rgba(width, height, data).unwrap()
    }
}
