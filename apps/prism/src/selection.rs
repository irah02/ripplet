//! Selections as coverage masks: geometry, boolean operations, feathering,
//! marching-ant outlines and masked editing helpers.

use crate::engine::{Color, Raster, TILE};

/// A selection mask storing per-pixel coverage (`0` = unselected, `255` = selected).
#[derive(Clone, Debug, PartialEq)]
pub struct Mask {
    width: u32,
    height: u32,
    coverage: Vec<u8>,
}

impl Mask {
    /// Creates a mask with the given size and no selected pixels.
    pub fn none(width: u32, height: u32) -> Mask {
        let len = width as usize * height as usize;
        Mask { width, height, coverage: vec![0; len] }
    }

    /// Creates a mask with the given size and every pixel fully selected.
    pub fn all(width: u32, height: u32) -> Mask {
        let len = width as usize * height as usize;
        Mask { width, height, coverage: vec![255; len] }
    }

    /// Mask width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Mask height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Coverage at `(x, y)`, or `0` when `(x, y)` is outside the mask.
    pub fn coverage(&self, x: u32, y: u32) -> u8 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        self.coverage[y as usize * self.width as usize + x as usize]
    }

    /// The raw coverage bytes, row-major from the top-left corner.
    pub fn data(&self) -> &[u8] {
        &self.coverage
    }

    /// Builds an antialiased axis-aligned rectangle mask covering
    /// `[x, x + rw] x [y, y + rh]` in continuous pixel coordinates.
    ///
    /// Fractional edges receive partial coverage proportional to the area of the
    /// pixel they overlap. Non-positive sizes or non-finite inputs produce an
    /// empty mask.
    pub fn rect(width: u32, height: u32, x: f32, y: f32, rw: f32, rh: f32) -> Mask {
        let mut mask = Mask::none(width, height);
        if width == 0
            || height == 0
            || !x.is_finite()
            || !y.is_finite()
            || !rw.is_finite()
            || !rh.is_finite()
            || rw <= 0.0
            || rh <= 0.0
        {
            return mask;
        }
        let wf = width as f32;
        let hf = height as f32;
        let rx0 = x.max(0.0).min(wf);
        let rx1 = (x + rw).max(0.0).min(wf);
        let ry0 = y.max(0.0).min(hf);
        let ry1 = (y + rh).max(0.0).min(hf);
        if rx1 <= rx0 || ry1 <= ry0 {
            return mask;
        }
        let px0 = rx0.floor() as u32;
        let px1 = (rx1.ceil() as u32).min(width);
        let py0 = ry0.floor() as u32;
        let py1 = (ry1.ceil() as u32).min(height);
        let x_len = (px1 - px0) as usize;
        let mut x_cov = Vec::with_capacity(x_len);
        for i in 0..x_len {
            let px = (px0 as usize + i) as f32;
            let overlap = (px + 1.0).min(rx1) - px.max(rx0);
            x_cov.push(overlap.clamp(0.0, 1.0));
        }
        let width_usize = width as usize;
        for py in py0..py1 {
            let pyf = py as f32;
            let y_overlap = ((pyf + 1.0).min(ry1) - pyf.max(ry0)).clamp(0.0, 1.0);
            if y_overlap <= 0.0 {
                continue;
            }
            let row_base = py as usize * width_usize + px0 as usize;
            for (i, &xc) in x_cov.iter().enumerate() {
                let cov = if xc >= 1.0 && y_overlap >= 1.0 {
                    255
                } else {
                    (xc * y_overlap * 255.0).round().clamp(0.0, 255.0) as u8
                };
                if cov != 0 {
                    mask.coverage[row_base + i] = cov;
                }
            }
        }
        mask
    }

    /// Builds an antialiased ellipse mask centred at `(cx, cy)` with radii
    /// `(rx, ry)` in continuous pixel coordinates.
    ///
    /// Pixels whose interiors straddle the ellipse boundary are supersampled on a
    /// 4x4 grid; pixels wholly inside or outside are resolved directly.
    pub fn ellipse(width: u32, height: u32, cx: f32, cy: f32, rx: f32, ry: f32) -> Mask {
        let mut mask = Mask::none(width, height);
        if width == 0
            || height == 0
            || !cx.is_finite()
            || !cy.is_finite()
            || !rx.is_finite()
            || !ry.is_finite()
            || rx <= 0.0
            || ry <= 0.0
        {
            return mask;
        }
        let wf = width as f32;
        let hf = height as f32;
        let x0f = (cx - rx).max(0.0).min(wf);
        let x1f = (cx + rx).max(0.0).min(wf);
        let y0f = (cy - ry).max(0.0).min(hf);
        let y1f = (cy + ry).max(0.0).min(hf);
        if x1f <= x0f || y1f <= y0f {
            return mask;
        }
        let px0 = x0f.floor() as u32;
        let px1 = (x1f.ceil() as u32).min(width);
        let py0 = y0f.floor() as u32;
        let py1 = (y1f.ceil() as u32).min(height);
        let inv_rx = 1.0 / rx;
        let inv_ry = 1.0 / ry;
        let width_usize = width as usize;
        for py in py0..py1 {
            let pyf = py as f32;
            let dy_far = (pyf - cy).abs().max((pyf + 1.0 - cy).abs());
            let dy_near = if cy < pyf {
                pyf - cy
            } else if cy > pyf + 1.0 {
                cy - (pyf + 1.0)
            } else {
                0.0
            };
            let ny_far = dy_far * inv_ry;
            let ny_far2 = ny_far * ny_far;
            let ny_near = dy_near * inv_ry;
            let ny_near2 = ny_near * ny_near;
            let row_base = py as usize * width_usize;
            for px in px0..px1 {
                let pxf = px as f32;
                let dx_far = (pxf - cx).abs().max((pxf + 1.0 - cx).abs());
                let dx_near = if cx < pxf {
                    pxf - cx
                } else if cx > pxf + 1.0 {
                    cx - (pxf + 1.0)
                } else {
                    0.0
                };
                let nx_far = dx_far * inv_rx;
                let nx_near = dx_near * inv_rx;
                if nx_far * nx_far + ny_far2 <= 1.0 {
                    mask.coverage[row_base + px as usize] = 255;
                    continue;
                }
                if nx_near * nx_near + ny_near2 >= 1.0 {
                    continue;
                }
                let mut hits = 0u32;
                for sy in 0..4 {
                    let syf = pyf + (sy as f32 + 0.5) * 0.25;
                    let ny = (syf - cy) * inv_ry;
                    let ny2 = ny * ny;
                    for sx in 0..4 {
                        let sxf = pxf + (sx as f32 + 0.5) * 0.25;
                        let nx = (sxf - cx) * inv_rx;
                        if nx * nx + ny2 <= 1.0 {
                            hits += 1;
                        }
                    }
                }
                if hits != 0 {
                    let cov = ((hits * 255 + 8) / 16) as u8;
                    if cov != 0 {
                        mask.coverage[row_base + px as usize] = cov;
                    }
                }
            }
        }
        mask
    }

    /// Builds an antialiased polygon mask using the non-zero winding fill rule.
    ///
    /// Scanlines are supersampled four times vertically and horizontal span
    /// coverage is integrated analytically. Non-finite points are ignored.
    pub fn polygon(width: u32, height: u32, points: &[(f32, f32)]) -> Mask {
        let mut mask = Mask::none(width, height);
        if width == 0 || height == 0 || points.len() < 3 {
            return mask;
        }
        let pts: Vec<(f32, f32)> =
            points.iter().copied().filter(|p| p.0.is_finite() && p.1.is_finite()).collect();
        if pts.len() < 3 {
            return mask;
        }
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for &(px, py) in &pts {
            if px < min_x {
                min_x = px;
            }
            if px > max_x {
                max_x = px;
            }
            if py < min_y {
                min_y = py;
            }
            if py > max_y {
                max_y = py;
            }
        }
        let wf = width as f32;
        let hf = height as f32;
        let row_start = min_y.floor().max(0.0).min(hf) as u32;
        let row_end = max_y.ceil().max(0.0).min(hf) as u32;
        let x_start = min_x.floor().max(0.0).min(wf) as u32;
        let x_end = max_x.ceil().max(0.0).min(wf) as u32;
        if row_start >= row_end || x_start >= x_end {
            return mask;
        }
        let mut edges: Vec<PolyEdge> = Vec::with_capacity(pts.len());
        for i in 0..pts.len() {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            if a.1 == b.1 {
                continue;
            }
            let (top, bottom, dir) = if a.1 < b.1 { (a, b, 1i8) } else { (b, a, -1i8) };
            let dy = bottom.1 - top.1;
            if dy <= 0.0 {
                continue;
            }
            edges.push(PolyEdge {
                top_y: top.1,
                bottom_y: bottom.1,
                top_x: top.0,
                slope: (bottom.0 - top.0) / dy,
                dir,
            });
        }
        if edges.is_empty() {
            return mask;
        }
        edges.sort_unstable_by(|a, b| a.top_y.total_cmp(&b.top_y));

        let width_usize = width as usize;
        let xs = x_start as usize;
        let xe = x_end as usize;
        let clip_lo = x_start as f32;
        let clip_hi = x_end as f32;
        let mut bufs =
            [vec![0u8; width_usize], vec![0u8; width_usize], vec![0u8; width_usize], vec![0u8; width_usize]];
        let mut active: Vec<usize> = Vec::new();
        let mut crossings: Vec<PolyCrossing> = Vec::new();
        let mut next_edge = 0usize;
        for row in row_start..row_end {
            for buf in &mut bufs {
                buf[xs..xe].fill(0);
            }
            let row_f = row as f32;
            for (sub, buf) in bufs.iter_mut().enumerate() {
                let y = row_f + (sub as f32 + 0.5) * 0.25;
                while next_edge < edges.len() && edges[next_edge].top_y <= y {
                    active.push(next_edge);
                    next_edge += 1;
                }
                active.retain(|&i| edges[i].bottom_y > y);
                if active.is_empty() {
                    continue;
                }
                crossings.clear();
                for &i in &active {
                    let edge = &edges[i];
                    let x = edge.top_x + (y - edge.top_y) * edge.slope;
                    crossings.push(PolyCrossing { x, dir: edge.dir });
                }
                crossings.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
                let mut winding = 0i32;
                let mut span_start = 0.0f32;
                for crossing in &crossings {
                    let previous = winding;
                    winding += crossing.dir as i32;
                    if previous == 0 && winding != 0 {
                        span_start = crossing.x;
                    } else if previous != 0 && winding == 0 {
                        draw_span(buf, span_start, crossing.x, clip_lo, clip_hi);
                    }
                }
            }
            let row_base = row as usize * width_usize;
            for x in xs..xe {
                let sum = bufs[0][x] as u32 + bufs[1][x] as u32 + bufs[2][x] as u32 + bufs[3][x] as u32;
                if sum != 0 {
                    mask.coverage[row_base + x] = ((sum + 2) / 4) as u8;
                }
            }
        }
        mask
    }

    /// Unions this mask with `other` (per-pixel maximum of coverage).
    ///
    /// # Panics
    ///
    /// Panics in debug builds if the masks have different sizes.
    pub fn union(&mut self, other: &Mask) {
        debug_assert_eq!(self.width, other.width, "union width mismatch");
        debug_assert_eq!(self.height, other.height, "union height mismatch");
        for (a, &b) in self.coverage.iter_mut().zip(other.coverage.iter()) {
            *a = (*a).max(b);
        }
    }

    /// Subtracts `other` from this mask (per-pixel saturating difference).
    ///
    /// # Panics
    ///
    /// Panics in debug builds if the masks have different sizes.
    pub fn subtract(&mut self, other: &Mask) {
        debug_assert_eq!(self.width, other.width, "subtract width mismatch");
        debug_assert_eq!(self.height, other.height, "subtract height mismatch");
        for (a, &b) in self.coverage.iter_mut().zip(other.coverage.iter()) {
            *a = a.saturating_sub(b);
        }
    }

    /// Intersects this mask with `other` (per-pixel minimum of coverage).
    ///
    /// # Panics
    ///
    /// Panics in debug builds if the masks have different sizes.
    pub fn intersect(&mut self, other: &Mask) {
        debug_assert_eq!(self.width, other.width, "intersect width mismatch");
        debug_assert_eq!(self.height, other.height, "intersect height mismatch");
        for (a, &b) in self.coverage.iter_mut().zip(other.coverage.iter()) {
            *a = (*a).min(b);
        }
    }

    /// Inverts the mask coverage (`v` becomes `255 - v`).
    pub fn invert(&mut self) {
        for v in &mut self.coverage {
            *v = 255 - *v;
        }
    }

    /// Feathers the mask by roughly `radius` pixels.
    ///
    /// Approximates a Gaussian blur with three separable box-blur passes whose
    /// half-width is `round(radius / 3)` (at least one pixel). Runs in O(pixels)
    /// time and conserves coverage away from image borders via clamped edges.
    pub fn feather(&mut self, radius: f32) {
        if !radius.is_finite() || radius <= 0.0 || self.width == 0 || self.height == 0 {
            return;
        }
        let width = self.width as usize;
        let height = self.height as usize;
        let half = (radius / 3.0).round() as usize;
        let half = half.max(1);
        let mut tmp = vec![0u8; self.coverage.len()];
        let mut column_sums = vec![0i32; width];
        for _ in 0..3 {
            box_blur_horizontal(&self.coverage, &mut tmp, width, height, half);
            box_blur_vertical(&tmp, &mut self.coverage, &mut column_sums, width, height, half);
        }
    }

    /// Returns `true` when every pixel has zero coverage.
    pub fn is_empty(&self) -> bool {
        self.coverage.iter().all(|&v| v == 0)
    }

    /// Returns `(x, y, width, height)` of the bounding box of non-zero coverage.
    pub fn bounds(&self) -> Option<(u32, u32, u32, u32)> {
        let width = self.width as usize;
        let height = self.height as usize;
        if width == 0 || height == 0 {
            return None;
        }
        let mut min_x = width;
        let mut max_x = 0usize;
        let mut min_y = height;
        let mut max_y = 0usize;
        let mut found = false;
        for y in 0..height {
            let row = &self.coverage[y * width..(y + 1) * width];
            if let Some(first) = row.iter().position(|&v| v != 0) {
                let last = row.iter().rposition(|&v| v != 0).unwrap_or(first);
                found = true;
                if y < min_y {
                    min_y = y;
                }
                if y > max_y {
                    max_y = y;
                }
                if first < min_x {
                    min_x = first;
                }
                if last > max_x {
                    max_x = last;
                }
            }
        }
        if !found {
            None
        } else {
            Some((min_x as u32, min_y as u32, (max_x - min_x + 1) as u32, (max_y - min_y + 1) as u32))
        }
    }

    /// Returns the marching-ant outline of the mask.
    ///
    /// The outline is the boundary between pixels with coverage `>= 128` and
    /// pixels with coverage `< 128` (including the area outside the image), as
    /// axis-aligned segments on pixel edges. Consecutive boundary edges are
    /// merged into maximal horizontal and vertical runs, ordered horizontals
    /// first (top to bottom) then verticals (left to right).
    pub fn outline(&self) -> Vec<((f32, f32), (f32, f32))> {
        let mut segments = Vec::new();
        let width = self.width as usize;
        let height = self.height as usize;
        if width == 0 || height == 0 {
            return segments;
        }
        let selected = |x: i64, y: i64| -> bool {
            if x < 0 || y < 0 || x >= width as i64 || y >= height as i64 {
                false
            } else {
                self.coverage[y as usize * width + x as usize] >= 128
            }
        };
        for y in 0..=height as i64 {
            let mut x = 0i64;
            while x < width as i64 {
                if selected(x, y - 1) != selected(x, y) {
                    let start = x;
                    x += 1;
                    while x < width as i64 && selected(x, y - 1) != selected(x, y) {
                        x += 1;
                    }
                    segments.push(((start as f32, y as f32), (x as f32, y as f32)));
                } else {
                    x += 1;
                }
            }
        }
        for x in 0..=width as i64 {
            let mut y = 0i64;
            while y < height as i64 {
                if selected(x - 1, y) != selected(x, y) {
                    let start = y;
                    y += 1;
                    while y < height as i64 && selected(x - 1, y) != selected(x, y) {
                        y += 1;
                    }
                    segments.push(((x as f32, start as f32), (x as f32, y as f32)));
                } else {
                    y += 1;
                }
            }
        }
        segments
    }
}

