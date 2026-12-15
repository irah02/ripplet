//! Prism's pixel engine: rasters, brushes, fills and layer compositing.

use std::sync::atomic::{AtomicU64, Ordering};

/// Size in pixels of a raster tile along each axis.
pub const TILE: u32 = 256;

/// RGBA8, straight (non-premultiplied) alpha.
pub type Color = [u8; 4];

/// Process-wide source of tile revision numbers.
static NEXT_REVISION: AtomicU64 = AtomicU64::new(1);

#[inline]
fn next_revision() -> u64 {
    NEXT_REVISION.fetch_add(1, Ordering::Relaxed)
}

#[inline]
fn clamp_unit(value: f32) -> f32 {
    if value.is_nan() { 0.0 } else { value.clamp(0.0, 1.0) }
}

/// Blend modes for layers and pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Blend {
    /// Standard source-over compositing.
    Normal,
    /// Multiplies source and destination colours.
    Multiply,
    /// Inverts the product of the inverses.
    Screen,
    /// Combines multiply and screen based on the destination.
    Overlay,
    /// Picks the darker channel.
    Darken,
    /// Picks the lighter channel.
    Lighten,
    /// Adds source and destination, clamping to white.
    Add,
    /// Absolute channel difference.
    Difference,
}

impl Blend {
    /// All blend modes, in display order.
    pub const ALL: [Blend; 8] = [
        Blend::Normal,
        Blend::Multiply,
        Blend::Screen,
        Blend::Overlay,
        Blend::Darken,
        Blend::Lighten,
        Blend::Add,
        Blend::Difference,
    ];

    /// Human-readable name of the blend mode.
    pub fn label(self) -> &'static str {
        match self {
            Blend::Normal => "Normal",
            Blend::Multiply => "Multiply",
            Blend::Screen => "Screen",
            Blend::Overlay => "Overlay",
            Blend::Darken => "Darken",
            Blend::Lighten => "Lighten",
            Blend::Add => "Add",
            Blend::Difference => "Difference",
        }
    }

    /// Stable lowercase identifier of the blend mode.
    pub fn id(self) -> &'static str {
        match self {
            Blend::Normal => "normal",
            Blend::Multiply => "multiply",
            Blend::Screen => "screen",
            Blend::Overlay => "overlay",
            Blend::Darken => "darken",
            Blend::Lighten => "lighten",
            Blend::Add => "add",
            Blend::Difference => "difference",
        }
    }

    /// Parses a blend mode from its lowercase [`Blend::id`].
    pub fn from_id(id: &str) -> Option<Blend> {
        match id {
            "normal" => Some(Blend::Normal),
            "multiply" => Some(Blend::Multiply),
            "screen" => Some(Blend::Screen),
            "overlay" => Some(Blend::Overlay),
            "darken" => Some(Blend::Darken),
            "lighten" => Some(Blend::Lighten),
            "add" => Some(Blend::Add),
            "difference" => Some(Blend::Difference),
            _ => None,
        }
    }
}

/// One brush stamp's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dab {
    /// Radius in pixels, at least 0.5.
    pub radius: f32,
    /// Blend factor 0..=1 within the dab.
    pub hardness: f32,
    /// Straight RGBA colour of the paint.
    pub color: Color,
    /// Opacity 0..=1 of a single dab.
    pub flow: f32,
    /// When true, erases alpha instead of painting.
    pub erase: bool,
}

/// A layer's pixels, with per-tile revision numbers for caching.
#[derive(Clone, Debug)]
pub struct Raster {
    width: u32,
    height: u32,
    data: Vec<u8>,
    tiles_x: u32,
    tiles_y: u32,
    revs: Vec<u64>,
}

impl Raster {
    fn from_data(width: u32, height: u32, data: Vec<u8>) -> Raster {
        debug_assert_eq!(data.len(), width as usize * height as usize * 4);
        let tiles_x = width.div_ceil(TILE);
        let tiles_y = height.div_ceil(TILE);
        let tile_count = tiles_x as usize * tiles_y as usize;
        let mut revs = Vec::with_capacity(tile_count);
        for _ in 0..tile_count {
            revs.push(next_revision());
        }
        Raster { width, height, data, tiles_x, tiles_y, revs }
    }

    /// Creates a fully transparent raster.
    pub fn new(width: u32, height: u32) -> Raster {
        let len = width as usize * height as usize * 4;
        Raster::from_data(width, height, vec![0; len])
    }

