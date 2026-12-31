//! Messages for screen readers.

use gpui::accesskit::Live;
use gpui::prelude::FluentBuilder as _;
use gpui::{InteractiveElement, IntoElement, Role, StatefulInteractiveElement, Styled, div, px};
use ripplet_reactive::{Root, Signal, signal};

use crate::component::{Component, component};

thread_local! {
    static SAID: std::cell::Cell<Option<Signal<(u64, String)>>> = const { std::cell::Cell::new(None) };
}

fn said() -> Signal<(u64, String)> {
    SAID.with(|s| {
        s.get().unwrap_or_else(|| {
            let (root, said) = Root::new(|| signal((0, String::new())));
            std::mem::forget(root); // app-lifetime
            s.set(Some(said));
            said
        })
    })
}

/// Has a screen reader say `message` when it has finished its sentence. Shows
/// nothing, and does nothing when no screen reader is running.
///
/// For what the eye sees happen away from the keyboard focus: "12 results",
/// "Saved". Not for what has the focus, which is read anyway, nor for a
/// [`toast`](crate::toast), which is read when it appears.
///
/// ```no_run
/// # let results: Vec<String> = Vec::new();
/// ripplet::announce(format!("{} results", results.len()));
/// ```
pub fn announce(message: impl Into<String>) {
    let message = message.into();
    said().update(|(n, last)| {
        *n += 1;
        *last = message;
    });
}

/// What [`announce`] speaks through, in each window of the app.
pub(crate) fn announcer() -> Component {
    component(|| {
        let said = said();
        move |window, _| {
            let (n, message) = said.get();
            // A repeated message has to differ to be said again.
            let message = if n % 2 == 0 { message } else { format!("{message}\u{a0}") };
            let here = window.is_window_active() && n > 0;
            div()
                .id("ripplet-announcer")
                .absolute()
                .size(px(1.))
                .role(Role::Status)
                .when(here, |d| d.aria_label(message))
                .a11y_synthetic_children(|tree| tree.parent_node().set_live(Live::Polite))
                .into_any_element()
        }
    })
}
