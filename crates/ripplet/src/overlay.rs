//! Toasts and modal dialogs.
//!
//! ```ignore
//! // From anywhere (event handlers, async tasks):
//! toast::success("Saved");
//! toast::error(format!("Upload failed: {e}"));
//!
//! // A dialog, open while `open` is true. Escape or a backdrop click closes it.
//! modal(open, "Delete project?", move || {
//!     ui::row().child(ui::button("yes", "Delete", Variant::Danger).on_click(...))
//! })
//! ```
//!
//! [`crate::App`] renders the toast layer for you. If you embed Ripplet in an
//! existing GPUI app, render [`toaster()`] once at the top of your window.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, MouseButton, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, anchored, deferred, div, point, px,
};
use ripplet_reactive::{Root, Signal, signal};

use crate::component::{Component, component};
use crate::shortcut::shortcut_when;
use crate::ui::use_theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub id: u64,
    pub kind: ToastKind,
    pub message: SharedString,
}

thread_local! {
    static TOASTS: Cell<Option<Signal<Vec<Toast>>>> = const { Cell::new(None) };
    static NEXT: Cell<u64> = const { Cell::new(0) };
}

/// The app-wide toast list (created on first use, lives for the thread).
fn toasts() -> Signal<Vec<Toast>> {
    TOASTS.with(|t| match t.get() {
        Some(s) => s,
        None => {
            let (root, s) = Root::new(|| signal(Vec::new()));
            std::mem::forget(root); // app-lifetime
            t.set(Some(s));
            s
        }
    })
}

/// Showing and dismissing toasts.
pub mod toast {
    use super::*;

    /// How long a toast stays up.
    pub const DURATION: Duration = Duration::from_millis(4000);

    /// Shows a toast; it dismisses itself after [`DURATION`]. Returns its id.
    pub fn show(kind: ToastKind, message: impl Into<SharedString>) -> u64 {
        let id = NEXT.with(|n| {
            n.set(n.get() + 1);
            n.get()
        });
        let list = toasts();
        list.update(|l| {
            l.push(Toast { id, kind, message: message.into() });
            // Keep the stack short.
            if l.len() > 5 {
                l.remove(0);
            }
        });
        if crate::scheduler::is_installed() {
            crate::scheduler::spawn_local(async move {
                crate::scheduler::sleep(DURATION).await;
                dismiss(id);
            })
            .detach();
        }
        id
    }

    pub fn info(message: impl Into<SharedString>) -> u64 {
        show(ToastKind::Info, message)
    }
    pub fn success(message: impl Into<SharedString>) -> u64 {
        show(ToastKind::Success, message)
    }
    pub fn error(message: impl Into<SharedString>) -> u64 {
        show(ToastKind::Error, message)
    }

    pub fn dismiss(id: u64) {
        toasts().update_if(|l| {
            let before = l.len();
            l.retain(|t| t.id != id);
            l.len() != before
        });
    }

    /// The toasts currently shown (tracked).
    pub fn current() -> Vec<Toast> {
        toasts().get()
    }
}

/// The toast stack, bottom-right. Click a toast to dismiss it.
pub fn toaster() -> Component {
    component(|| {
        move |_: &mut Window, _: &mut App| {
            let t = use_theme();
            let list = toasts().get();
            div().absolute().bottom_4().right_4().flex().flex_col().gap_2().items_end().children(
                list.into_iter().map(|toast| {
                    let accent = match toast.kind {
                        ToastKind::Info => t.accent,
                        ToastKind::Success => gpui::hsla(145. / 360., 0.6, 0.5, 1.),
                        ToastKind::Error => t.danger,
                    };
                    let id = toast.id;
                    div()
                        .id(("ripplet-toast", id))
                        .occlude()
                        .debug_selector(move || format!("toast-{id}"))
                        .flex()
                        .items_center()
                        .gap_2()
                        .max_w(px(380.))
                        .px_4()
                        .py_2p5()
                        .rounded_lg()
                        .bg(t.surface)
                        .border_1()
                        .border_color(t.border)
                        .shadow_lg()
                        .text_sm()
                        .cursor_pointer()
                        .on_click(move |_, _, _| toast::dismiss(id))
                        .child(div().size(px(8.)).rounded_full().bg(accent))
                        .child(toast.message)
                }),
            )
        }
    })
}

/// A modal dialog shown while `open` is true. Escape and clicks on the
/// backdrop close it. `body` is re-rendered reactively.
#[track_caller]
pub fn modal<E: IntoElement>(
    open: Signal<bool>,
    title: impl Into<SharedString>,
    body: impl Fn() -> E + 'static,
) -> Component {
    // Title and body are props: they stay current as the parent re-renders.
    let props = ModalProps { title: title.into(), body: Rc::new(move || body().into_any_element()) };
    Component::with_props(std::panic::Location::caller(), props, move |props, _, _| {
        shortcut_when("escape", move || open.get(), move |_, _| open.set(false));
        move |window: &mut Window, _: &mut App| -> AnyElement {
            if !open.get() {
                return div().into_any_element();
            }
            let ModalProps { title, body } =
                props.with(|p| ModalProps { title: p.title.clone(), body: p.body.clone() });
            let t = use_theme();
            let viewport = window.viewport_size();
            let card = div()
                .id("ripplet-modal")
                .occlude()
                .debug_selector(|| "modal".into())
                .min_w(px(320.))
                .max_w(px(560.))
                .p_5()
                .flex()
                .flex_col()
                .gap_3()
                .rounded_xl()
                .bg(t.surface)
                .border_1()
                .border_color(t.border)
                .shadow_lg()
                .text_color(t.text)
                // Clicks inside the card must not reach the backdrop.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().text_lg().font_weight(gpui::FontWeight::SEMIBOLD).child(title.clone()))
                .child(body());
            deferred(
                anchored().position(point(px(0.), px(0.))).child(
                    div()
                        .id("ripplet-modal-backdrop")
                        .occlude()
                        .w(viewport.width)
                        .h(viewport.height)
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(gpui::hsla(0., 0., 0., 0.55))
                        .on_mouse_down(MouseButton::Left, move |_, _, _| open.set(false))
                        .child(card),
                ),
            )
            .with_priority(1)
            .into_any_element()
        }
    })
}

struct ModalProps {
    title: SharedString,
    body: Rc<dyn Fn() -> AnyElement>,
}

/// The body is a new closure every parent render and can't be compared.
/// Report "equal": the latest props are still stored, and the dialog (an
/// uncached child) re-renders with its parent anyway. Reporting "changed"
/// would notify it, re-render the parent, and loop.
impl PartialEq for ModalProps {
    fn eq(&self, other: &Self) -> bool {
        self.title == other.title
    }
}
