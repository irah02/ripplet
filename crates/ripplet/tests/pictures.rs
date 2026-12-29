//! Drawing without a window.

use ripplet::prelude::*;
use ripplet::testing::Picture;

fn swatches(second: u32) -> Component {
    component(move || {
        let color = signal(0x000000);
        // Drawn after effects have run.
        effect(move || color.set(second));
        move |_, _| {
            div()
                .size_full()
                .flex()
                .child(div().w(px(50.)).h_full().bg(gpui::rgb(0xff0000)))
                .child(div().w(px(50.)).h_full().bg(gpui::rgb(color.get())))
        }
    })
}

#[test]
fn it_draws_what_the_component_shows() {
    let Some(picture) = Picture::new("unused").size(100., 40.).draw(|| swatches(0x0000ff)).unwrap() else {
        eprintln!("skipped: this machine can't draw without a window");
        return;
    };
    let (w, h) = picture.dimensions();
    assert_eq!(w * 40, h * 100, "{w} × {h}");
    assert_eq!(picture.get_pixel(w / 4, h / 2).0, [255, 0, 0, 255]);
    assert_eq!(picture.get_pixel(w * 3 / 4, h / 2).0, [0, 0, 255, 255]);
}

#[test]
fn text_and_icons_are_drawn_in_the_theme() {
    let draw = |theme: Theme| {
        Picture::new("unused").size(200., 60.).theme(theme).draw(|| {
            component(|| {
                |_, _| {
                    let t = use_theme();
                    div()
                        .size_full()
                        .bg(t.background)
                        .text_color(t.text)
                        .flex()
                        .child("Hello")
                        .child(Icon::Check)
                }
            })
        })
    };
    let (Some(dark), Some(light)) = (draw(Theme::dark()).unwrap(), draw(Theme::light()).unwrap()) else {
        return;
    };
    let colors = |p: &image::RgbaImage, from: u32, to: u32| {
        let all = p.enumerate_pixels().filter(|(x, ..)| (from..to).contains(x));
        all.map(|(_, _, c)| c.0).collect::<std::collections::HashSet<_>>().len()
    };
    assert!(colors(&dark, 0, 30) > 3, "text");
    // A smooth edge between text and background may cross the same grey in both.
    let same = dark.pixels().zip(light.pixels()).filter(|(a, b)| a == b).count();
    let all = dark.pixels().len();
    assert!(same * 100 < all, "the theme colours everything, but {same} of {all} pixels are the same");
    assert_ne!(dark.get_pixel(dark.width() - 1, 0), light.get_pixel(light.width() - 1, 0), "background");
}

#[test]
fn a_check_saves_then_passes_then_catches_a_change() {
    let name = format!("self-test-{}", std::process::id());
    let saved = std::path::PathBuf::from(format!("tests/pictures/{name}.png"));
    let check = |color| Picture::new(&name).size(100., 40.).check(move || swatches(color));
    check(0x0000ff);
    if !saved.exists() {
        return; // This machine can't draw without a window.
    }
    check(0x0000ff);
    let changed = std::panic::catch_unwind(|| check(0x00ff00));
    std::fs::remove_file(&saved).unwrap();
    let target =
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| "target".into(), std::path::PathBuf::from);
    let _ = std::fs::remove_file(target.join("pictures").join(format!("{name}.png")));
    let _ = std::fs::remove_dir("tests/pictures"); // if it's empty
    let message = *changed.unwrap_err().downcast::<String>().unwrap();
    assert!(message.contains("(50.0%) between"), "{message}");
}

#[test]
fn a_toast_is_readable_on_a_dark_theme() {
    let drawn = Picture::new("unused").size(300., 100.).theme(Theme::studio()).draw(|| {
        component(|| {
            toast::success("MMMMMMMM");
            |_, _| div().size_full().relative().child(ripplet::toaster())
        })
    });
    let Some(picture) = drawn.unwrap() else { return };
    let light = picture.pixels().filter(|p| p.0[..3].iter().all(|c| *c > 180)).count();
    assert!(light > 50, "only {light} light pixels");
}
