//! The system clipboard, from any UI code: text, images and files.
//!
//! ```no_run
//! # use ripplet::clipboard;
//! # use ripplet::prelude::*;
//! # fn insert(_: Vec<u8>) {}
//! # fn main() {
//! clipboard::write_text("Hello");
//! spawn_local(async move {
//!     if let Some(image) = clipboard::read_image().await {
//!         insert(image.bytes);
//!     }
//! })
//! .detach();
//! # }
//! ```

use std::path::PathBuf;

use futures::channel::oneshot;
use gpui::{ClipboardEntry, ClipboardItem};
pub use gpui::{Image, ImageFormat};

use crate::scheduler::with_app_later;

/// Everything on the clipboard, `None` when it is empty. The other functions
/// here cover the usual cases.
pub async fn read() -> Option<ClipboardItem> {
    let (tx, rx) = oneshot::channel();
    with_app_later(move |cx| _ = tx.send(cx.read_from_clipboard()));
    rx.await.ok()?
}

/// The text on the clipboard.
pub async fn read_text() -> Option<String> {
    read().await?.text().filter(|text| !text.is_empty())
}

/// The first image on the clipboard: its encoded bytes and their format.
pub async fn read_image() -> Option<Image> {
    read().await?.into_entries().find_map(|entry| match entry {
        ClipboardEntry::Image(image) => Some(image),
        _ => None,
    })
}

/// The files copied in a file manager.
pub async fn read_files() -> Vec<PathBuf> {
    let entries = read().await.into_iter().flat_map(|item| item.into_entries());
    entries
        .flat_map(|entry| match entry {
            ClipboardEntry::ExternalPaths(files) => files.paths().to_vec(),
            _ => Vec::new(),
        })
        .collect()
}

/// Puts `text` on the clipboard.
pub fn write_text(text: impl Into<String>) {
    let item = ClipboardItem::new_string(text.into());
    with_app_later(move |cx| cx.write_to_clipboard(item));
}

/// Puts an encoded image on the clipboard. PNG is what other apps
/// understand best.
pub fn write_image(format: ImageFormat, bytes: Vec<u8>) {
    let item = ClipboardItem::new_image(&Image::from_bytes(format, bytes));
    with_app_later(move |cx| cx.write_to_clipboard(item));
}