/// A polygon edge used by the scanline fill.
struct PolyEdge {
    top_y: f32,
    bottom_y: f32,
    top_x: f32,
    slope: f32,
    dir: i8,
}

/// A sorted scanline crossing with its winding direction.
struct PolyCrossing {
    x: f32,
    dir: i8,
}

/// Adds horizontal coverage for one scanline span into a row buffer.
fn draw_span(buf: &mut [u8], span_start: f32, span_end: f32, clip_lo: f32, clip_hi: f32) {
    if span_end <= span_start || span_end.is_nan() || span_start.is_nan() {
        return;
    }
    let start = span_start.max(clip_lo);
    let end = span_end.min(clip_hi);
    if end <= start {
        return;
    }
    let max_x = buf.len();
    let lp = start.floor();
    if end <= lp + 1.0 {
        let px = lp as usize;
        if px < max_x {
            let cov = ((end - start) * 255.0).round().clamp(0.0, 255.0) as u8;
            if cov != 0 {
                buf[px] = buf[px].saturating_add(cov);
            }
        }
        return;
    }
    let mut full_start = lp as usize;
    if start > lp {
        let px = full_start;
        if px < max_x {
            let cov = ((lp + 1.0 - start) * 255.0).round().clamp(0.0, 255.0) as u8;
            if cov != 0 {
                buf[px] = buf[px].saturating_add(cov);
            }
        }
        full_start += 1;
    }
    let end_floor = end.floor();
    let full_end = (end_floor as usize).min(max_x);
    if full_start < full_end {
        buf[full_start..full_end].fill(255);
    }
    if end != end_floor {
        let px = end_floor as usize;
        if px < max_x {
            let cov = ((end - end_floor) * 255.0).round().clamp(0.0, 255.0) as u8;
            if cov != 0 {
                buf[px] = buf[px].saturating_add(cov);
            }
        }
    }
}

