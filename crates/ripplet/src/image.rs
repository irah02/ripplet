//! [`image()`]: decodes encoded image bytes or a file off the UI thread and
//! shows the result, freeing the GPU texture when the image changes or the
//! component unmounts. A picture that would need more than 512 MB of memory
//! is refused.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # fn main() {
//! # let avatar_bytes = Vec::<u8>::new();
//! div().size(px(48.)).rounded_full().overflow_hidden().child(image(avatar_bytes.clone()));
//! # }
//! ```

use std::cell::RefCell;
use std::panic::Location;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use image::ImageDecoder as _;

use gpui::{
    App, ElementId, ImageSource, InteractiveElement, IntoElement, ObjectFit, ParentElement, RenderImage,
    SharedString, Styled, StyledImage, Window, div, img,
};
use ripplet_reactive::{Signal, derived, on_cleanup, signal, watch};

use crate::component::Component;
use crate::paint::PixelBuffer;
use crate::scheduler::{free_image_later, spawn_background, spawn_local};
use crate::ui::use_theme;

/// What [`image()`] shows: encoded bytes (PNG, JPEG, GIF, WebP) or a file.
#[derive(Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum ImageData {
    /// Encoded image bytes (PNG, JPEG, GIF or WebP).
    Bytes(Arc<[u8]>),
    /// A path to an image file, loaded on a background thread.
    File(PathBuf),
}

impl From<Vec<u8>> for ImageData {
    fn from(bytes: Vec<u8>) -> Self {
        ImageData::Bytes(bytes.into())
    }
}
impl From<Arc<[u8]>> for ImageData {
    fn from(bytes: Arc<[u8]>) -> Self {
        ImageData::Bytes(bytes)
    }
}
impl From<&[u8]> for ImageData {
    fn from(bytes: &[u8]) -> Self {
        ImageData::Bytes(bytes.into())
    }
}
impl From<PathBuf> for ImageData {
    fn from(path: PathBuf) -> Self {
        ImageData::File(path)
    }
}
impl From<&Path> for ImageData {
    fn from(path: &Path) -> Self {
        ImageData::File(path.to_path_buf())
    }
}

#[derive(Clone)]
enum Loaded {
    Loading,
    Ready(Arc<RenderImage>),
    Failed(SharedString),
}

/// Shows an image decoded in the background. While it loads, and if it
/// fails, it shows a neutral placeholder filling the same box. It fills its
/// parent and keeps its aspect ratio (see [`Image::fit`]); size the parent.
/// Photos are turned the way up they were taken; of an animated picture, the
/// first frame is shown.
#[track_caller]
pub fn image(data: impl Into<ImageData>) -> Image {
    Image { data: data.into(), fit: ObjectFit::Contain, location: Location::caller(), key: None }
}

/// Builder returned by [`image()`]. Usable directly as a child element.
pub struct Image {
    data: ImageData,
    fit: ObjectFit,
    location: &'static Location<'static>,
    key: Option<ElementId>,
}

impl Image {
    /// How the image fills its box. Defaults to `Contain`.
    pub fn fit(mut self, fit: ObjectFit) -> Self {
        self.fit = fit;
        self
    }

    /// Explicit identity, for images rendered in a list.
    pub fn key(mut self, key: impl Into<ElementId>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Converts the builder into a [`Component`].
    pub fn into_component(self) -> Component {
        let Image { data, fit, location, key } = self;
        let component = Component::with_props(location, Props { data, fit }, move |props, _, _| setup(props));
        match key {
            Some(key) => component.key(key),
            None => component,
        }
    }
}

impl IntoElement for Image {
    type Element = <Component as IntoElement>::Element;

