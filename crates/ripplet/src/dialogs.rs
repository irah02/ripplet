//! Native file dialogs, as async functions you can await from any UI code
//! (commands, click handlers, effects).
//!
//! ```no_run
//! # use ripplet::dialogs::{self, OpenDialog};
//! # use ripplet::prelude::*;
//! # fn open_document(_: std::path::PathBuf) {}
//! # fn main() {
//! spawn_local(async move {
//!     if let Some(paths) = dialogs::open(OpenDialog::files().multiple().prompt("Open")).await {
//!         for path in paths { open_document(path) }
//!     }
//! })
//! .detach();
//! # }
//! ```
//!
//! A picker can stay open longer than what it was opened for. If the answer
//! goes into a signal that may be gone by then, start with
//! [`spawn_for`](crate::prelude::spawn_for) that signal.

use std::path::{Path, PathBuf};

use futures::channel::oneshot;
use gpui::{PathPromptOptions, SharedString};

/// What an open dialog may pick.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct OpenDialog {
    /// Whether files can be picked.
    pub files: bool,
    /// Whether folders can be picked.
    pub directories: bool,
    /// Whether several items can be picked at once.
    pub multiple: bool,
    /// The confirm button's label, such as "Open" or "Import".
    pub prompt: Option<SharedString>,
}

impl OpenDialog {
    /// One file.
    pub fn files() -> Self {
        OpenDialog { files: true, directories: false, multiple: false, prompt: None }
    }
    /// One folder.
    pub fn directories() -> Self {
        OpenDialog { files: false, directories: true, multiple: false, prompt: None }
    }
    /// Allows picking several.
    pub fn multiple(mut self) -> Self {
        self.multiple = true;
        self
    }
    /// Sets the confirm button's label, such as "Import".
    pub fn prompt(mut self, label: impl Into<SharedString>) -> Self {
        self.prompt = Some(label.into());
        self
    }
}

/// Shows an open dialog. `None` if cancelled, or if the platform couldn't show
/// one; then a toast says why.
pub async fn open(dialog: OpenDialog) -> Option<Vec<PathBuf>> {
    let (tx, rx) = oneshot::channel();
    crate::scheduler::with_app_later(move |cx| {
        let options = PathPromptOptions {
            files: dialog.files,
            directories: dialog.directories,
            multiple: dialog.multiple,
            prompt: dialog.prompt,
        };
        let _ = tx.send(cx.prompt_for_paths(options));
    });
    shown(rx.await.ok()?.await.ok()?)?.filter(|p| !p.is_empty())
}

/// Shows a save dialog starting in `directory`, suggesting `name`. `None`
/// if cancelled, or if the platform couldn't show one; then a toast says why.
pub async fn save(directory: impl AsRef<Path>, name: Option<&str>) -> Option<PathBuf> {
    let (tx, rx) = oneshot::channel();
    let directory = directory.as_ref().to_path_buf();
    let name = name.map(str::to_owned);
    crate::scheduler::with_app_later(move |cx| {
        let _ = tx.send(cx.prompt_for_new_path(&directory, name.as_deref()));
    });
    shown(rx.await.ok()?.await.ok()?)?
}

/// A dialog that can't be shown is no cancel: nobody would know why nothing
/// happens.
fn shown<T, E: std::fmt::Display>(answer: Result<T, E>) -> Option<T> {
    answer.map_err(|e| crate::toast::error(format!("The file dialog couldn't open: {e}"))).ok()
}
