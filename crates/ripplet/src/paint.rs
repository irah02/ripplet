//! Drawing CPU-generated pixels in GPUI without leaks or wasted work.
//!
//! GPUI uploads every [`RenderImage`] you paint into its GPU texture atlas and
//! keeps it there until you call `window.drop_image`. An app that renders a
//! new image every frame (a ray tracer, a chart, a video frame, a generated
//! texture) has to track and free last frame's images by hand, or GPU memory
//! grows without bound. It also re-renders pixels that did not change.
//!
//! [`FrameImages`] handles both. Give each image a key that captures every input
//! that affects its pixels. If the key matches last frame's, the image is reused
//! and nothing is rendered or uploaded. Images not used in a frame are freed in
//! [`FrameImages::finish`].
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

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use gpui::{Bounds, Corners, Pixels, RenderImage, Window};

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
        (bgra.len() == width as usize * height as usize * 4).then_some(PixelBuffer { width, height, bgra })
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

#[cfg(test)]
mod tests {
    use super::*;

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