/// Separable horizontal box blur with clamped borders.
fn box_blur_horizontal(src: &[u8], dst: &mut [u8], width: usize, height: usize, radius: usize) {
    if width == 0 || height == 0 {
        return;
    }
    let radius = radius.min(width.saturating_sub(1));
    if radius == 0 {
        dst.copy_from_slice(src);
        return;
    }
    let window = (2 * radius + 1) as i32;
    let half_window = radius as i32;
    for y in 0..height {
        let row = &src[y * width..(y + 1) * width];
        let out = &mut dst[y * width..(y + 1) * width];
        let mut sum = (radius as i32 + 1) * row[0] as i32;
        for &v in &row[1..=radius] {
            sum += v as i32;
        }
        out[0] = ((sum + half_window) / window) as u8;
        for (x, out_px) in out.iter_mut().enumerate().skip(1) {
            let add = (x + radius).min(width - 1);
            let remove = x.saturating_sub(radius + 1);
            sum += row[add] as i32 - row[remove] as i32;
            *out_px = ((sum + half_window) / window) as u8;
        }
    }
}

/// Separable vertical box blur with clamped borders and sequential row access.
fn box_blur_vertical(
    src: &[u8],
    dst: &mut [u8],
    column_sums: &mut [i32],
    width: usize,
    height: usize,
    radius: usize,
) {
    if width == 0 || height == 0 {
        return;
    }
    let radius = radius.min(height.saturating_sub(1));
    if radius == 0 {
        dst.copy_from_slice(src);
        return;
    }
    let window = (2 * radius + 1) as i32;
    let half_window = radius as i32;
    for x in 0..width {
        column_sums[x] = (radius as i32 + 1) * src[x] as i32;
    }
    for ky in 1..=radius {
        let row = &src[ky * width..(ky + 1) * width];
        for x in 0..width {
            column_sums[x] += row[x] as i32;
        }
    }
    for x in 0..width {
        dst[x] = ((column_sums[x] + half_window) / window) as u8;
    }
    for y in 1..height {
        let add_row = (y + radius).min(height - 1) * width;
        let remove_row = y.saturating_sub(radius + 1) * width;
        let add_slice = &src[add_row..add_row + width];
        let remove_slice = &src[remove_row..remove_row + width];
        let out_row = y * width;
        for x in 0..width {
            column_sums[x] += add_slice[x] as i32 - remove_slice[x] as i32;
            dst[out_row + x] = ((column_sums[x] + half_window) / window) as u8;
        }
    }
}

