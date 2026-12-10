//! `image`: background decoding, placeholders and freeing GPU textures.

use std::io::Cursor;

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{exists, images_freed, mount, settle};

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    image::RgbaImage::from_pixel(width, height, image::Rgba([200, 30, 30, 255]))
        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

#[gpui::test]
fn decodes_swaps_and_frees_on_change_and_unmount(cx: &mut TestAppContext) {
    let shown = std::rc::Rc::new(std::cell::Cell::new(None::<(Signal<u32>, Signal<bool>)>));
    let s = shown.clone();
    let cx = mount(cx, move || {
        component(move || {
            let size = signal(4u32);
            let visible = signal(true);
            s.set(Some((size, visible)));
            move |_, _| {
                let pic = visible.get().then(|| image(png(size.get(), size.get())));
                div().size(px(64.)).children(pic)
            }
        })
    });
    settle(cx);
    assert!(exists(cx, "ripplet-image"), "decoded and shown");
    let before = images_freed();

    let (size, visible) = shown.get().unwrap();
    size.set(8);
    settle(cx);
    assert!(exists(cx, "ripplet-image"));
    assert_eq!(images_freed(), before + 1, "the replaced image is freed");

    visible.set(false);
    settle(cx);
    assert!(!exists(cx, "ripplet-image"));
    assert_eq!(images_freed(), before + 2, "unmounting frees the shown image");
}

#[gpui::test]
fn bad_bytes_show_the_error_placeholder(cx: &mut TestAppContext) {
    let cx = mount(cx, || component(|| move |_, _| div().size(px(64.)).child(image(vec![1u8, 2, 3]))));
    settle(cx);
    assert!(exists(cx, "ripplet-image-error"));
    assert!(!exists(cx, "ripplet-image"));
}
