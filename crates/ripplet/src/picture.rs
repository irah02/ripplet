//! Picture tests. See [`Picture`].

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{HeadlessAppContext, SharedString, px, size};
use image::RgbaImage;

use crate::component::Component;
use crate::ui::Theme;

/// Draws a component without opening a window, and compares it with a saved
/// picture, to catch what other tests can't see: a wrong colour, a lost
/// border, text over text.
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # fn price_tag(_: u32) -> Component { component(|| |_, _| div()) }
/// use ripplet::testing::Picture;
///
/// #[test]
/// fn a_price_tag_looks_right() {
///     Picture::new("price-tag").size(200., 80.).check(|| price_tag(12));
/// }
/// ```
///
/// The first run saves `tests/pictures/price-tag.png`: look at it, then
/// commit it. When a later run draws something else, the test fails and puts
/// what it drew in `target/pictures/`. If the change is what you wanted, run
/// the tests with `RIPPLET_PICTURES=update` to save the new look.
///
/// It draws with the computer's real fonts and graphics, on Linux and macOS.
/// Where GPUI can't draw without a window (Windows, or a machine without a
/// graphics driver) the check is skipped, with a line saying so;
/// `RIPPLET_PICTURES=require` fails instead, so CI can't skip it unnoticed.
///
/// Text looks a little different between systems. Give the picture its
/// [`font`](Self::font), and compare on one system: the one whose pictures
/// you commit.
#[must_use = "call `check` or `draw`"]
pub struct Picture {
    name: String,
    size: (f32, f32),
    theme: Theme,
    fonts: Vec<&'static [u8]>,
    font_family: Option<SharedString>,
    tolerance: f32,
}

/// How far a colour channel may be off before a pixel counts as different:
/// drivers round differently.
const CLOSE: u8 = 8;

impl Picture {
    /// A picture saved under `name`, 400 × 300 in the dark theme unless said
    /// otherwise.
    pub fn new(name: impl Into<String>) -> Self {
        Picture {
            name: name.into(),
            size: (400., 300.),
            theme: Theme::dark(),
            fonts: Vec::new(),
            font_family: None,
            tolerance: 0.001,
        }
    }

    /// The window's size, in logical pixels.
    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.size = (width, height);
        self
    }

    /// The theme to draw with.
    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }

    /// Embeds a font and makes it the default, so that text looks the same
    /// whatever fonts the machine has.
    pub fn font(mut self, bytes: &'static [u8], family: impl Into<SharedString>) -> Self {
        self.fonts.push(bytes);
        self.font_family = Some(family.into());
        self
    }

    /// The share of pixels that may differ, from 0 to 1 (default 0.001).
    pub fn tolerance(mut self, share: f32) -> Self {
        self.tolerance = share;
        self
    }

    /// Draws `root` once everything it started has settled. `Ok(None)` where
    /// GPUI can't draw without a window.
    pub fn draw(self, root: impl FnOnce() -> Component + 'static) -> Result<Option<RgbaImage>, String> {
        // Without a renderer GPUI would draw nothing, and not say so.
        // Asked once: starting a graphics device takes a while.
        static CAN_DRAW: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !CAN_DRAW.get_or_init(|| matches!(gpui_platform::current_headless_renderer(), Ok(Some(_)))) {
            return Ok(None);
        }
        let text = text_system();
        let assets = Arc::new(crate::icons::Assets(Vec::new()));
        let mut cx =
            HeadlessAppContext::with_platform(text, assets, gpui_platform::current_headless_renderer);
        let Picture { size: (width, height), theme, fonts, font_family, .. } = self;
        let font_family = cx.update(|cx| {
            crate::init(cx);
            let fonts = fonts.into_iter().map(std::borrow::Cow::Borrowed).collect();
            cx.text_system().add_fonts(fonts).map_err(|e| e.to_string())?;
            Ok::<_, String>(font_family.or_else(|| crate::app::default_font_family(cx)))
        })?;
        let window = cx
            .open_window(size(px(width), px(height)), |window, cx| {
                crate::app::shell(theme, font_family, root, window, cx)
            })
            .map_err(|e| e.to_string())?;
        cx.run_until_parked();
        let picture = cx.capture_screenshot(window.into()).map_err(|e| e.to_string())?;
        Ok(Some(picture))
    }

    /// Draws `root` and compares it with the saved picture, or saves it if
    /// there is none yet. Panics if they differ.
    pub fn check(self, root: impl FnOnce() -> Component + 'static) {
        let mode = std::env::var("RIPPLET_PICTURES").unwrap_or_default();
        let (name, tolerance) = (self.name.clone(), self.tolerance);
        let drawn = match self.draw(root) {
            Ok(Some(drawn)) => drawn,
            Ok(None) if mode == "require" => {
                panic!("picture `{name}`: this machine can't draw without a window")
            }
            Ok(None) => {
                eprintln!("picture `{name}` skipped: this machine can't draw without a window");
                return;
            }
            Err(e) => panic!("picture `{name}` couldn't be drawn: {e}"),
        };
        // Tests run in their package's folder.
        let saved = Path::new("tests/pictures").join(format!("{name}.png"));
        if mode == "update" || !saved.exists() {
            assert!(
                mode != "require" || saved.exists(),
                "picture `{name}` was never saved: run the test without RIPPLET_PICTURES=require, then commit {}",
                saved.display()
            );
            save(&drawn, &saved);
            eprintln!("picture `{name}` saved: look at {}", saved.display());
            return;
        }
        let expected =
            image::open(&saved).unwrap_or_else(|e| panic!("{}: {e}", saved.display())).into_rgba8();
        if let Some(problem) = difference(&expected, &drawn, tolerance) {
            let target = target_dir();
            let new = target.join("pictures").join(format!("{name}.png"));
            save(&drawn, &new);
            panic!(
                "picture `{name}` {problem}.\n  saved: {}\n  drawn: {}\n\
                 If the new look is right, run the test with RIPPLET_PICTURES=update.",
                saved.display(),
                new.display()
            );
        }
    }
}