/// How a new mask combines with the current selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combine {
    /// Replace the current selection with the new mask.
    Replace,
    /// Add the new mask to the current selection (union).
    Add,
    /// Remove the new mask from the current selection (subtract).
    Subtract,
    /// Keep only the area shared with the new mask (intersection).
    Intersect,
}

/// Combines `new` into `current` according to `how`.
///
/// Returns `None` when the result is empty. For [`Combine::Replace`], `new` is
/// returned unless it is empty. `None` for `current` behaves like an empty
/// selection for the additive/removal/intersection modes.
pub fn combine(current: Option<&Mask>, new: Mask, how: Combine) -> Option<Mask> {
    let result = match how {
        Combine::Replace => new,
        Combine::Add => match current {
            Some(cur) => {
                let mut combined = cur.clone();
                combined.union(&new);
                combined
            }
            None => new,
        },
        Combine::Subtract => {
            let cur = current?;
            let mut combined = cur.clone();
            combined.subtract(&new);
            combined
        }
        Combine::Intersect => {
            let cur = current?;
            let mut combined = cur.clone();
            combined.intersect(&new);
            combined
        }
    };
    if result.is_empty() { None } else { Some(result) }
}

/// Blends one pixel between `before` and `edited` by `cov / 255`.
///
/// RGB channels of a fully transparent side are avoided so partial coverage does
/// not pull opaque colours toward black.
fn masked_lerp(before: Color, edited: Color, cov: u8) -> Color {
    if cov == 0 {
        return before;
    }
    if cov == 255 {
        return edited;
    }
    let t = cov as f32 / 255.0;
    let mix = |a: u8, b: u8| -> u8 {
        let value = a as f32 + (b as f32 - a as f32) * t;
        value.round().clamp(0.0, 255.0) as u8
    };
    let alpha = mix(before[3], edited[3]);
    if before[3] == 0 && edited[3] != 0 {
        [edited[0], edited[1], edited[2], alpha]
    } else if edited[3] == 0 && before[3] != 0 {
        [before[0], before[1], before[2], alpha]
    } else {
        [mix(before[0], edited[0]), mix(before[1], edited[1]), mix(before[2], edited[2]), alpha]
    }
}

