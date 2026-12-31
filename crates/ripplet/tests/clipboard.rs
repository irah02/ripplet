//! The system clipboard.

use gpui::TestAppContext;
use ripplet::clipboard;
use ripplet::prelude::*;
use ripplet::testing::{mount, settle};

#[gpui::test]
fn the_clipboard_carries_text_and_images(cx: &mut TestAppContext) {
    let got = signal(None::<(Option<String>, Option<Vec<u8>>)>);
    let cx = mount(cx, move || component(move || move |_, _| div()));
    let read = move || {
        spawn_local(async move {
            got.set(Some((clipboard::read_text().await, clipboard::read_image().await.map(|i| i.bytes))));
        })
        .detach();
    };
    clipboard::write_text("hi");
    settle(cx);
    read();
    settle(cx);
    assert_eq!(got.get_untracked(), Some((Some("hi".into()), None)));
    clipboard::write_image(clipboard::ImageFormat::Png, vec![1, 2, 3]);
    settle(cx);
    read();
    settle(cx);
    assert_eq!(got.get_untracked(), Some((None, Some(vec![1, 2, 3]))));
}