    fn into_element(self) -> Self::Element {
        self.into_component().into_element()
    }
}

struct Props {
    data: ImageData,
    fit: ObjectFit,
}

impl PartialEq for Props {
    fn eq(&self, other: &Self) -> bool {
        std::mem::discriminant(&self.fit) == std::mem::discriminant(&other.fit) && self.data == other.data
    }
}

fn setup(props: Signal<Props>) -> impl FnMut(&mut Window, &mut App) -> gpui::AnyElement {
    // Its own memo, so a new `fit` doesn't decode the image again.
    let data = derived(move || props.with(|p| p.data.clone()));
    let loaded = signal(Loaded::Loading);
    let replace = move |next: Loaded| {
        loaded.update(|current| {
            if let Loaded::Ready(old) = std::mem::replace(current, next) {
                free_image_later(old);
            }
        })
    };
    // Dropping the task cancels a decode whose result is no longer wanted.
    let task: Rc<RefCell<Option<gpui::Task<()>>>> = Rc::default();
    let pending = task.clone();
    watch(
        move || data.get(),
        move |data, _| {
            let data = data.clone();
            *pending.borrow_mut() = Some(spawn_local(async move {
                let decoded = spawn_background(async move { decode(&data) }).await;
                replace(match decoded {
                    Ok(image) => Loaded::Ready(image),
                    Err(e) => Loaded::Failed(e.into()),
                });
            }));
        },
        true,
    );
    on_cleanup(move || {
        task.borrow_mut().take();
        if let Loaded::Ready(image) = loaded.get_untracked() {
            free_image_later(image);
        }
    });

    move |_, _| match loaded.get() {
        Loaded::Ready(image) => img(ImageSource::Render(image))
            .size_full()
            .object_fit(props.with(|p| copy_fit(&p.fit)))
            .debug_selector(|| "ripplet-image".into())
            .into_any_element(),
        Loaded::Loading => placeholder("ripplet-image-loading", None),
        Loaded::Failed(e) => placeholder("ripplet-image-error", Some(e)),
    }
}

fn placeholder(selector: &'static str, error: Option<SharedString>) -> gpui::AnyElement {
    let t = use_theme();
    let el = div().size_full().bg(t.border.opacity(0.4)).debug_selector(move || selector.into());
    match error {
        // Screen readers get the reason; sighted users see an empty box.
        Some(e) => el.child(div().size_0().overflow_hidden().child(e)).into_any_element(),
        None => el.into_any_element(),
    }
}

fn decode(data: &ImageData) -> Result<Arc<RenderImage>, String> {
    let bytes = match data {
        ImageData::Bytes(bytes) => bytes.clone(),
        ImageData::File(path) => {
            std::fs::read(path).map_err(|e| format!("can't read {}: {e}", path.display()))?.into()
        }
    };
    let rgba = upright(&bytes).map_err(|e| format!("can't decode image: {e}"))?.into_rgba8();
    let rgba = fit_texture(rgba);
    let (w, h) = rgba.dimensions();
    PixelBuffer::from_rgba(w, h, rgba.into_raw())
        .map(PixelBuffer::into_image)
        .ok_or_else(|| "image has no pixels".to_string())
}

/// Decodes the picture the way up its camera was held.
fn upright(bytes: &[u8]) -> image::ImageResult<image::DynamicImage> {
    let mut decoder =
        image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?.into_decoder()?;
    // `from_decoder` checks no limit itself: a small file can claim a picture
    // of many gigabytes, and running out of memory ends the app.
    let (width, height) = decoder.dimensions();
    let rgba = u64::from(width) * u64::from(height) * 4;
    image::Limits::default().reserve(decoder.total_bytes().max(rgba))?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut picture = image::DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(orientation);
    Ok(picture)
}

/// The longest side every graphics card takes. GPUI shows nothing of a longer
/// picture.
const LONGEST: u32 = 8192;

fn fit_texture(picture: image::RgbaImage) -> image::RgbaImage {
    let (w, h) = picture.dimensions();
    if w.max(h) <= LONGEST {
        return picture;
    }
    let scale = f64::from(LONGEST) / f64::from(w.max(h));
    let part = |side: u32| ((f64::from(side) * scale).round() as u32).clamp(1, LONGEST);
    image::imageops::thumbnail(&picture, part(w), part(h))
}

/// `ObjectFit` isn't `Clone`; rebuild it for each render.
fn copy_fit(fit: &ObjectFit) -> ObjectFit {
    match fit {
        ObjectFit::Fill => ObjectFit::Fill,
        ObjectFit::Contain => ObjectFit::Contain,
        ObjectFit::Cover => ObjectFit::Cover,
        ObjectFit::ScaleDown => ObjectFit::ScaleDown,
        ObjectFit::None => ObjectFit::None,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    /// A JPEG that says which way up its camera was held.
    fn turned(width: u32, height: u32, orientation: u8) -> Vec<u8> {
        let mut jpeg = Vec::new();
        image::RgbImage::from_pixel(width, height, image::Rgb([200, 30, 30]))
            .write_to(&mut Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
            .unwrap();
        let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".to_vec();
        exif.extend([orientation, 0, 0, 0, 0, 0, 0]);
        let mut out = jpeg[..2].to_vec();
        out.extend([0xff, 0xe1]);
        out.extend((exif.len() as u16 + 2).to_be_bytes());
        out.extend(exif);
        out.extend(&jpeg[2..]);
        out
    }

    #[test]
    fn photos_are_shown_upright() {
        let size = |orientation| {
            let size = decode(&turned(20, 10, orientation).into()).unwrap().size(0);
            (size.width.0, size.height.0)
        };
        assert_eq!((size(1), size(6)), ((20, 10), (10, 20)));
    }

    #[test]
    fn a_picture_too_long_for_the_graphics_card_is_made_smaller() {
        let long = fit_texture(image::RgbaImage::new(20_000, 10));
        assert_eq!(long.dimensions(), (8192, 4));
    }

    /// Its header claims 60,000 pixels each way; there is nothing behind it.
    #[test]
    fn a_picture_too_large_for_memory_is_refused() {
        let mut png = Vec::new();
        image::RgbaImage::new(1, 1).write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        png[16..24].copy_from_slice(&[0, 0, 0xea, 0x60, 0, 0, 0xea, 0x60]);
        let mut crc = !0u32;
        for byte in &png[12..29] {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 { crc >> 1 ^ 0xedb8_8320 } else { crc >> 1 };
            }
        }
        png[29..33].copy_from_slice(&(!crc).to_be_bytes());
        let error = upright(&png).unwrap_err();
        assert!(matches!(error, image::ImageError::Limits(_)), "{error}");
    }
}