    /// Creates a raster filled with `color`.
    pub fn filled(width: u32, height: u32, color: Color) -> Raster {
        let len = width as usize * height as usize * 4;
        let mut data = vec![0u8; len];
        for px in data.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&color);
        }
        Raster::from_data(width, height, data)
    }

    /// Raster width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Raster height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Returns the pixel at `(x, y)`.
    ///
    /// # Panics
    ///
    /// Panics if `x` or `y` is out of bounds.
    pub fn pixel(&self, x: u32, y: u32) -> Color {
        assert!(x < self.width && y < self.height, "pixel ({x}, {y}) out of bounds");
        let i = (y as usize * self.width as usize + x as usize) * 4;
        [self.data[i], self.data[i + 1], self.data[i + 2], self.data[i + 3]]
    }

    /// The RGBA bytes, row-major from the top-left corner.
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Number of tiles along the horizontal axis.
    pub fn tiles_x(&self) -> u32 {
        self.tiles_x
    }

    /// Number of tiles along the vertical axis.
    pub fn tiles_y(&self) -> u32 {
        self.tiles_y
    }

    /// Revision of tile `(tx, ty)`.
    ///
    /// Every change to a tile's pixels gives it a fresh value from one global
    /// counter. Clones keep their revisions; later edits to either copy get new ones.
    ///
    /// # Panics
    ///
    /// Panics if `(tx, ty)` is not a valid tile coordinate.
    pub fn tile_rev(&self, tx: u32, ty: u32) -> u64 {
        assert!(tx < self.tiles_x && ty < self.tiles_y, "tile ({tx}, {ty}) out of bounds");
        self.revs[ty as usize * self.tiles_x as usize + tx as usize]
    }

    /// Wraps RGBA bytes (straight alpha). `None` if the length doesn't match.
    pub fn from_rgba(width: u32, height: u32, data: Vec<u8>) -> Option<Raster> {
        (data.len() == width as usize * height as usize * 4).then(|| Raster::from_data(width, height, data))
    }

    /// Edits the pixels of the rectangle `x0..x1`, `y0..y1` (clipped to the
    /// raster): `f(x, y, old)` returns the new colour, or `None` to leave the
    /// pixel. Only tiles whose pixels changed get new revisions.
    pub fn map_rect(
        &mut self,
        x0: i64,
        y0: i64,
        x1: i64,
        y1: i64,
        f: impl FnMut(u32, u32, Color) -> Option<Color>,
    ) {
        self.modify_rect(x0, y0, x1, y1, f);
    }

    /// Edits every pixel; see [`map_rect`](Self::map_rect).
    pub fn map_all(&mut self, f: impl FnMut(u32, u32, Color) -> Option<Color>) {
        let (w, h) = (self.width as i64, self.height as i64);
        self.modify_rect(0, 0, w, h, f);
    }

    /// Applies `f` to every pixel of the clipped rectangle and writes back the
    /// returned colour, bumping the revision of each tile that actually changed.
    fn modify_rect<F>(&mut self, x0: i64, y0: i64, x1: i64, y1: i64, mut f: F)
    where
        F: FnMut(u32, u32, Color) -> Option<Color>,
    {
        let width_i64 = self.width as i64;
        let height_i64 = self.height as i64;
        let x0 = x0.clamp(0, width_i64);
        let x1 = x1.clamp(0, width_i64);
        let y0 = y0.clamp(0, height_i64);
        let y1 = y1.clamp(0, height_i64);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let (x0, y0, x1, y1) = (x0 as u32, y0 as u32, x1 as u32, y1 as u32);
        let tx0 = x0 / TILE;
        let tx1 = (x1 - 1) / TILE;
        let ty0 = y0 / TILE;
        let ty1 = (y1 - 1) / TILE;
        let width = self.width as usize;
        let tiles_x = self.tiles_x as usize;
        for ty in ty0..=ty1 {
            let py0 = (ty * TILE).max(y0);
            let py1 = ty.saturating_add(1).saturating_mul(TILE).min(y1);
            for tx in tx0..=tx1 {
                let px0 = (tx * TILE).max(x0);
                let px1 = tx.saturating_add(1).saturating_mul(TILE).min(x1);
                let mut changed = false;
                {
                    let data = &mut self.data;
                    for y in py0..py1 {
                        let row = y as usize * width;
                        for x in px0..px1 {
                            let i = (row + x as usize) * 4;
                            let old = [data[i], data[i + 1], data[i + 2], data[i + 3]];
                            if let Some(new) = f(x, y, old)
                                && new != old
                            {
                                data[i..i + 4].copy_from_slice(&new);
                                changed = true;
                            }
                        }
                    }
                }
                if changed {
                    let ti = ty as usize * tiles_x + tx as usize;
                    self.revs[ti] = next_revision();
                }
            }
        }
    }

    /// Paints (or erases) one dab centred at `(cx, cy)`.
    ///
    /// Painting uses source-over; erasing lowers alpha. The dab is clipped to the
    /// raster and only changed tiles get new revisions.
    pub fn dab(&mut self, cx: f32, cy: f32, dab: &Dab) {
        if self.width == 0 || self.height == 0 || !cx.is_finite() || !cy.is_finite() {
            return;
        }
        if !dab.radius.is_finite() {
            return;
        }
        let radius = dab.radius.max(0.5);
        let hardness = clamp_unit(dab.hardness);
        let flow = clamp_unit(dab.flow);
        if flow <= 0.0 {
            return;
        }
        let erase = dab.erase;
        let color = dab.color;
        let r2 = radius * radius;
        let x0 = (cx - radius - 1.0).floor() as i64;
        let x1 = (cx + radius + 1.0).ceil() as i64;
        let y0 = (cy - radius - 1.0).floor() as i64;
        let y1 = (cy + radius + 1.0).ceil() as i64;
        self.modify_rect(x0, y0, x1, y1, |x, y, old| {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let dist2 = dx * dx + dy * dy;
            if dist2 >= r2 {
                return None;
            }
            let coverage = dab_mask(dist2.sqrt(), radius, hardness) * flow;
            if coverage <= 0.0 {
                return None;
            }
            let new = if erase {
                erase_pixel(old, coverage)
            } else {
                source_over_pixel(old, color, coverage, Blend::Normal)
            };
            if new == old { None } else { Some(new) }
        });
    }

    /// Places dabs from `from` to `to` every `spacing * radius` pixels.
    ///
    /// `spacing` is clamped to at least 0.05. `carry` holds the distance already
    /// travelled since the last dab; pass 0.0 at the start of a stroke and reuse
    /// the same variable for consecutive segments to keep spacing continuous.
    /// A zero-length first segment (`carry == 0.0` and `from == to`) places one dab.
    pub fn stroke_segment(
        &mut self,
        from: (f32, f32),
        to: (f32, f32),
        dab: &Dab,
        spacing: f32,
        carry: &mut f32,
    ) {
        if !from.0.is_finite() || !from.1.is_finite() || !to.0.is_finite() || !to.1.is_finite() {
            return;
        }
        if !dab.radius.is_finite() {
            return;
        }
        let radius = dab.radius.max(0.5);
        let spacing = if spacing.is_finite() { spacing.max(0.05) } else { 0.05 };
        let step = spacing * radius;
        if !step.is_finite() || step <= 0.0 {
            return;
        }
        if from.0 == to.0 && from.1 == to.1 {
            if *carry == 0.0 {
                self.dab(from.0, from.1, dab);
            }
            return;
        }
        let dx = to.0 - from.0;
        let dy = to.1 - from.1;
        let len = (dx * dx + dy * dy).sqrt();
        if !len.is_finite() || len <= 0.0 {
            return;
        }
        let mut carried = *carry;
        if !carried.is_finite() || carried < 0.0 {
            carried = 0.0;
        }
        if carried >= step {
            carried %= step;
        }
        let mut along = step - carried;
        let mut last_dab: Option<f32> = None;
        while along <= len {
            let t = along / len;
            self.dab(from.0 + dx * t, from.1 + dy * t, dab);
            last_dab = Some(along);
            along += step;
        }
        *carry = match last_dab {
            Some(last) => {
                let mut remaining = len - last;
                if remaining < 0.0 || remaining >= step {
                    remaining = remaining.rem_euclid(step);
                }
                remaining
            }
            None => {
                let total = carried + len;
                if total >= step { total % step } else { total }
            }
        };
    }

    /// Draws a hard, antialiased line of `width` pixels with round caps.
    pub fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32, color: Color) {
        if !from.0.is_finite()
            || !from.1.is_finite()
            || !to.0.is_finite()
            || !to.1.is_finite()
            || !width.is_finite()
            || width <= 0.0
            || color[3] == 0
        {
            return;
        }
        let half = width * 0.5;
        let margin = half + 1.0;
        let x0 = (from.0.min(to.0) - margin).floor() as i64;
        let x1 = (from.0.max(to.0) + margin).ceil() as i64;
        let y0 = (from.1.min(to.1) - margin).floor() as i64;
        let y1 = (from.1.max(to.1) + margin).ceil() as i64;
        let dx = to.0 - from.0;
        let dy = to.1 - from.1;
        let len2 = dx * dx + dy * dy;
        self.modify_rect(x0, y0, x1, y1, |x, y, old| {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let (qx, qy) = if len2 > 0.0 {
                let t = (((px - from.0) * dx + (py - from.1) * dy) / len2).clamp(0.0, 1.0);
                (px - (from.0 + dx * t), py - (from.1 + dy * t))
            } else {
                (px - from.0, py - from.1)
            };
            let dist = (qx * qx + qy * qy).sqrt();
            let coverage = (half + 0.5 - dist).clamp(0.0, 1.0);
            if coverage <= 0.0 {
                return None;
            }
            let new = source_over_pixel(old, color, coverage, Blend::Normal);
            if new == old { None } else { Some(new) }
        });
    }

    /// Source-over fills an axis-aligned rectangle.
    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        if !x.is_finite()
            || !y.is_finite()
            || !w.is_finite()
            || !h.is_finite()
            || w <= 0.0
            || h <= 0.0
            || color[3] == 0
        {
            return;
        }
        let x0 = (x - 0.5).ceil() as i64;
        let x1 = (x + w - 0.5).ceil() as i64;
        let y0 = (y - 0.5).ceil() as i64;
        let y1 = (y + h - 0.5).ceil() as i64;
        self.modify_rect(x0, y0, x1, y1, |_, _, old| {
            let new = source_over_pixel(old, color, 1.0, Blend::Normal);
            if new == old { None } else { Some(new) }
        });
    }

    /// Source-over fills an ellipse with an antialiased edge.
    pub fn fill_ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, color: Color) {
        if !cx.is_finite()
            || !cy.is_finite()
            || !rx.is_finite()
            || !ry.is_finite()
            || rx <= 0.0
            || ry <= 0.0
            || color[3] == 0
        {
            return;
        }
        let x0 = (cx - rx - 1.0).floor() as i64;
        let x1 = (cx + rx + 1.0).ceil() as i64;
        let y0 = (cy - ry - 1.0).floor() as i64;
        let y1 = (cy + ry + 1.0).ceil() as i64;
        let inv_x = 1.0 / rx;
        let inv_y = 1.0 / ry;
        self.modify_rect(x0, y0, x1, y1, |x, y, old| {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let nx = dx * inv_x;
            let ny = dy * inv_y;
            let q2 = nx * nx + ny * ny;
            let gx = nx * inv_x;
            let gy = ny * inv_y;
            let g = (gx * gx + gy * gy).sqrt();
            let coverage = if g <= 1e-12 {
                1.0
            } else {
                let q = q2.sqrt();
                let dist = q * (1.0 - q) / g;
                (dist + 0.5).clamp(0.0, 1.0)
            };
            if coverage <= 0.0 {
                return None;
            }
            let new = source_over_pixel(old, color, coverage, Blend::Normal);
            if new == old { None } else { Some(new) }
        });
    }

    /// Contiguous 4-connected flood fill from `(x, y)`.
    ///
    /// Replaces pixels whose every channel differs from the start pixel's by at
    /// most `tolerance`, iteratively. Returns the number of pixels changed.
    ///
    /// # Panics
    ///
    /// Panics if `(x, y)` is out of bounds.
    pub fn flood_fill(&mut self, x: u32, y: u32, color: Color, tolerance: u8) -> usize {
        assert!(x < self.width && y < self.height, "flood_fill seed ({x}, {y}) out of bounds");
        let width = self.width as usize;
        let height = self.height as usize;
        let tiles_x = self.tiles_x as usize;
        let tiles_y = self.tiles_y as usize;
        let data = &mut self.data;
        let seed_index = y as usize * width + x as usize;
        let si = seed_index * 4;
        let target = [data[si], data[si + 1], data[si + 2], data[si + 3]];
        if tolerance == 0 && target == color {
            return 0;
        }
        let mut visited = vec![false; width * height];
        let tile_count = tiles_x * tiles_y;
        let mut dirty = vec![false; tile_count];
        let mut dirty_list: Vec<usize> = Vec::new();
        let mut stack: Vec<(usize, usize)> = Vec::new();
        stack.push((x as usize, y as usize));
        let mut changed = 0usize;
        while let Some((sx, sy)) = stack.pop() {
            let row = sy * width;
            if visited[row + sx] {
                continue;
            }
            let seed_i = (row + sx) * 4;
            let seed_c = [data[seed_i], data[seed_i + 1], data[seed_i + 2], data[seed_i + 3]];
            if !color_within(seed_c, target, tolerance) {
                continue;
            }
            let mut left = sx;
            while left > 0 {
                let idx = row + left - 1;
                if visited[idx] {
                    break;
                }
                let i = idx * 4;
                let c = [data[i], data[i + 1], data[i + 2], data[i + 3]];
                if !color_within(c, target, tolerance) {
                    break;
                }
                left -= 1;
            }
            let mut right = sx;
            while right + 1 < width {
                let idx = row + right + 1;
                if visited[idx] {
                    break;
                }
                let i = idx * 4;
                let c = [data[i], data[i + 1], data[i + 2], data[i + 3]];
                if !color_within(c, target, tolerance) {
                    break;
                }
                right += 1;
            }
            let ty = sy / TILE as usize;
            for px in left..=right {
                let idx = row + px;
                visited[idx] = true;
                let i = idx * 4;
                let old = [data[i], data[i + 1], data[i + 2], data[i + 3]];
                if old != color {
                    data[i..i + 4].copy_from_slice(&color);
                    changed += 1;
                    let ti = ty * tiles_x + px / TILE as usize;
                    if !dirty[ti] {
                        dirty[ti] = true;
                        dirty_list.push(ti);
                    }
                }
            }
            let neighbours = [sy.checked_sub(1), if sy + 1 < height { Some(sy + 1) } else { None }];
            for ny in neighbours.into_iter().flatten() {
                let nrow = ny * width;
                let mut px = left;
                while px <= right {
                    let idx = nrow + px;
                    if !visited[idx] {
                        let i = idx * 4;
                        let c = [data[i], data[i + 1], data[i + 2], data[i + 3]];
                        if color_within(c, target, tolerance) {
                            stack.push((px, ny));
                            px += 1;
                            while px <= right {
                                let idx2 = nrow + px;
                                if visited[idx2] {
                                    break;
                                }
                                let i2 = idx2 * 4;
                                let c2 = [data[i2], data[i2 + 1], data[i2 + 2], data[i2 + 3]];
                                if !color_within(c2, target, tolerance) {
                                    break;
                                }
                                px += 1;
                            }
                            continue;
                        }
                    }
                    px += 1;
                }
            }
        }
        for ti in dirty_list {
            self.revs[ti] = next_revision();
        }
        changed
    }

    /// Source-over paints a linear gradient over the whole raster.
    ///
    /// `t` is the projection of each pixel centre onto `from` -> `to`, clamped to
    /// 0..=1. Stops are sorted by position and interpolated linearly in RGBA.
    pub fn linear_gradient(&mut self, from: (f32, f32), to: (f32, f32), stops: &[(f32, Color)]) {
        if !from.0.is_finite() || !from.1.is_finite() || !to.0.is_finite() || !to.1.is_finite() {
            return;
        }
        let mut sorted: Vec<(f32, Color)> = stops
            .iter()
            .copied()
            .filter(|(p, _)| p.is_finite())
            .map(|(p, c)| (p.clamp(0.0, 1.0), c))
            .collect();
        if sorted.is_empty() {
            return;
        }
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
        let dx = to.0 - from.0;
        let dy = to.1 - from.1;
        let denom = dx * dx + dy * dy;
        let width = self.width as i64;
        let height = self.height as i64;
        self.modify_rect(0, 0, width, height, |x, y, old| {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let t = if denom > 0.0 {
                (((px - from.0) * dx + (py - from.1) * dy) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let c = sample_stops(&sorted, t);
            let new = source_over_pixel(old, c, 1.0, Blend::Normal);
            if new == old { None } else { Some(new) }
        });
    }

    /// Maps the R, G and B channels through `lut`, leaving alpha unchanged.
    pub fn apply_lut(&mut self, lut: &[u8; 256]) {
        let width = self.width as i64;
        let height = self.height as i64;
        self.modify_rect(0, 0, width, height, |_, _, old| {
            let new = [lut[old[0] as usize], lut[old[1] as usize], lut[old[2] as usize], old[3]];
            if new == old { None } else { Some(new) }
        });
    }

    /// Composites `src` (same size) onto this raster with source-over at `opacity`
    /// and `blend`.
    ///
    /// # Panics
    ///
    /// Panics if the two rasters do not have the same dimensions.
    pub fn merge_from(&mut self, src: &Raster, opacity: f32, blend: Blend) {
        assert_eq!(self.width, src.width, "merge_from width mismatch");
        assert_eq!(self.height, src.height, "merge_from height mismatch");
        let opacity = clamp_unit(opacity);
        if opacity <= 0.0 {
            return;
        }
        let src_data = src.data();
        let width = self.width as usize;
        let height = self.height as i64;
        let width_i64 = self.width as i64;
        self.modify_rect(0, 0, width_i64, height, |x, y, old| {
            let i = (y as usize * width + x as usize) * 4;
            let s = [src_data[i], src_data[i + 1], src_data[i + 2], src_data[i + 3]];
            if s[3] == 0 {
                return None;
            }
            let new = source_over_pixel(old, s, opacity, blend);
            if new == old { None } else { Some(new) }
        });
    }

    /// Encodes the raster as RGBA PNG bytes.
    pub fn to_png(&self) -> Vec<u8> {
        if self.width == 0 || self.height == 0 {
            return Vec::new();
        }
        let mut out = Vec::new();
        let encoder = image::codecs::png::PngEncoder::new(&mut out);
        image::ImageEncoder::write_image(
            encoder,
            &self.data,
            self.width,
            self.height,
            image::ExtendedColorType::Rgba8,
        )
        .expect("failed to encode PNG");
        out
    }

    /// Decodes PNG, JPEG or WebP bytes into an RGBA raster.
    pub fn from_image_bytes(bytes: &[u8]) -> Result<Raster, String> {
        let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
        let rgba = img.to_rgba8();
        let (width, height) = rgba.dimensions();
        Ok(Raster::from_data(width, height, rgba.into_raw()))
    }

    /// Returns `(transparent pixels, opaque pixels, mean RGBA)`. The mean is
    /// over the pixels that aren't fully transparent (what was painted), each
    /// channel rounded; `[0, 0, 0, 0]` for an empty layer.
    pub fn stats(&self) -> (usize, usize, Color) {
        let mut transparent = 0usize;
        let mut opaque = 0usize;
        let mut sums = [0u64; 4];
        let mut count = 0usize;
        for px in self.data.as_chunks::<4>().0 {
            if px[3] == 0 {
                transparent += 1;
                continue;
            } else if px[3] == 255 {
                opaque += 1;
            }
            sums[0] += px[0] as u64;
            sums[1] += px[1] as u64;
            sums[2] += px[2] as u64;
            sums[3] += px[3] as u64;
            count += 1;
        }
        if count == 0 {
            return (transparent, opaque, [0, 0, 0, 0]);
        }
        let mean = std::array::from_fn(|i| (sums[i] as f64 / count as f64).round() as u8);
        (transparent, opaque, mean)
    }
}

/// A layer as the compositor sees it (bottom layer first in slices).
#[derive(Clone, Copy)]
pub struct LayerView<'a> {
    /// Pixels of this layer (empty, 0×0, for an adjustment layer).
    pub raster: &'a Raster,
    /// Layer opacity 0..=1.
    pub opacity: f32,
    /// How this layer blends with what is below it.
    pub blend: Blend,
    /// Whether the layer is shown.
    pub visible: bool,
    /// For an adjustment layer: the adjustment, applied to everything below
    /// it (mixed in by `opacity`). Its `raster` is then ignored.
    pub adjust: Option<&'a crate::filters::Compiled>,
}

