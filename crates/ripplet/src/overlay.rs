//! Toasts and modal dialogs.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # fn delete() {}
//! # fn main() {
//! # let e = "timeout";
//! # let open = signal(false);
//! // From anywhere (event handlers, async tasks):
//! toast::success("Saved");
//! toast::error(format!("Upload failed: {e}"));
//!
//! // A dialog, open while `open` is true. Escape or a backdrop click closes it.
//! modal(open, "Delete project?", move || {
//!     ui::row().child(ui::button("yes", "Delete", Variant::Danger).on_click(move |_, _, _| delete()))
//! });
//! # }
//! ```
//!
//! [`crate::App`] renders the toast layer for you. If you embed Ripplet in an
//! existing GPUI app, render [`toaster()`] once at the top of your window.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, FocusHandle, InteractiveElement, IntoElement, MouseButton, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, anchored, deferred, div, point, px,
};
use ripplet_reactive::{Root, Signal, effect, signal};

use crate::component::{Component, component};
use crate::focus;
use crate::shortcut::shortcut_when;
use crate::ui::use_theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
/// How a [`Toast`] looks: its colour and icon.
pub enum ToastKind {
    /// Neutral information.
    Info,
    /// Something finished well.
    Success,
    /// Something failed.
    Error,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
/// A toast message shown by the toaster.
pub struct Toast {
    /// Its id, for [`toast::dismiss`].
    pub id: u64,
    /// How it looks.
    pub kind: ToastKind,
    /// The text shown.
    pub message: SharedString,
    /// The window it is shown in; none is every window.
    window: Option<gpui::WindowId>,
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

