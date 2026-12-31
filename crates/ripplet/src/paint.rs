//! Drawing CPU-generated pixels in GPUI without leaks or wasted work.
//!
//! GPUI uploads every [`RenderImage`] you paint into its GPU texture atlas and
//! keeps it there for as long as something holds the image. An app that draws
//! pixels itself (a ray tracer, a chart, a video frame, a generated texture)
//! has to keep the ones it still needs, let go of the others in time, and not
//! render again what did not change.
//!
//! [`FrameImages`] handles both. Give each image a key that captures every input
//! that affects its pixels. If the key matches last frame's, the image is reused
//! and nothing is rendered or uploaded. Images not used in a frame are freed in
//! [`FrameImages::finish`].
//!
//! When pixels arrive later instead of during paint (pages from a document
//! renderer, map tiles, decoded photos, video frames from a worker), use
//! [`AsyncImages`]: views ask for what they need each frame, paint what's
//! ready (or the nearest stand-in, such as the same tile at another zoom),
//! and the cache reports what's missing and frees what's unused.
//!
//! Images look sharpest when each image pixel lands on exactly one screen
//! pixel. [`snap_to_pixels`] and [`device_size`] help size a request to the
//! screen, and [`paint_pixel_exact`] paints an image that way.
//!
//! ```no_run
//! # use ripplet::gpui::{Bounds, Pixels};
//! # use ripplet::paint::{FloatKey, FrameImages, PixelBuffer};
//! # fn render_my_pixels() -> Option<(Bounds<Pixels>, PixelBuffer)> {
//! #     None
//! # }
//! # fn draw(window: &mut ripplet::gpui::Window) {
//! #     let (camera_yaw, camera_pitch, zoom) = (0.0f32, 0.0f32, 1.0f32);
//! #     let mut images = FrameImages::new();
//! let key = ripplet::paint::key(&[camera_yaw.bits(), camera_pitch.bits(), zoom.bits()]);
//! images.paint(window, key, || render_my_pixels().map(|(bounds, pixels)| (pixels, bounds)));
//! // ... after the last paint of the frame:
//! images.finish(window);
//! # }
//! # fn main() {}
//! ```

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use gpui::{Bounds, Corners, Pixels, Point, RenderImage, Size, Window, point, px, size};

/// A BGRA8 pixel buffer (GPUI's native image layout), straight alpha.
#[non_exhaustive]
pub struct PixelBuffer {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes in B, G, R, A order.
    pub bgra: Vec<u8>,
}

impl PixelBuffer {
    /// Wraps BGRA bytes. Returns `None` if the length doesn't match the size.
    pub fn from_bgra(width: u32, height: u32, bgra: Vec<u8>) -> Option<Self> {
        let size = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        (bgra.len() == size).then_some(PixelBuffer { width, height, bgra })
    }

    /// Converts RGBA bytes (the usual order) to GPUI's BGRA, in place.
    pub fn from_rgba(width: u32, height: u32, mut rgba: Vec<u8>) -> Option<Self> {
        for px in rgba.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        Self::from_bgra(width, height, rgba)
    }

    /// Uploadable GPUI image.
    pub fn into_image(self) -> Arc<RenderImage> {
        let buffer = image::RgbaImage::from_raw(self.width, self.height, self.bgra)
            .expect("PixelBuffer size was checked on construction");
        Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))
    }
}