/// What's under the bottom layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Backdrop {
    /// 8px light/dark grey checkerboard aligned to the image pixel grid, opaque.
    Checker,
    /// A single solid colour.
    Solid(Color),
    /// Fully transparent backdrop.
    Transparent,
}

/// The image size: that of the first layer with pixels.
fn image_size(layers: &[LayerView]) -> Option<(u32, u32)> {
    layers
        .iter()
        .find(|l| l.adjust.is_none() && l.raster.width() > 0)
        .map(|l| (l.raster.width(), l.raster.height()))
}

/// Composites `layers` over transparency into `out` (straight-alpha RGBA),
/// for the `w`×`h` region at (`x0`, `y0`) of the image.
fn composite_region(layers: &[LayerView], out: &mut [u8], x0: u32, y0: u32, w: u32, h: u32) {
    let mut adjusted: Vec<u8> = Vec::new();
    for layer in layers {
        if !layer.visible {
            continue;
        }
        let opacity = clamp_unit(layer.opacity);
        if opacity <= 0.0 {
            continue;
        }
        if let Some(adjust) = layer.adjust {
            // Adjust what's below, then mix it in by the layer's opacity.
            adjusted.clear();
            adjusted.extend_from_slice(out);
            adjust.apply(&mut adjusted);
            if opacity >= 1.0 {
                out.copy_from_slice(&adjusted);
            } else {
                let k = (opacity * 256.0) as u32;
                for (o, a) in out.as_chunks_mut::<4>().0.iter_mut().zip(adjusted.as_chunks::<4>().0) {
                    for c in 0..3 {
                        o[c] = ((o[c] as u32 * (256 - k) + a[c] as u32 * k) >> 8) as u8;
                    }
                }
            }
            continue;
        }
        let raster = layer.raster;
        if raster.width() < x0 + w || raster.height() < y0 + h {
            continue;
        }
        let rw = raster.width() as usize;
        let data = raster.data();
        for ly in 0..h as usize {
            let src_row = (y0 as usize + ly) * rw + x0 as usize;
            let out_row = ly * w as usize;
            for lx in 0..w as usize {
                let si = (src_row + lx) * 4;
                let src = [data[si], data[si + 1], data[si + 2], data[si + 3]];
                if src[3] == 0 {
                    continue;
                }
                let oi = (out_row + lx) * 4;
                let dst = [out[oi], out[oi + 1], out[oi + 2], out[oi + 3]];
                let new = source_over_pixel(dst, src, opacity, layer.blend);
                if new != dst {
                    out[oi..oi + 4].copy_from_slice(&new);
                }
            }
        }
    }
}