    /// Shows a toast in the window the user is in, or that the running code
    /// belongs to. It dismisses itself after [`DURATION`]. Returns its id.
    pub fn show(kind: ToastKind, message: impl Into<SharedString>) -> u64 {
        let id = NEXT.with(|n| {
            n.set(n.get() + 1);
            n.get()
        });
        let window = crate::here::current();
        let list = toasts();
        list.update(|l| {
            l.push(Toast { id, kind, message: message.into(), window });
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

    /// Shows an information toast; returns its id.
    pub fn info(message: impl Into<SharedString>) -> u64 {
        show(ToastKind::Info, message)
    }
    /// Shows a success toast; returns its id.
    pub fn success(message: impl Into<SharedString>) -> u64 {
        show(ToastKind::Success, message)
    }
    /// Shows an error toast; returns its id.
    pub fn error(message: impl Into<SharedString>) -> u64 {
        show(ToastKind::Error, message)
    }

    /// Removes the toast with `id`, if it's still showing.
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

/// The cache style of an overlay with nothing to show: no space in the
/// layout.
pub(crate) fn closed_overlay() -> gpui::StyleRefinement {
    use gpui::Styled as _;
    gpui::StyleRefinement::default().absolute().size_0()
}

/// The cache style of an overlay positioned inside its parent: the parent's
/// whole area, taking no space in its layout.
pub(crate) fn fill_overlay() -> gpui::StyleRefinement {
    use gpui::Styled as _;
    gpui::StyleRefinement::default().absolute().inset_0()
}

/// The toast stack, bottom-right. Click a toast to dismiss it.
pub fn toaster() -> Component {
    let toaster = component(|| {
        move |window: &mut Window, cx: &mut App| {
            let t = use_theme();
            let here = window.window_handle().window_id();
            let windows: Vec<_> = cx.windows().iter().map(|w| w.window_id()).collect();
            // One whose window is closed is shown by the others: it may say
            // that the document of that window was saved.
            let shown = |toast: &Toast| toast.window.is_none_or(|w| w == here || !windows.contains(&w));
            let list: Vec<Toast> = toasts().with(|l| l.iter().filter(|t| shown(t)).cloned().collect());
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
                        .role(gpui::Role::Alert)
                        .aria_label(match toast.kind {
                            ToastKind::Error => format!("Error: {}", toast.message).into(),
                            _ => toast.message.clone(),
                        })
                        .a11y_synthetic_children(|tree| {
                            tree.parent_node().set_live(gpui::accesskit::Live::Polite)
                        })
                        .occlude()
                        .debug_selector(move || format!("toast-{id}"))
                        .flex()
                        .items_center()
                        .gap_2()
                        .max_w(px(380.))
                        .px_4()
                        .py_2p5()
                        .rounded(t.corner(8.))
                        .bg(t.surface)
                        .border_1()
                        .border_color(t.border)
                        .shadow_lg()
                        .text_color(t.text)
                        .text_sm()
                        .cursor_pointer()
                        .on_click(move |_, _, _| toast::dismiss(id))
                        .child(div().flex_none().size(px(8.)).rounded_full().bg(accent))
                        // May be narrower than its text, so a long message wraps.
                        .child(
                            div()
                                .debug_selector(move || format!("toast-text-{id}"))
                                .min_w_0()
                                .child(toast.message),
                        )
                }),
            )
        }
    });
    // Driven only by its own signal: skip it when an ancestor re-renders. The
    // cached slot fills the parent, so toasts sit at its bottom-right as
    // before.
    toaster.cached(fill_overlay())
}

/// A modal dialog shown while `open` is true. Escape and clicks on the
/// backdrop close it. `body` is re-rendered reactively. What doesn't fit the
/// window is reached by scrolling, below the title. [`close_when`] closes it
/// together with what it is about.
#[track_caller]
pub fn modal<E: IntoElement>(
    open: Signal<bool>,
    title: impl Into<SharedString>,
    body: impl Fn() -> E + 'static,
) -> Component {
    wide_modal(open, title, 560., body)
}

/// Closes a dialog when what it is about is `gone`: a document that was closed
/// or is no longer the one in front, a selection that was dropped. Left open,
/// its buttons would change something else.
///
/// Call it in a component's setup, once for each dialog. `gone` is asked only
/// while the dialog is open, and again whenever a signal it reads changes, so
/// say what the dialog is about before opening it.
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # fn setup(active: Signal<Option<u64>>) {
/// let (rename, renaming) = (signal(false), signal(None::<u64>));
/// close_when(rename, move || renaming.get() != active.get());
/// # }
/// ```
pub fn close_when(open: Signal<bool>, gone: impl Fn() -> bool + 'static) {
    effect(move || {
        if open.get() && gone() {
            open.set(false);
        }
    });
}

/// A [`modal`] that may grow to `max_width` logical pixels (560 for
/// [`modal`]) when its body needs the room, such as a grid of tools or a
/// picker; it never gets wider than the window minus a margin.
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # fn main() {
/// let open = signal(false);
/// let picker = wide_modal(open, "All Tools", 900., || div().child("…"));
/// # }
/// ```
#[track_caller]
pub fn wide_modal<E: IntoElement>(
    open: Signal<bool>,
    title: impl Into<SharedString>,
    max_width: f32,
    body: impl Fn() -> E + 'static,
) -> Component {
    // Title and body are props: they stay current as the parent re-renders.
    let props =
        ModalProps { title: title.into(), body: Rc::new(move || body().into_any_element()), max_width };
    let dialog = Component::with_props(std::panic::Location::caller(), props, move |props, _, cx| {
        shortcut_when("escape", move || open.get(), move |_, _| open.set(false));
        let card_focus = cx.focus_handle();
        // Focus on the page when the dialog opened, given back when it closes.
        let restore: Rc<RefCell<Option<FocusHandle>>> = Rc::default();
        let was_open = Rc::new(Cell::new(false));
        let needs_first_stop = Rc::new(Cell::new(false));
        let scroll = gpui::ScrollHandle::new();
        move |window: &mut Window, cx: &mut App| -> AnyElement {
            let is_open = open.get();
            if is_open != was_open.replace(is_open) {
                if is_open {
                    // Focus the card now; once it has been drawn (its Tab
                    // stops exist), move on to its first stop below.
                    *restore.borrow_mut() = window.focused(cx);
                    needs_first_stop.set(true);
                    scroll.set_offset(point(px(0.), px(0.)));
                    let card_focus = card_focus.clone();
                    window.defer(cx, move |window, cx| window.focus(&card_focus, cx));
                } else if let Some(previous) = restore.borrow_mut().take() {
                    crate::focus::hand_back(&card_focus, previous, window, cx);
                }
            } else if is_open && needs_first_stop.get() && card_focus.is_focused(window) {
                needs_first_stop.set(false);
                let card_focus = card_focus.clone();
                window.defer(cx, move |window, cx| focus::focus_first_in(&card_focus, window, cx));
            }
            if !is_open {
                return div().into_any_element();
            }
            let ModalProps { title, body, max_width } = props.with(|p| ModalProps {
                title: p.title.clone(),
                body: p.body.clone(),
                max_width: p.max_width,
            });
            let t = use_theme();
            let viewport = window.viewport_size();
            let card = div()
                .id("ripplet-modal")
                .occlude()
                .debug_selector(|| "modal".into())
                .track_focus(&card_focus)
                .role(gpui::Role::Dialog)
                .aria_label(title.clone())
                .min_w(px(320.))
                .max_w(px(max_width.min(f32::from(viewport.width) - 48.).max(320.)))
                .max_h(px((f32::from(viewport.height) - 48.).max(160.)))
                .flex()
                .flex_col()
                .rounded(t.corner(12.))
                .bg(t.surface)
                .border_1()
                .border_color(t.border)
                .shadow_lg()
                .text_color(t.text)
                // Clicks inside the card must not reach the backdrop.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex_none()
                        .px_5()
                        .pt_5()
                        .pb_2()
                        .text_lg()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(title.clone()),
                )
                // Its margins are inside, so what a control draws around
                // itself isn't cut off.
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .child(
                            div()
                                .id("ripplet-modal-body")
                                .min_h_0()
                                .overflow_scroll()
                                .track_scroll(&scroll)
                                .px_5()
                                .pt_1()
                                .pb_5()
                                .child(body()),
                        )
                        // Says that there is more.
                        .child(crate::scrollbar::scrollbar("ripplet-modal-bar", &scroll)),
                );
            let card = focus::trap_focus(card, card_focus.clone());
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
    });
    // Closed, it renders nothing: skip it when an ancestor re-renders (opening
    // changes `open`, which re-renders it anyway). Open, it re-renders with
    // its parent so a body that captures the parent's values stays current.
    if open.get_untracked() { dialog } else { dialog.cached(closed_overlay()) }
}

struct ModalProps {
    title: SharedString,
    body: Rc<dyn Fn() -> AnyElement>,
    max_width: f32,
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