/// Hashes any value into a cache key. Floats: hash `f32::to_bits` (see [`FloatKey`]).
pub fn key(value: &impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

/// Makes floats hashable for [`key`] by their exact bits.
pub trait FloatKey {
    /// The exact bit pattern, which can be hashed.
    type Bits: Hash;
    /// Returns the value's bits.
    fn bits(&self) -> Self::Bits;
}

impl FloatKey for f32 {
    type Bits = u32;
    fn bits(&self) -> u32 {
        self.to_bits()
    }
}

impl FloatKey for f64 {
    type Bits = u64;
    fn bits(&self) -> u64 {
        self.to_bits()
    }
}

impl<const N: usize> FloatKey for [f32; N] {
    type Bits = [u32; N];
    fn bits(&self) -> [u32; N] {
        self.map(f32::to_bits)
    }
}

struct Entry {
    image: Arc<RenderImage>,
    bounds: Bounds<Pixels>,
}

// The GPU keeps an image until it's told to drop it, also after the view that
// painted it is gone.
impl Drop for FrameImages {
    fn drop(&mut self) {
        for (_, entry) in self.previous.drain().chain(self.current.drain()) {
            crate::scheduler::free_image_later(entry.image);
        }
    }
}

impl<K> Drop for AsyncImages<K> {
    fn drop(&mut self) {
        let images = self.images.drain().map(|(_, slot)| slot.image);
        images.chain(self.retired.drain(..)).for_each(crate::scheduler::free_image_later);
    }
}

/// A per-frame cache of painted images. See the [module docs](self).
#[derive(Default)]
pub struct FrameImages {
    previous: HashMap<u64, Entry>,
    current: HashMap<u64, Entry>,
    rendered: usize,
    reused: usize,
}

impl FrameImages {
    /// An empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// Paints the image for `key`. `render` runs only if no image with this key
    /// was painted last frame (or earlier this frame). It returns the pixels
    /// and where to put them, or `None` to paint nothing.
    pub fn paint(
        &mut self,
        window: &mut Window,
        key: u64,
        render: impl FnOnce() -> Option<(PixelBuffer, Bounds<Pixels>)>,
    ) {
        let entry = match self.current.remove(&key).or_else(|| self.previous.remove(&key)) {
            Some(entry) => {
                self.reused += 1;
                entry
            }
            None => {
                let Some((pixels, bounds)) = render() else { return };
                self.rendered += 1;
                Entry { image: pixels.into_image(), bounds }
            }
        };
        let _ =
            window.paint_image(entry.bounds, entry.bounds, Corners::default(), entry.image.clone(), 0, false);
        self.current.insert(key, entry);
    }

    /// Like [`paint`](Self::paint), but the cached pixels don't depend on
    /// where they go: `render` runs only when `key` is new, and the image is
    /// painted into `bounds` (scaled to fit) every time. Use it for content
    /// that pans and zooms, such as the tiles of a canvas.
    pub fn paint_in(
        &mut self,
        window: &mut Window,
        key: u64,
        bounds: Bounds<Pixels>,
        render: impl FnOnce() -> Option<PixelBuffer>,
    ) {
        let image = match self.current.remove(&key).or_else(|| self.previous.remove(&key)) {
            Some(entry) => {
                self.reused += 1;
                entry.image
            }
            None => {
                let Some(pixels) = render() else { return };
                self.rendered += 1;
                pixels.into_image()
            }
        };
        let _ = window.paint_image(bounds, bounds, Corners::default(), image.clone(), 0, false);
        self.current.insert(key, Entry { image, bounds });
    }

    /// Ends the frame: frees every image that wasn't painted this frame.
    /// Call it once, after the last [`paint`](Self::paint) of the frame.
    pub fn finish(&mut self, window: &mut Window) {
        for (_, stale) in self.previous.drain() {
            let _ = window.drop_image(stale.image);
        }
        std::mem::swap(&mut self.previous, &mut self.current);
    }

    /// (rendered, reused) counts since the last call: handy for perf overlays and tests.
    pub fn take_stats(&mut self) -> (usize, usize) {
        let stats = (self.rendered, self.reused);
        (self.rendered, self.reused) = (0, 0);
        stats
    }
}

/// Snaps `bounds` to the device pixel grid (`scale_factor` device pixels per
/// logical pixel, from `window.scale_factor()`): the origin and size are
/// rounded to whole device pixels. Content painted at snapped bounds isn't
/// smeared across pixel boundaries.
pub fn snap_to_pixels(bounds: Bounds<Pixels>, scale_factor: f32) -> Bounds<Pixels> {
    let snap = |v: Pixels| px((f32::from(v) * scale_factor).round() / scale_factor);
    Bounds::new(
        point(snap(bounds.origin.x), snap(bounds.origin.y)),
        size(snap(bounds.size.width), snap(bounds.size.height)),
    )
}

/// How many device pixels `size` covers (rounded, at least 1 each way): the
/// size to render an image at so it maps one to one onto the screen.
pub fn device_size(size: Size<Pixels>, scale_factor: f32) -> (u32, u32) {
    let to_px = |v: Pixels| (f32::from(v) * scale_factor).round().max(1.) as u32;
    (to_px(size.width), to_px(size.height))
}

/// Paints `image` at its natural size with its top-left corner at `origin`
/// (snapped to the device pixel grid): one image pixel per device pixel, the
/// sharpest an image can look. Returns where it was painted.
pub fn paint_pixel_exact(
    window: &mut Window,
    image: Arc<RenderImage>,
    origin: Point<Pixels>,
) -> Bounds<Pixels> {
    let scale = window.scale_factor();
    let natural = image.size(0);
    let bounds =
        Bounds::new(origin, size(px(natural.width.0 as f32 / scale), px(natural.height.0 as f32 / scale)));
    let bounds = snap_to_pixels(bounds, scale);
    let _ = window.paint_image(bounds, bounds, Corners::default(), image, 0, false);
    bounds
}

struct AsyncSlot {
    image: Arc<RenderImage>,
    last_used: u64,
    bytes: usize,
}

/// GPU images whose pixels arrive asynchronously, keyed by `K` (say, page
/// and size, or tile and zoom). See the [module docs](self).
///
/// Each frame:
/// 1. views call [`want`](Self::want) for every image they show (and any
///    they'll show soon), and paint [`get`](Self::get) or
///    [`get_or_nearest`](Self::get_or_nearest);
/// 2. after the last view, [`finish`](Self::finish) returns the keys wanted
///    but missing, to send to the loader, and frees images unused this frame
///    beyond the memory budget, least recently used first;
/// 3. as pixels arrive, [`insert`](Self::insert) them and re-render the views
///    (a signal they read is simplest).
///
/// ```no_run
/// # use ripplet::paint::{AsyncImages, PixelBuffer};
/// # use ripplet::gpui::{Bounds, Pixels, Window};
/// # fn start_loading(_tile: (u32, u32, u8)) {}
/// # fn draw(window: &mut Window, images: &mut AsyncImages<(u32, u32, u8)>, at: Bounds<Pixels>) {
/// let tile = (12, 7, 3); // x, y, zoom
/// images.want(tile);
/// // While zoom 3 loads, show the same tile at the closest zoom we have.
/// let image = images.get_or_nearest(&tile, |&(x, y, z)| {
///     (x == tile.0 && y == tile.1).then(|| u64::from(z.abs_diff(tile.2)))
/// });
/// if let Some(image) = image {
///     let _ = window.paint_image(at, at, Default::default(), image, 0, false);
/// }
/// // After the last view of the frame:
/// for missing in images.finish(window) {
///     start_loading(missing);
/// }
/// # }
/// # fn main() {}
/// ```
pub struct AsyncImages<K> {
    images: HashMap<K, AsyncSlot>,
    wanted: Vec<K>,
    wanted_set: HashSet<K>,
    retired: Vec<Arc<RenderImage>>,
    frame: u64,
    budget: usize,
}

impl<K: Clone + Eq + Hash> AsyncImages<K> {
    /// An empty cache that keeps up to `spare_bytes` of images that no view
    /// used this frame (so scrolling back or zooming out finds them ready).
    /// Images used or wanted this frame are always kept.
    pub fn new(spare_bytes: usize) -> Self {
        AsyncImages {
            images: HashMap::new(),
            wanted: Vec::new(),
            wanted_set: HashSet::new(),
            retired: Vec::new(),
            frame: 0,
            budget: spare_bytes,
        }
    }

    /// Asks for `key` this frame. Asking twice is the same as once; the
    /// order of first asks is the order [`finish`](Self::finish) reports.
    pub fn want(&mut self, key: K) {
        if self.wanted_set.insert(key.clone()) {
            self.wanted.push(key);
        }
    }

    /// The image for `key`, if it's ready. Marks it used this frame.
    pub fn get(&mut self, key: &K) -> Option<Arc<RenderImage>> {
        let slot = self.images.get_mut(key)?;
        slot.last_used = self.frame;
        Some(slot.image.clone())
    }

    /// The image for `key` if it's ready, otherwise the ready image with the
    /// smallest `distance` (keys it returns `None` for don't qualify): a
    /// stand-in to paint while the exact one loads. Marks what it returns
    /// used this frame.
    pub fn get_or_nearest(
        &mut self,
        key: &K,
        distance: impl Fn(&K) -> Option<u64>,
    ) -> Option<Arc<RenderImage>> {
        if self.images.contains_key(key) {
            return self.get(key);
        }
        let nearest =
            self.images.keys().filter_map(|k| distance(k).map(|d| (d, k))).min_by_key(|(d, _)| *d)?.1.clone();
        self.get(&nearest)
    }

    /// Whether the image for `key` is ready.
    pub fn contains(&self, key: &K) -> bool {
        self.images.contains_key(key)
    }

    /// Stores the pixels for `key`, replacing any image it had (the old one
    /// is freed at the next [`finish`](Self::finish)).
    pub fn insert(&mut self, key: K, pixels: PixelBuffer) {
        let bytes = pixels.bgra.len();
        let slot = AsyncSlot { image: pixels.into_image(), last_used: self.frame, bytes };
        if let Some(old) = self.images.insert(key, slot) {
            self.retired.push(old.image);
        }
    }

    /// The keys wanted so far this frame that aren't ready, in the order
    /// they were first wanted.
    pub fn missing(&self) -> Vec<K> {
        self.wanted.iter().filter(|k| !self.images.contains_key(k)).cloned().collect()
    }

    /// Drops every image whose key `keep` rejects (say, a closed document's,
    /// or everything rendered before an edit). They're freed at the next
    /// [`finish`](Self::finish).
    pub fn retain(&mut self, keep: impl Fn(&K) -> bool) {
        let gone: Vec<K> = self.images.keys().filter(|k| !keep(k)).cloned().collect();
        for key in gone {
            if let Some(slot) = self.images.remove(&key) {
                self.retired.push(slot.image);
            }
        }
    }

    /// Ends the frame: returns the keys wanted but missing (in first-wanted
    /// order), evicts unused images beyond the budget, and frees evicted
    /// images from the GPU. Call it once per frame, after the last view.
    pub fn finish(&mut self, window: &mut Window) -> Vec<K> {
        let missing = self.missing();
        self.wanted.clear();
        let wanted = std::mem::take(&mut self.wanted_set);
        let frame = self.frame;
        // Asked for ahead of time counts as used. Thrown away, it would be
        // missing in the next frame, and load again without end.
        for key in &wanted {
            if let Some(slot) = self.images.get_mut(key) {
                slot.last_used = frame;
            }
        }
        let mut spare: Vec<(K, u64, usize)> = self
            .images
            .iter()
            .filter(|(_, s)| s.last_used != frame)
            .map(|(k, s)| (k.clone(), s.last_used, s.bytes))
            .collect();
        spare.sort_by_key(|(_, used, _)| std::cmp::Reverse(*used));
        let mut kept = 0;
        for (key, _, bytes) in spare {
            kept += bytes;
            if kept > self.budget
                && let Some(slot) = self.images.remove(&key)
            {
                self.retired.push(slot.image);
            }
        }
        for image in self.retired.drain(..) {
            let _ = window.drop_image(image);
        }
        self.frame += 1;
        missing
    }

    /// How many images are cached, and their size in bytes.
    pub fn usage(&self) -> (usize, usize) {
        (self.images.len(), self.images.values().map(|s| s.bytes).sum())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_no_buffer_can_have_is_refused() {
        assert!(PixelBuffer::from_bgra(u32::MAX, u32::MAX, Vec::new()).is_none());
        assert!(PixelBuffer::from_bgra(1 << 31, 1 << 31, Vec::new()).is_none());
    }

    #[test]
    fn snapping_rounds_to_device_pixels() {
        let b = Bounds::new(point(px(10.3), px(4.9)), size(px(100.4), px(50.)));
        let s = snap_to_pixels(b, 1.25);
        // 10.3 * 1.25 = 12.875 -> 13 device px -> 10.4 logical.
        assert_eq!(f32::from(s.origin.x), 13. / 1.25);
        assert_eq!(f32::from(s.origin.y), 6. / 1.25);
        assert_eq!(f32::from(s.size.width), 126. / 1.25);
        assert_eq!(device_size(b.size, 1.25), (126, 63));
        assert_eq!(device_size(size(px(0.), px(0.2)), 2.), (1, 1), "never zero");
    }

    #[test]
    fn async_images_report_missing_and_fall_back_to_the_nearest() {
        let pixels = |w: u32| PixelBuffer::from_rgba(w, 1, vec![255; w as usize * 4]).unwrap();
        let mut images: AsyncImages<(u32, u32)> = AsyncImages::new(0);
        images.want((1, 200));
        images.want((2, 200));
        images.want((1, 200));
        assert_eq!(images.missing(), vec![(1, 200), (2, 200)], "first-wanted order, no repeats");

        images.insert((1, 100), pixels(100));
        images.insert((1, 400), pixels(400));
        assert!(images.get(&(1, 200)).is_none());
        let nearest = images
            .get_or_nearest(&(1, 200), |&(page, w)| (page == 1).then(|| u64::from(w.abs_diff(200))))
            .unwrap();
        assert_eq!(nearest.size(0).width.0, 100, "closest size wins");
        assert!(images.get_or_nearest(&(2, 200), |&(page, _)| (page == 2).then_some(0)).is_none());

        images.insert((1, 200), pixels(200));
        assert_eq!(images.missing(), vec![(2, 200)]);
        assert_eq!(images.usage(), (3, 4 * (100 + 400 + 200)));
        images.retain(|&(_, w)| w != 400);
        assert_eq!(images.usage().0, 2);
    }

    #[gpui::test]
    fn pictures_wanted_ahead_of_time_stay(cx: &mut gpui::TestAppContext) {
        let cx = cx.add_empty_window();
        let pixels = || PixelBuffer::from_rgba(1, 1, vec![255; 4]).unwrap();
        let mut images: AsyncImages<u32> = AsyncImages::new(0);
        for round in 0..2 {
            (0..5).for_each(|key| images.want(key));
            let missing = cx.update(|window, _| images.finish(window));
            assert_eq!(missing.len(), if round == 0 { 5 } else { 0 }, "loaded once, never painted");
            missing.into_iter().for_each(|key| images.insert(key, pixels()));
        }
        cx.update(|window, _| images.finish(window));
        assert_eq!(images.usage().0, 0, "gone once nobody asks");
    }

    #[test]
    fn rgba_is_swizzled_to_bgra() {
        let p = PixelBuffer::from_rgba(1, 1, vec![1, 2, 3, 4]).unwrap();
        assert_eq!(p.bgra, vec![3, 2, 1, 4]);
        assert!(PixelBuffer::from_bgra(2, 2, vec![0; 4]).is_none());
    }

    #[test]
    fn keys_distinguish_float_bits() {
        assert_ne!(key(&(1.0f32.bits(), 7)), key(&(1.0000001f32.bits(), 7)));
        assert_eq!(key(&[0.5f32, 2.0].bits()), key(&[0.5f32, 2.0].bits()));
    }
}