/// Composites tile `(tx, ty)` of `layers` (all the same size), bottom first, over
/// `backdrop`.
///
/// Returns `(width, height, BGRA bytes, straight alpha)`. Edge tiles are smaller
/// than [`TILE`]. Invisible layers and opacity-0 layers are skipped.
pub fn composite_tile(layers: &[LayerView], backdrop: Backdrop, tx: u32, ty: u32) -> (u32, u32, Vec<u8>) {
    let Some((image_w, image_h)) = image_size(layers) else {
        return (0, 0, Vec::new());
    };
    let origin_x = tx.saturating_mul(TILE);
    let origin_y = ty.saturating_mul(TILE);
    if origin_x >= image_w || origin_y >= image_h {
        return (0, 0, Vec::new());
    }
    let tile_w = TILE.min(image_w - origin_x);
    let tile_h = TILE.min(image_h - origin_y);
    let mut out = vec![0u8; tile_w as usize * tile_h as usize * 4];
    composite_region(layers, &mut out, origin_x, origin_y, tile_w, tile_h);
    // The backdrop goes under the image last, so adjustments never touch it.
    if backdrop != Backdrop::Transparent {
        for ly in 0..tile_h {
            let gy = origin_y + ly;
            for lx in 0..tile_w {
                let i = (ly as usize * tile_w as usize + lx as usize) * 4;
                let px = [out[i], out[i + 1], out[i + 2], out[i + 3]];
                if px[3] == 255 {
                    continue;
                }
                let under = match backdrop {
                    Backdrop::Checker if ((origin_x + lx) / 8 + gy / 8).is_multiple_of(2) => {
                        [204, 204, 204, 255]
                    }
                    Backdrop::Checker => [153, 153, 153, 255],
                    Backdrop::Solid(c) => c,
                    Backdrop::Transparent => unreachable!(),
                };
                let new = if px[3] == 0 { under } else { source_over_pixel(under, px, 1.0, Blend::Normal) };
                out[i..i + 4].copy_from_slice(&new);
            }
        }
    }
    for px in out.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    (tile_w, tile_h, out)
}