/// Restores pixels in `before`-changed tiles of `raster` to `before`.
fn restore_rect(
    raster: &mut Raster,
    before_data: &[u8],
    before_width: usize,
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
) {
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    raster.map_rect(x0, y0, x1, y1, |x, y, current| {
        let i = (y as usize * before_width + x as usize) * 4;
        let original = [before_data[i], before_data[i + 1], before_data[i + 2], before_data[i + 3]];
        if current == original { None } else { Some(original) }
    });
}

/// Applies the mask to an edit already performed on `raster`.
///
/// For every pixel in the mask's bounds the result is
/// `lerp(before, raster, coverage / 255)` per channel (straight-alpha aware).
/// Pixels outside the mask are restored fully to `before`, but only inside
/// tiles where the edit changed at least one pixel. Only tiles whose pixels
/// actually change during restoration get new revisions.
///
/// # Panics
///
/// Panics in debug builds if the mask and raster dimensions differ.
pub fn apply_masked(raster: &mut Raster, mask: &Mask, before: &Raster) {
    debug_assert_eq!(raster.width(), before.width(), "apply_masked raster width mismatch");
    debug_assert_eq!(raster.height(), before.height(), "apply_masked raster height mismatch");
    debug_assert_eq!(raster.width(), mask.width(), "apply_masked mask width mismatch");
    debug_assert_eq!(raster.height(), mask.height(), "apply_masked mask height mismatch");
    let raster_w = raster.width() as i64;
    let raster_h = raster.height() as i64;
    let before_width = before.width() as usize;
    let before_data = before.data();

    let bounds = mask.bounds().and_then(|(bx, by, bw, bh)| {
        let x0 = (bx as i64).max(0);
        let y0 = (by as i64).max(0);
        let x1 = ((bx as i64) + (bw as i64)).min(raster_w);
        let y1 = ((by as i64) + (bh as i64)).min(raster_h);
        (x0 < x1 && y0 < y1).then_some((x0, y0, x1, y1))
    });

    if let Some((x0, y0, x1, y1)) = bounds {
        raster.map_rect(x0, y0, x1, y1, |x, y, current| {
            let cov = mask.coverage(x, y);
            let i = (y as usize * before_width + x as usize) * 4;
            let original = [before_data[i], before_data[i + 1], before_data[i + 2], before_data[i + 3]];
            if cov == 0 {
                if current == original { None } else { Some(original) }
            } else if cov == 255 {
                None
            } else {
                let target = masked_lerp(original, current, cov);
                if target == current { None } else { Some(target) }
            }
        });
    }

    let tiles_x = raster.tiles_x();
    let tiles_y = raster.tiles_y();
    let tile = TILE as i64;
    for ty in 0..tiles_y {
        for tx in 0..tiles_x {
            if raster.tile_rev(tx, ty) == before.tile_rev(tx, ty) {
                continue;
            }
            let tx0 = tx as i64 * tile;
            let ty0 = ty as i64 * tile;
            let tx1 = (tx0 + tile).min(raster_w);
            let ty1 = (ty0 + tile).min(raster_h);
            match bounds {
                None => restore_rect(raster, before_data, before_width, tx0, ty0, tx1, ty1),
                Some((mx0, my0, mx1, my1)) => {
                    restore_rect(raster, before_data, before_width, tx0, ty0, tx1, ty1.min(my0));
                    restore_rect(raster, before_data, before_width, tx0, ty0.max(my1), tx1, ty1);
                    let mid_y0 = ty0.max(my0);
                    let mid_y1 = ty1.min(my1);
                    if mid_y0 < mid_y1 {
                        restore_rect(raster, before_data, before_width, tx0, mid_y0, tx1.min(mx0), mid_y1);
                        restore_rect(raster, before_data, before_width, tx0.max(mx1), mid_y0, tx1, mid_y1);
                    }
                }
            }
        }
    }
}