/// Cargo's target folder. A test runs in its package's folder, which in a
/// workspace is another one, so it is found from the test program in it.
fn target_dir() -> PathBuf {
    let program = std::env::current_exe().unwrap_or_default();
    let mut above = program.ancestors().skip(1);
    above
        .find(|folder| folder.join("CACHEDIR.TAG").exists())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from))
        .unwrap_or_else(|| "target".into())
}

/// The system's own text drawing. On macOS the platform that usually provides
/// it can only be made on the main thread, and tests run on others.
fn text_system() -> Arc<dyn gpui::PlatformTextSystem> {
    #[cfg(target_os = "macos")]
    return Arc::new(gpui_platform_apple::AppleTextSystem::new());
    #[cfg(not(target_os = "macos"))]
    gpui_platform::current_platform(true).text_system()
}

fn save(picture: &RgbaImage, path: &Path) {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).unwrap_or_else(|e| panic!("{}: {e}", folder.display()));
    }
    picture.save(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

/// What is different, if more than `tolerance` of the pixels are.
fn difference(a: &RgbaImage, b: &RgbaImage, tolerance: f32) -> Option<String> {
    if a.dimensions() != b.dimensions() {
        let ((aw, ah), (bw, bh)) = (a.dimensions(), b.dimensions());
        return Some(format!("is {bw} × {bh} pixels, but was {aw} × {ah}"));
    }
    let far = |(a, b): (&u8, &u8)| a.abs_diff(*b) > CLOSE;
    let mut count = 0u32;
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for ((x, y, a), b) in a.enumerate_pixels().zip(b.pixels()) {
        if a.0.iter().zip(&b.0).any(far) {
            count += 1;
            (left, top) = (left.min(x), top.min(y));
            (right, bottom) = (right.max(x), bottom.max(y));
        }
    }
    let share = count as f32 / (a.width() * a.height()).max(1) as f32;
    (share > tolerance).then(|| {
        format!(
            "changed: {count} pixels ({:.1}%) between ({left}, {top}) and ({right}, {bottom})",
            share * 100.
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_differences_pass_and_others_are_located() {
        let a = RgbaImage::from_pixel(100, 10, image::Rgba([100, 100, 100, 255]));
        let mut b = a.clone();
        b.put_pixel(3, 4, image::Rgba([104, 100, 100, 255]));
        assert_eq!(difference(&a, &b, 0.), None, "a rounding difference");
        b.put_pixel(7, 2, image::Rgba([200, 100, 100, 255]));
        assert_eq!(difference(&a, &b, 0.001), None, "within the tolerance");
        let found = difference(&a, &b, 0.).unwrap();
        assert!(found.contains("1 pixels") && found.contains("(7, 2) and (7, 2)"), "{found}");
        assert!(difference(&a, &RgbaImage::new(5, 5), 1.).unwrap().contains("5 × 5"));
    }
}