/// Flattens all visible layers (and adjustments) into one raster over a
/// transparent backdrop.
pub fn flatten(layers: &[LayerView]) -> Raster {
    let Some((width, height)) = image_size(layers) else {
        return Raster::new(0, 0);
    };
    let mut data = vec![0u8; width as usize * height as usize * 4];
    composite_region(layers, &mut data, 0, 0, width, height);
    Raster::from_data(width, height, data)
}

/// Builds a 256-entry lookup table from a tone curve `0..=1 -> 0..=1`.
pub fn lut_from(f: impl Fn(f32) -> f32) -> [u8; 256] {
    let mut lut = [0u8; 256];
    for (i, entry) in lut.iter_mut().enumerate() {
        let input = i as f32 / 255.0;
        let output = f(input);
        let output = if output.is_nan() { 0.0 } else { output.clamp(0.0, 1.0) };
        *entry = (output * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    lut
}

#[inline]
fn dab_mask(dist: f32, radius: f32, hardness: f32) -> f32 {
    if dist >= radius {
        return 0.0;
    }
    if hardness >= 1.0 {
        return (radius - dist).clamp(0.0, 1.0);
    }
    let inner = radius * hardness;
    if dist <= inner {
        1.0
    } else {
        let t = (dist - inner) / (radius - inner);
        (1.0 - t).clamp(0.0, 1.0)
    }
}

#[inline]
fn erase_pixel(dst: Color, coverage: f32) -> Color {
    let factor = (1.0 - coverage).clamp(0.0, 1.0);
    let alpha = (dst[3] as f32 * factor).round() as u8;
    [dst[0], dst[1], dst[2], alpha]
}

#[inline]
fn color_within(a: Color, b: Color, tolerance: u8) -> bool {
    a[0].abs_diff(b[0]) <= tolerance
        && a[1].abs_diff(b[1]) <= tolerance
        && a[2].abs_diff(b[2]) <= tolerance
        && a[3].abs_diff(b[3]) <= tolerance
}

#[inline]
fn blend_channel(blend: Blend, s: f32, d: f32) -> f32 {
    match blend {
        Blend::Normal => s,
        Blend::Multiply => s * d,
        Blend::Screen => s + d - s * d,
        Blend::Overlay => {
            if d <= 0.5 {
                2.0 * s * d
            } else {
                1.0 - 2.0 * (1.0 - s) * (1.0 - d)
            }
        }
        Blend::Darken => s.min(d),
        Blend::Lighten => s.max(d),
        Blend::Add => (s + d).min(1.0),
        Blend::Difference => (s - d).abs(),
    }
}

#[inline]
fn blend_over_component(
    blend: Blend,
    source: u8,
    destination: u8,
    src_alpha: f32,
    dst_alpha: f32,
    inv_out_alpha: f32,
) -> u8 {
    let s = source as f32 / 255.0;
    let d = destination as f32 / 255.0;
    let b = blend_channel(blend, s, d);
    let co =
        (src_alpha * (1.0 - dst_alpha) * s + src_alpha * dst_alpha * b + (1.0 - src_alpha) * dst_alpha * d)
            * inv_out_alpha;
    (co.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[inline]
fn source_over_pixel(dst: Color, src: Color, opacity: f32, blend: Blend) -> Color {
    let src_alpha = (src[3] as f32 / 255.0) * clamp_unit(opacity);
    if src_alpha <= 0.0 {
        return dst;
    }
    if dst[3] == 0 {
        let alpha = (src_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        if alpha == 0 {
            return [0, 0, 0, 0];
        }
        return [src[0], src[1], src[2], alpha];
    }
    if blend == Blend::Normal && src_alpha >= 1.0 {
        return [src[0], src[1], src[2], 255];
    }
    let dst_alpha = dst[3] as f32 / 255.0;
    let out_alpha = src_alpha + dst_alpha * (1.0 - src_alpha);
    if out_alpha <= 0.0 {
        return [0, 0, 0, 0];
    }
    let inv_out_alpha = 1.0 / out_alpha;
    [
        blend_over_component(blend, src[0], dst[0], src_alpha, dst_alpha, inv_out_alpha),
        blend_over_component(blend, src[1], dst[1], src_alpha, dst_alpha, inv_out_alpha),
        blend_over_component(blend, src[2], dst[2], src_alpha, dst_alpha, inv_out_alpha),
        (out_alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

#[inline]
fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    std::array::from_fn(|i| {
        let value = a[i] as f32 + (b[i] as f32 - a[i] as f32) * t;
        value.round().clamp(0.0, 255.0) as u8
    })
}

fn sample_stops(stops: &[(f32, Color)], t: f32) -> Color {
    let first = stops[0];
    if t <= first.0 {
        return first.1;
    }
    let last = stops[stops.len() - 1];
    if t >= last.0 {
        return last.1;
    }
    for pair in stops.windows(2) {
        let (p0, c0) = pair[0];
        let (p1, c1) = pair[1];
        if t <= p1 {
            let span = p1 - p0;
            if span <= 0.0 {
                return c1;
            }
            let blend = ((t - p0) / span).clamp(0.0, 1.0);
            return lerp_color(c0, c1, blend);
        }
    }
    last.1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_ids_round_trip() {
        assert_eq!(Blend::ALL.len(), 8);
        for (i, blend) in Blend::ALL.iter().copied().enumerate() {
            assert_eq!(Blend::from_id(blend.id()), Some(blend));
            assert!(!blend.label().is_empty());
            assert!(blend.id().chars().all(|c| c.is_ascii_lowercase()));
            assert_eq!(Blend::ALL[i], blend);
        }
        assert_eq!(Blend::ALL[0], Blend::Normal);
        assert_eq!(Blend::ALL[7], Blend::Difference);
        assert_eq!(Blend::from_id("unknown"), None);
    }

    #[test]
    fn normal_half_over_white_is_mid_grey() {
        let mut dst = Raster::filled(4, 4, [255, 255, 255, 255]);
        let src = Raster::filled(4, 4, [0, 0, 0, 255]);
        dst.merge_from(&src, 0.5, Blend::Normal);
        let px = dst.pixel(2, 2);
        assert_eq!(px[3], 255);
        for c in &px[..3] {
            assert!((127..=128).contains(c), "expected mid grey, got {px:?}");
        }
    }

    #[test]
    fn blend_modes_match_formula() {
        fn expected_channel(blend: Blend, source: u8, dest: u8) -> f32 {
            let s = source as f32 / 255.0;
            let d = dest as f32 / 255.0;
            match blend {
                Blend::Normal => s,
                Blend::Multiply => s * d,
                Blend::Screen => s + d - s * d,
                Blend::Overlay => {
                    if d <= 0.5 {
                        2.0 * s * d
                    } else {
                        1.0 - 2.0 * (1.0 - s) * (1.0 - d)
                    }
                }
                Blend::Darken => s.min(d),
                Blend::Lighten => s.max(d),
                Blend::Add => (s + d).min(1.0),
                Blend::Difference => (s - d).abs(),
            }
        }
        let dst_color = [200u8, 100, 50, 255];
        let src_color = [80u8, 180, 240, 255];
        for blend in Blend::ALL {
            let mut dst = Raster::filled(2, 2, dst_color);
            let src = Raster::filled(2, 2, src_color);
            dst.merge_from(&src, 1.0, blend);
            let got = dst.pixel(0, 0);
            for (channel, (&s, &d)) in src_color[..3].iter().zip(&dst_color[..3]).enumerate() {
                let expected = (expected_channel(blend, s, d).clamp(0.0, 1.0) * 255.0).round() as i32;
                let actual = got[channel] as i32;
                assert!(
                    (actual - expected).abs() <= 1,
                    "blend {:?} channel {}: got {actual}, expected {expected}",
                    blend,
                    channel
                );
            }
            assert_eq!(got[3], 255);
        }

        // A translucent pair exercising the general compositing formula.
        let dst_color = [120u8, 200, 40, 180];
        let src_color = [90u8, 60, 240, 200];
        let opacity = 0.75f32;
        for blend in Blend::ALL {
            let mut dst = Raster::filled(1, 1, dst_color);
            let src = Raster::filled(1, 1, src_color);
            dst.merge_from(&src, opacity, blend);
            let got = dst.pixel(0, 0);
            let src_alpha = src_color[3] as f32 / 255.0 * opacity;
            let dst_alpha = dst_color[3] as f32 / 255.0;
            let out_alpha = src_alpha + dst_alpha * (1.0 - src_alpha);
            for (channel, (&s, &d)) in src_color[..3].iter().zip(&dst_color[..3]).enumerate() {
                let sf = s as f32 / 255.0;
                let df = d as f32 / 255.0;
                let b = expected_channel(blend, s, d);
                let co = (src_alpha * (1.0 - dst_alpha) * sf
                    + src_alpha * dst_alpha * b
                    + (1.0 - src_alpha) * dst_alpha * df)
                    / out_alpha;
                let expected = (co.clamp(0.0, 1.0) * 255.0).round() as i32;
                let actual = got[channel] as i32;
                assert!(
                    (actual - expected).abs() <= 1,
                    "translucent blend {:?} channel {}: got {actual}, expected {expected}",
                    blend,
                    channel
                );
            }
            let expected_alpha = (out_alpha * 255.0).round() as i32;
            assert!((got[3] as i32 - expected_alpha).abs() <= 1);
        }
    }

    #[test]
    fn dab_paints_center_clips_and_erases() {
        let mut raster = Raster::new(32, 32);
        let dab = Dab { radius: 5.0, hardness: 1.0, color: [255, 0, 0, 255], flow: 1.0, erase: false };
        raster.dab(16.0, 16.0, &dab);
        assert_eq!(raster.pixel(16, 16), [255, 0, 0, 255]);
        assert_eq!(raster.pixel(0, 0), [0, 0, 0, 0]);
        assert_eq!(raster.pixel(16, 24), [0, 0, 0, 0]);
        assert_eq!(raster.pixel(24, 16), [0, 0, 0, 0]);

        // Painting at the edge is clipped without panicking.
        raster.dab(0.0, 0.0, &dab);
        assert_eq!(raster.pixel(0, 0), [255, 0, 0, 255]);

        let erase = Dab { radius: 5.0, hardness: 1.0, color: [0, 0, 0, 0], flow: 1.0, erase: true };
        let before = raster.pixel(16, 16)[3];
        raster.dab(16.0, 16.0, &erase);
        assert!(raster.pixel(16, 16)[3] < before);

        let mut exact = Raster::new(8, 8);
        let semi = Dab { radius: 3.0, hardness: 1.0, color: [10, 20, 30, 128], flow: 1.0, erase: false };
        exact.dab(4.0, 4.0, &semi);
        assert_eq!(exact.pixel(4, 4), [10, 20, 30, 128]);
    }

    #[test]
    fn tile_revisions_bump_only_changed_tiles() {
        let mut raster = Raster::new(TILE * 2, TILE);
        let initial_left = raster.tile_rev(0, 0);
        let initial_right = raster.tile_rev(1, 0);
        let dab = Dab { radius: 10.0, hardness: 1.0, color: [255, 255, 255, 255], flow: 1.0, erase: false };
        raster.dab(100.0, 100.0, &dab);
        let left_after = raster.tile_rev(0, 0);
        assert!(left_after > initial_left);
        assert_eq!(raster.tile_rev(1, 0), initial_right);

        raster.dab(120.0, 100.0, &dab);
        assert!(raster.tile_rev(0, 0) > left_after);

        // A dab spanning the tile boundary bumps both tiles.
        let mut spanning = Raster::new(TILE * 2, TILE);
        let span_left = spanning.tile_rev(0, 0);
        let span_right = spanning.tile_rev(1, 0);
        let wide = Dab { radius: 16.0, hardness: 1.0, color: [1, 2, 3, 255], flow: 1.0, erase: false };
        spanning.dab(TILE as f32, 100.0, &wide);
        assert!(spanning.tile_rev(0, 0) > span_left);
        assert!(spanning.tile_rev(1, 0) > span_right);

        let mut clone = raster.clone();
        let original_left = raster.tile_rev(0, 0);
        let original_right = raster.tile_rev(1, 0);
        assert_eq!(clone.tile_rev(0, 0), original_left);
        assert_eq!(clone.tile_rev(1, 0), original_right);
        clone.dab(300.0, 100.0, &dab);
        assert!(clone.tile_rev(1, 0) > original_right);
        assert_eq!(clone.tile_rev(0, 0), original_left);
        assert_eq!(raster.tile_rev(0, 0), original_left);
        assert_eq!(raster.tile_rev(1, 0), original_right);

        let clone_right = clone.tile_rev(1, 0);
        raster.dab(50.0, 100.0, &dab);
        assert!(raster.tile_rev(0, 0) > original_left);
        assert_ne!(raster.tile_rev(0, 0), clone.tile_rev(0, 0));
        assert_eq!(clone.tile_rev(1, 0), clone_right);
    }

    #[test]
    fn stroke_segment_spacing_and_split_equivalence() {
        let dab = Dab { radius: 10.0, hardness: 1.0, color: [255, 255, 255, 255], flow: 1.0, erase: false };

        // A zero-length first segment places a single dab.
        let mut click = Raster::new(32, 32);
        let mut click_carry = 0.0;
        click.stroke_segment((16.0, 16.0), (16.0, 16.0), &dab, 0.25, &mut click_carry);
        assert_eq!(click.pixel(16, 16), [255, 255, 255, 255]);

        let mut whole = Raster::new(130, 100);
        let mut carry = 0.0;
        whole.stroke_segment((10.0, 50.0), (110.0, 50.0), &dab, 0.25, &mut carry);
        for x in 10..=110 {
            assert_eq!(whole.pixel(x, 50)[3], 255, "gap at x={x}");
        }

        let mut split = Raster::new(130, 100);
        let mut split_carry = 0.0;
        split.stroke_segment((10.0, 50.0), (60.0, 50.0), &dab, 0.25, &mut split_carry);
        split.stroke_segment((60.0, 50.0), (110.0, 50.0), &dab, 0.25, &mut split_carry);
        assert_eq!(whole.data(), split.data());
    }

    #[test]
    fn flood_fill_regions_and_tolerance() {
        let mut raster = Raster::filled(10, 10, [0, 0, 0, 255]);
        raster.fill_rect(5.0, 0.0, 5.0, 10.0, [255, 255, 255, 255]);
        let changed = raster.flood_fill(0, 0, [255, 0, 0, 255], 0);
        assert_eq!(changed, 50);
        assert_eq!(raster.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(raster.pixel(4, 9), [255, 0, 0, 255]);
        assert_eq!(raster.pixel(5, 9), [255, 255, 255, 255]);
        assert_eq!(raster.pixel(9, 0), [255, 255, 255, 255]);

        let mut tolerant = Raster::new(3, 1);
        tolerant.fill_rect(0.0, 0.0, 1.0, 1.0, [100, 100, 100, 255]);
        tolerant.fill_rect(1.0, 0.0, 1.0, 1.0, [120, 120, 120, 255]);
        tolerant.fill_rect(2.0, 0.0, 1.0, 1.0, [200, 200, 200, 255]);
        let changed = tolerant.flood_fill(0, 0, [0, 255, 0, 255], 30);
        assert_eq!(changed, 2);
        assert_eq!(tolerant.pixel(0, 0), [0, 255, 0, 255]);
        assert_eq!(tolerant.pixel(1, 0), [0, 255, 0, 255]);
        assert_eq!(tolerant.pixel(2, 0), [200, 200, 200, 255]);

        let mut too_strict = Raster::new(3, 1);
        too_strict.fill_rect(0.0, 0.0, 1.0, 1.0, [100, 100, 100, 255]);
        too_strict.fill_rect(1.0, 0.0, 1.0, 1.0, [120, 120, 120, 255]);
        too_strict.fill_rect(2.0, 0.0, 1.0, 1.0, [200, 200, 200, 255]);
        let changed = too_strict.flood_fill(0, 0, [0, 0, 255, 255], 10);
        assert_eq!(changed, 1);
        assert_eq!(too_strict.pixel(1, 0), [120, 120, 120, 255]);
    }

    #[test]
    fn flood_fill_full_4096_completes() {
        let mut raster = Raster::new(4096, 4096);
        let changed = raster.flood_fill(0, 0, [10, 20, 30, 255], 0);
        assert_eq!(changed, 4096 * 4096);
        assert_eq!(raster.pixel(0, 0), [10, 20, 30, 255]);
        assert_eq!(raster.pixel(4095, 4095), [10, 20, 30, 255]);
    }

    #[test]
    fn linear_gradient_endpoints_and_order() {
        let mut raster = Raster::new(11, 3);
        raster.linear_gradient((0.5, 0.5), (10.5, 0.5), &[(1.0, [0, 0, 255, 255]), (0.0, [255, 0, 0, 255])]);
        assert_eq!(raster.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(raster.pixel(10, 2), [0, 0, 255, 255]);
        let mid = raster.pixel(5, 1);
        assert!((mid[0] as i32 - mid[2] as i32).abs() <= 1);
        assert_eq!(mid[3], 255);

        let mut clamped = Raster::new(11, 1);
        clamped.linear_gradient((4.5, 0.5), (6.5, 0.5), &[(0.0, [255, 0, 0, 255]), (1.0, [0, 0, 255, 255])]);
        assert_eq!(clamped.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(clamped.pixel(10, 0), [0, 0, 255, 255]);
    }

    #[test]
    fn fill_rect_and_ellipse_bounds() {
        let mut rect = Raster::new(64, 64);
        rect.fill_rect(10.0, 12.0, 5.0, 4.0, [255, 0, 0, 255]);
        assert_eq!(rect.pixel(10, 12), [255, 0, 0, 255]);
        assert_eq!(rect.pixel(14, 15), [255, 0, 0, 255]);
        assert_eq!(rect.pixel(9, 12), [0, 0, 0, 0]);
        assert_eq!(rect.pixel(15, 15), [0, 0, 0, 0]);
        assert_eq!(rect.pixel(10, 11), [0, 0, 0, 0]);
        assert_eq!(rect.pixel(10, 16), [0, 0, 0, 0]);

        let mut ellipse = Raster::new(64, 64);
        ellipse.fill_ellipse(32.0, 32.0, 10.0, 5.0, [0, 255, 0, 255]);
        assert_eq!(ellipse.pixel(32, 32), [0, 255, 0, 255]);
        assert_eq!(ellipse.pixel(30, 30), [0, 255, 0, 255]);
        assert_eq!(ellipse.pixel(32, 40), [0, 0, 0, 0]);
        assert_eq!(ellipse.pixel(45, 32), [0, 0, 0, 0]);
        assert_eq!(ellipse.pixel(20, 32), [0, 0, 0, 0]);
    }

    #[test]
    fn composite_tile_backdrops_and_bgra() {
        let transparent = Raster::new(300, 300);
        let layers = [LayerView {
            raster: &transparent,
            opacity: 1.0,
            blend: Blend::Normal,
            visible: true,
            adjust: None,
        }];
        let (w, h, bytes) = composite_tile(&layers, Backdrop::Checker, 1, 1);
        assert_eq!((w, h), (44, 44));
        assert_eq!(bytes.len(), 44 * 44 * 4);
        let px = |lx: u32, ly: u32| -> [u8; 4] {
            let i = ((ly * w + lx) * 4) as usize;
            [bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]
        };
        // Tile (1, 1) starts at global (256, 256); 256 is a multiple of 16.
        assert_eq!(px(0, 0), [204, 204, 204, 255]);
        assert_eq!(px(7, 0), [204, 204, 204, 255]);
        assert_eq!(px(8, 0), [153, 153, 153, 255]);
        assert_eq!(px(16, 0), [204, 204, 204, 255]);
        assert_eq!(px(0, 8), [153, 153, 153, 255]);
        assert_eq!(px(8, 8), [204, 204, 204, 255]);
        let (w0, h0, _) = composite_tile(&layers, Backdrop::Transparent, 0, 0);
        assert_eq!((w0, h0), (256, 256));

        let colored = Raster::filled(4, 4, [10, 20, 30, 255]);
        let visible =
            [LayerView { raster: &colored, opacity: 1.0, blend: Blend::Normal, visible: true, adjust: None }];
        let (tw, th, bgra) = composite_tile(&visible, Backdrop::Transparent, 0, 0);
        assert_eq!((tw, th), (4, 4));
        assert_eq!(&bgra[..4], &[30, 20, 10, 255]);

        let hidden = [LayerView {
            raster: &colored,
            opacity: 1.0,
            blend: Blend::Normal,
            visible: false,
            adjust: None,
        }];
        let (_, _, hidden_bytes) = composite_tile(&hidden, Backdrop::Solid([1, 2, 3, 255]), 0, 0);
        assert_eq!(&hidden_bytes[..4], &[3, 2, 1, 255]);

        let zero_opacity =
            [LayerView { raster: &colored, opacity: 0.0, blend: Blend::Normal, visible: true, adjust: None }];
        let (_, _, zero_bytes) = composite_tile(&zero_opacity, Backdrop::Transparent, 0, 0);
        assert_eq!(&zero_bytes[..4], &[0, 0, 0, 0]);
    }

    #[test]
    fn flatten_and_png_round_trip() {
        let mut bottom = Raster::new(32, 24);
        bottom.fill_rect(0.0, 0.0, 16.0, 24.0, [200, 100, 50, 255]);
        bottom.fill_rect(16.0, 0.0, 16.0, 24.0, [10, 20, 30, 128]);
        let mut top = Raster::new(32, 24);
        top.fill_ellipse(16.0, 12.0, 8.0, 6.0, [0, 255, 0, 200]);
        let layers = [
            LayerView { raster: &bottom, opacity: 1.0, blend: Blend::Normal, visible: true, adjust: None },
            LayerView { raster: &top, opacity: 0.75, blend: Blend::Multiply, visible: true, adjust: None },
        ];
        let flat = flatten(&layers);
        assert_eq!((flat.width(), flat.height()), (32, 24));
        let png = flat.to_png();
        assert!(!png.is_empty());
        let decoded = Raster::from_image_bytes(&png).expect("PNG should decode");
        assert_eq!((decoded.width(), decoded.height()), (32, 24));
        assert_eq!(decoded.data(), flat.data());
        for y in 0..24 {
            for x in 0..32 {
                assert_eq!(decoded.pixel(x, y), flat.pixel(x, y));
            }
        }
        assert!(Raster::from_image_bytes(b"not an image").is_err());
    }

    #[test]
    fn apply_lut_inverts_rgb_only() {
        let invert: [u8; 256] = std::array::from_fn(|i| 255 - i as u8);
        let mut raster = Raster::filled(2, 2, [10, 20, 30, 128]);
        raster.apply_lut(&invert);
        assert_eq!(raster.pixel(1, 1), [245, 235, 225, 128]);

        let mut another = Raster::filled(1, 1, [0, 255, 64, 77]);
        another.apply_lut(&invert);
        assert_eq!(another.pixel(0, 0), [255, 0, 191, 77]);

        let identity = lut_from(|x| x);
        for (i, &v) in identity.iter().enumerate() {
            assert_eq!(v as usize, i);
        }
        let inverted = lut_from(|x| 1.0 - x);
        assert_eq!(inverted[0], 255);
        assert_eq!(inverted[255], 0);

        let mut curve = Raster::filled(1, 1, [10, 20, 30, 40]);
        curve.apply_lut(&inverted);
        assert_eq!(curve.pixel(0, 0), [245, 235, 225, 40]);
    }

    #[test]
    fn stats_counts_and_mean() {
        let raster = Raster::filled(2, 1, [10, 20, 30, 255]);
        let (transparent, opaque, mean) = raster.stats();
        assert_eq!(transparent, 0);
        assert_eq!(opaque, 2);
        assert_eq!(mean, [10, 20, 30, 255]);

        let mut mixed = Raster::new(2, 1);
        mixed.fill_rect(0.0, 0.0, 1.0, 1.0, [255, 0, 0, 255]);
        let (transparent, opaque, mean) = mixed.stats();
        assert_eq!(transparent, 1);
        assert_eq!(opaque, 1);
        assert_eq!(mean, [255, 0, 0, 255], "mean of the painted pixels only");
        assert_eq!(Raster::new(3, 3).stats().2, [0, 0, 0, 0]);
    }
}