/// Runs `f` on `raster` and restricts its result to `mask`.
///
/// When `mask` is `None`, `f` runs directly with no restriction. Otherwise the
/// raster is cloned before `f`, and [`apply_masked`] blends the edit back using
/// the mask.
pub fn masked<R>(raster: &mut Raster, mask: Option<&Mask>, f: impl FnOnce(&mut Raster) -> R) -> R {
    match mask {
        None => f(raster),
        Some(mask) => {
            let before = raster.clone();
            let result = f(raster);
            apply_masked(raster, mask, &before);
            result
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coverage_area(mask: &Mask) -> f64 {
        mask.data().iter().map(|&v| v as f64 / 255.0).sum()
    }

    #[test]
    fn none_all_and_accessors() {
        let none = Mask::none(4, 3);
        assert_eq!((none.width(), none.height()), (4, 3));
        assert_eq!(none.data().len(), 12);
        assert!(none.is_empty());
        assert_eq!(none.bounds(), None);
        assert_eq!(none.coverage(0, 0), 0);
        assert_eq!(none.coverage(10, 10), 0);

        let all = Mask::all(4, 3);
        assert!(all.data().iter().all(|&v| v == 255));
        assert!(!all.is_empty());
        assert_eq!(all.coverage(3, 2), 255);
        assert_eq!(all.coverage(4, 2), 0);
        assert_eq!(all.coverage(0, 3), 0);
        assert_eq!(all.bounds(), Some((0, 0, 4, 3)));
    }

    #[test]
    fn rect_coverage_center_edge_outside() {
        let mut mask = Mask::rect(20, 20, 2.0, 3.0, 10.0, 6.0);
        assert_eq!(mask.coverage(2, 3), 255);
        assert_eq!(mask.coverage(7, 5), 255);
        assert_eq!(mask.coverage(11, 8), 255);
        assert_eq!(mask.coverage(1, 5), 0);
        assert_eq!(mask.coverage(12, 8), 0);
        assert_eq!(mask.coverage(7, 2), 0);
        assert_eq!(mask.coverage(7, 9), 0);
        assert_eq!(mask.bounds(), Some((2, 3, 10, 6)));

        mask = Mask::rect(20, 20, 2.5, 3.0, 3.0, 2.0);
        assert!((mask.coverage(2, 3) as i32 - 128).abs() <= 1);
        assert_eq!(mask.coverage(3, 3), 255);
        assert!((mask.coverage(5, 3) as i32 - 128).abs() <= 1);
        assert_eq!(mask.coverage(6, 3), 0);
        assert_eq!(mask.coverage(3, 5), 0);

        mask = Mask::rect(20, 20, 2.0, 3.25, 3.0, 2.5);
        assert_eq!(mask.coverage(3, 3), 191);
        assert_eq!(mask.coverage(3, 4), 255);
        assert_eq!(mask.coverage(3, 5), 191);
        assert_eq!(mask.coverage(3, 2), 0);
        assert_eq!(mask.coverage(3, 6), 0);

        assert!(Mask::rect(10, 10, 0.0, 0.0, 0.0, 5.0).is_empty());
        assert!(Mask::rect(0, 0, 0.0, 0.0, 5.0, 5.0).is_empty());
    }

    #[test]
    fn ellipse_center_edge_outside() {
        let mask = Mask::ellipse(64, 64, 32.0, 32.0, 10.0, 10.0);
        assert_eq!(mask.coverage(31, 31), 255);
        assert_eq!(mask.coverage(32, 32), 255);
        assert_eq!(mask.coverage(32, 24), 255);
        assert_eq!(mask.coverage(22, 32), 255);
        assert_eq!(mask.coverage(0, 0), 0);
        assert_eq!(mask.coverage(50, 32), 0);
        assert_eq!(mask.coverage(32, 50), 0);
        let partial = mask.data().iter().filter(|&&v| v > 0 && v < 255).count();
        assert!(partial > 0, "ellipse edge should be antialiased");
        let bounds = mask.bounds().expect("ellipse has pixels");
        assert!(bounds.0 >= 21 && bounds.1 >= 21);
        assert!(bounds.0 + bounds.2 <= 43 && bounds.1 + bounds.3 <= 43);
        assert!(Mask::ellipse(10, 10, 5.0, 5.0, 0.0, 3.0).is_empty());
    }

    #[test]
    fn polygon_triangle_area_within_two_percent() {
        let points = [(10.0f32, 10.0f32), (90.0, 20.0), (30.0, 85.0)];
        let analytic = {
            let (ax, ay) = (points[0].0 as f64, points[0].1 as f64);
            let (bx, by) = (points[1].0 as f64, points[1].1 as f64);
            let (cx, cy) = (points[2].0 as f64, points[2].1 as f64);
            ((bx - ax) * (cy - ay) - (cx - ax) * (by - ay)).abs() * 0.5
        };
        let mask = Mask::polygon(100, 100, &points);
        let area = coverage_area(&mask);
        let rel = (area - analytic).abs() / analytic;
        assert!(rel < 0.02, "area {area} vs analytic {analytic} (rel {rel})");
        assert_eq!(mask.coverage(40, 30), 255);
        assert_eq!(mask.coverage(0, 0), 0);
        assert_eq!(mask.coverage(95, 95), 0);
        // Reversed winding fills the same area under the non-zero rule.
        let reversed: Vec<(f32, f32)> = points.iter().rev().copied().collect();
        let flipped = Mask::polygon(100, 100, &reversed);
        assert_eq!(flipped.coverage(40, 30), 255);
        assert!((coverage_area(&flipped) - area).abs() < 0.5);
    }

    #[test]
    fn polygon_nonzero_winding_and_concave_shapes() {
        // Two nested squares with the same orientation stay filled under
        // non-zero winding.
        let square = [(10.0, 10.0), (40.0, 10.0), (40.0, 40.0), (10.0, 40.0)];
        let inner = [(20.0, 20.0), (30.0, 20.0), (30.0, 30.0), (20.0, 30.0)];
        let mut points = square.to_vec();
        points.extend_from_slice(&inner);
        let mask = Mask::polygon(50, 50, &points);
        assert_eq!(mask.coverage(25, 25), 255);
        assert_eq!(mask.coverage(5, 5), 0);

        // L-shaped concave polygon.
        let l_shape = [(5.0, 5.0), (25.0, 5.0), (25.0, 12.0), (12.0, 12.0), (12.0, 25.0), (5.0, 25.0)];
        let l_mask = Mask::polygon(30, 30, &l_shape);
        assert_eq!(l_mask.coverage(8, 8), 255);
        assert_eq!(l_mask.coverage(20, 8), 255);
        assert_eq!(l_mask.coverage(8, 20), 255);
        assert_eq!(l_mask.coverage(20, 20), 0);
    }

    #[test]
    fn set_operations_and_invert() {
        let mut a = Mask::rect(16, 16, 0.0, 0.0, 8.0, 16.0);
        let b = Mask::rect(16, 16, 4.0, 0.0, 8.0, 16.0);
        let mut both = a.clone();
        both.union(&b);
        assert_eq!(both.coverage(1, 1), 255);
        assert_eq!(both.coverage(6, 1), 255);
        assert_eq!(both.coverage(10, 1), 255);
        assert_eq!(both.coverage(13, 1), 0);
        assert_eq!(both.bounds(), Some((0, 0, 12, 16)));

        let mut overlap = a.clone();
        overlap.intersect(&b);
        assert_eq!(overlap.coverage(3, 1), 0);
        assert_eq!(overlap.coverage(6, 1), 255);
        assert_eq!(overlap.coverage(9, 1), 0);
        assert_eq!(overlap.bounds(), Some((4, 0, 4, 16)));

        a.subtract(&b);
        assert_eq!(a.coverage(1, 1), 255);
        assert_eq!(a.coverage(3, 1), 255);
        assert_eq!(a.coverage(4, 1), 0);
        assert_eq!(a.coverage(9, 1), 0);
        assert_eq!(a.bounds(), Some((0, 0, 4, 16)));

        let mut partial = Mask::none(1, 1);
        partial.coverage[0] = 100;
        let mut other = Mask::none(1, 1);
        other.coverage[0] = 40;
        partial.union(&other);
        assert_eq!(partial.coverage(0, 0), 100);
        partial.subtract(&other);
        assert_eq!(partial.coverage(0, 0), 60);
        partial.intersect(&other);
        assert_eq!(partial.coverage(0, 0), 40);
        partial.invert();
        assert_eq!(partial.coverage(0, 0), 215);

        let mut all = Mask::all(4, 4);
        all.invert();
        assert!(all.is_empty());
        all.invert();
        assert!(all.data().iter().all(|&v| v == 255));
    }

    #[test]
    fn feather_keeps_coverage_and_softens_edge() {
        let before = Mask::rect(64, 64, 16.0, 16.0, 32.0, 32.0);
        let before_area = coverage_area(&before);
        let mut feathered = before.clone();
        feathered.feather(6.0);
        assert_ne!(before, feathered);
        // Centre stays fully selected, outside remains empty, and the old hard
        // edge is now partially covered.
        assert_eq!(feathered.coverage(32, 32), 255);
        assert_eq!(feathered.coverage(2, 2), 0);
        assert_eq!(feathered.coverage(62, 62), 0);
        let edge = feathered.coverage(16, 32);
        assert!(edge > 0 && edge < 255, "edge coverage {edge} should be soft");
        let partial = feathered.data().iter().filter(|&&v| v > 0 && v < 255).count();
        assert!(partial > 100);
        let after_area = coverage_area(&feathered);
        let rel = (after_area - before_area).abs() / before_area;
        assert!(rel < 0.02, "coverage changed from {before_area} to {after_area}");

        let mut all = Mask::all(8, 8);
        all.feather(4.0);
        assert!(all.data().iter().all(|&v| v == 255));
        let mut empty = Mask::none(8, 8);
        empty.feather(4.0);
        assert!(empty.is_empty());
    }

    #[test]
    fn bounds_reports_nonzero_box() {
        let mut mask = Mask::none(20, 15);
        mask.coverage[7 * 20 + 5] = 1;
        mask.coverage[10 * 20 + 11] = 200;
        assert_eq!(mask.bounds(), Some((5, 7, 7, 4)));
        mask.coverage[7 * 20 + 5] = 0;
        mask.coverage[10 * 20 + 11] = 0;
        assert_eq!(mask.bounds(), None);
    }

    #[test]
    fn outline_of_rect_is_four_segments() {
        let mask = Mask::rect(10, 10, 2.0, 3.0, 3.0, 2.0);
        let mut segments = mask.outline();
        assert_eq!(segments.len(), 4);
        segments
            .sort_by(|a, b| (a.0.0, a.0.1, a.1.0, a.1.1).partial_cmp(&(b.0.0, b.0.1, b.1.0, b.1.1)).unwrap());
        let expected = [
            ((2.0, 3.0), (5.0, 3.0)),
            ((2.0, 5.0), (5.0, 5.0)),
            ((2.0, 3.0), (2.0, 5.0)),
            ((5.0, 3.0), (5.0, 5.0)),
        ];
        let mut expected = expected.to_vec();
        expected
            .sort_by(|a, b| (a.0.0, a.0.1, a.1.0, a.1.1).partial_cmp(&(b.0.0, b.0.1, b.1.0, b.1.1)).unwrap());
        assert_eq!(segments, expected);

        // Image edges count as boundaries: full mask gives four edge runs.
        let all = Mask::all(5, 3);
        let edge_segments = all.outline();
        assert_eq!(edge_segments.len(), 4);
        // Threshold: coverage 127 is unselected, 128 is selected.
        let mut threshold = Mask::none(3, 1);
        threshold.coverage[0] = 127;
        threshold.coverage[1] = 128;
        let outline = threshold.outline();
        assert!(outline.contains(&((1.0, 0.0), (1.0, 1.0))));
        assert!(outline.contains(&((2.0, 0.0), (2.0, 1.0))));
    }

    #[test]
    fn combine_modes() {
        let a = Mask::rect(10, 10, 0.0, 0.0, 6.0, 10.0);
        let b = Mask::rect(10, 10, 4.0, 0.0, 6.0, 10.0);
        let empty = Mask::none(10, 10);

        let replaced = combine(Some(&a), b.clone(), Combine::Replace).expect("nonempty replace");
        assert_eq!(replaced, b);
        assert_eq!(combine(Some(&a), empty.clone(), Combine::Replace), None);
        assert_eq!(combine(None, b.clone(), Combine::Replace), Some(b.clone()));

        let added = combine(Some(&a), b.clone(), Combine::Add).unwrap();
        assert_eq!(added.bounds(), Some((0, 0, 10, 10)));
        assert_eq!(combine(None, b.clone(), Combine::Add), Some(b.clone()));
        assert_eq!(combine(Some(&a), empty.clone(), Combine::Add), Some(a.clone()));

        let subtracted = combine(Some(&a), b.clone(), Combine::Subtract).unwrap();
        assert_eq!(subtracted.bounds(), Some((0, 0, 4, 10)));
        assert_eq!(combine(Some(&a), b.clone(), Combine::Subtract).unwrap().coverage(5, 5), 0);
        assert_eq!(combine(Some(&a), a.clone(), Combine::Subtract), None);
        assert_eq!(combine(None, b.clone(), Combine::Subtract), None);

        let intersected = combine(Some(&a), b.clone(), Combine::Intersect).unwrap();
        assert_eq!(intersected.bounds(), Some((4, 0, 2, 10)));
        assert_eq!(combine(Some(&a), empty, Combine::Intersect), None);
        assert_eq!(combine(None, b, Combine::Intersect), None);
    }

    #[test]
    fn apply_masked_lerps_and_restores_outside() {
        let mut raster = Raster::filled(8, 8, [0, 0, 0, 255]);
        let before = raster.clone();
        raster.fill_rect(0.0, 0.0, 8.0, 8.0, [200, 100, 50, 255]);
        let mask = Mask::rect(8, 8, 0.0, 0.0, 4.0, 8.0);
        let mut half_mask = Mask::none(8, 8);
        for y in 0..8 {
            for x in 0..4 {
                half_mask.coverage[y * 8 + x] = 128;
            }
        }
        apply_masked(&mut raster, &half_mask, &before);
        for y in 0..8 {
            for x in 0..8 {
                let px = raster.pixel(x, y);
                if x < 4 {
                    assert!((px[0] as i32 - 100).abs() <= 1, "px {px:?}");
                    assert!((px[1] as i32 - 50).abs() <= 1, "px {px:?}");
                    assert!((px[2] as i32 - 25).abs() <= 1, "px {px:?}");
                    assert_eq!(px[3], 255);
                } else {
                    assert_eq!(px, [0, 0, 0, 255]);
                }
            }
        }
        // Full-coverage mask leaves the edited side untouched.
        let mut full = Raster::filled(4, 4, [0, 0, 0, 255]);
        let before_full = full.clone();
        full.fill_rect(0.0, 0.0, 4.0, 4.0, [10, 20, 30, 255]);
        let full_mask = Mask::all(4, 4);
        apply_masked(&mut full, &full_mask, &before_full);
        assert_eq!(full.pixel(1, 1), [10, 20, 30, 255]);
        let _ = mask;
    }

    #[test]
    fn apply_masked_avoids_transparent_fringes() {
        // Before transparent, edit paints opaque red at 50% mask coverage.
        let mut raster = Raster::new(1, 1);
        let before = raster.clone();
        raster.fill_rect(0.0, 0.0, 1.0, 1.0, [255, 0, 0, 255]);
        let mut mask = Mask::none(1, 1);
        mask.coverage[0] = 128;
        apply_masked(&mut raster, &mask, &before);
        let px = raster.pixel(0, 0);
        assert_eq!(&px[..3], &[255, 0, 0]);
        assert!((px[3] as i32 - 128).abs() <= 1);

        // Before opaque red, edit erases to transparent at 50% coverage.
        let mut erased = Raster::filled(1, 1, [255, 0, 0, 255]);
        let before_erased = erased.clone();
        erased.map_all(|_, _, _| Some([0, 0, 0, 0]));
        apply_masked(&mut erased, &mask, &before_erased);
        let px = erased.pixel(0, 0);
        assert_eq!(&px[..3], &[255, 0, 0]);
        assert!((px[3] as i32 - 127).abs() <= 1);
    }

    #[test]
    fn apply_masked_only_touches_changed_tiles() {
        let mut raster = Raster::new(TILE * 2, TILE);
        let before = raster.clone();
        let left_before = raster.tile_rev(0, 0);
        let right_before = raster.tile_rev(1, 0);
        // Edit only the left tile, then mask only left half.
        raster.fill_rect(0.0, 0.0, TILE as f32, TILE as f32, [10, 20, 30, 255]);
        let mask = Mask::rect(TILE * 2, TILE, 0.0, 0.0, TILE as f32, TILE as f32);
        apply_masked(&mut raster, &mask, &before);
        assert_ne!(raster.tile_rev(0, 0), left_before);
        assert_eq!(raster.tile_rev(1, 0), right_before);
        assert_eq!(raster.pixel(TILE + 5, 5), [0, 0, 0, 0]);
    }

    #[test]
    fn masked_changes_only_selected_half() {
        let mut raster = Raster::filled(32, 16, [10, 20, 30, 255]);
        let original = raster.clone();
        let mask = Mask::rect(32, 16, 0.0, 0.0, 16.0, 16.0);
        masked(&mut raster, Some(&mask), |r| r.apply_lut(&std::array::from_fn(|i| 255 - i as u8)));
        for y in 0..16 {
            for x in 0..32 {
                let px = raster.pixel(x, y);
                if x < 16 {
                    assert_eq!(px, [245, 235, 225, 255], "left half should change");
                } else {
                    assert_eq!(px, original.pixel(x, y), "right half must stay original");
                }
            }
        }
        assert_eq!(masked(&mut raster, None, |r| r.pixel(0, 0)), [245, 235, 225, 255]);
        raster.fill_rect(0.0, 0.0, 32.0, 16.0, [1, 2, 3, 255]);
        let returned = masked(&mut raster, None, |r| {
            r.fill_rect(16.0, 0.0, 16.0, 16.0, [9, 9, 9, 255]);
            42
        });
        assert_eq!(returned, 42);
        assert_eq!(raster.pixel(20, 5), [9, 9, 9, 255]);
    }

    #[test]
    fn polygon_2000_points_4000x3000_is_fast() {
        use std::f32::consts::TAU;
        use std::time::Instant;
        let points: Vec<(f32, f32)> = (0..2000)
            .map(|i| {
                let angle = i as f32 / 2000.0 * TAU;
                (2000.0 + angle.cos() * 1700.0, 1500.0 + angle.sin() * 1200.0)
            })
            .collect();
        let start = Instant::now();
        let mask = Mask::polygon(4000, 3000, &points);
        let elapsed = start.elapsed();
        assert_eq!(mask.coverage(2000, 1500), 255);
        assert_eq!(mask.coverage(0, 0), 0);
        assert!(elapsed.as_secs_f32() < 2.0, "polygon took {elapsed:?}");
    }
}
