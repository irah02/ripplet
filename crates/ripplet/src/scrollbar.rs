//! Scrollbars for lists and scrolling areas.

use std::cell::Cell;

use gpui::{
    AnyElement, Bounds, ElementId, InteractiveElement, IntoElement, ListState, MouseButton, ParentElement,
    Pixels, ScrollHandle, SharedString, Styled, UniformListScrollHandle, canvas, div, fill, point, px, size,
};

use crate::list::ListHandle;
use crate::pointer::{DragPhase, drag_area};
use crate::ui::use_theme;

/// The bar's width, and its thumb's.
const BAR: f32 = 12.;
const THUMB: f32 = 6.;
const SHORTEST: f32 = 28.;

/// Something a [`scrollbar`] can show and move: GPUI's `ScrollHandle`,
/// `UniformListScrollHandle` and `ListState`, and Ripplet's
/// [`ListHandle`](crate::ListHandle).
pub trait Scrollable: Clone + 'static {
    /// How far it is scrolled, right and down, in pixels.
    fn scrolled(&self) -> (f32, f32);
    /// How far it can be.
    fn farthest(&self) -> (f32, f32);
    /// The size of the part in view.
    fn view_size(&self) -> (f32, f32);
    /// Scrolls to a position.
    fn set_scrolled(&self, x: f32, y: f32);
    /// Dragging the bar begins (`true`) or ends.
    fn dragging(&self, _on: bool) {}
}

impl Scrollable for ScrollHandle {
    fn scrolled(&self) -> (f32, f32) {
        let o = self.offset();
        (-f32::from(o.x), -f32::from(o.y))
    }
    fn farthest(&self) -> (f32, f32) {
        let m = self.max_offset();
        (m.x.into(), m.y.into())
    }
    fn view_size(&self) -> (f32, f32) {
        let s = self.bounds().size;
        (s.width.into(), s.height.into())
    }
    fn set_scrolled(&self, x: f32, y: f32) {
        self.set_offset(point(px(-x), px(-y)));
    }
}

impl Scrollable for UniformListScrollHandle {
    fn scrolled(&self) -> (f32, f32) {
        self.0.borrow().base_handle.scrolled()
    }
    fn farthest(&self) -> (f32, f32) {
        self.0.borrow().base_handle.farthest()
    }
    fn view_size(&self) -> (f32, f32) {
        self.0.borrow().base_handle.view_size()
    }
    fn set_scrolled(&self, x: f32, y: f32) {
        self.0.borrow().base_handle.set_scrolled(x, y);
    }
}

impl Scrollable for ListState {
    fn scrolled(&self) -> (f32, f32) {
        (0., -f32::from(self.scroll_px_offset_for_scrollbar().y))
    }
    fn farthest(&self) -> (f32, f32) {
        (0., self.max_offset_for_scrollbar().y.into())
    }
    fn view_size(&self) -> (f32, f32) {
        let s = self.viewport_bounds().size;
        (s.width.into(), s.height.into())
    }
    fn set_scrolled(&self, _: f32, y: f32) {
        self.set_offset_from_scrollbar(point(px(0.), px(-y)));
    }
    // Rows measured on the way would change the length under the pointer.
    fn dragging(&self, on: bool) {
        if on { self.scrollbar_drag_started() } else { self.scrollbar_drag_ended() }
    }
}

impl Scrollable for ListHandle {
    fn scrolled(&self) -> (f32, f32) {
        self.state().scrolled()
    }
    fn farthest(&self) -> (f32, f32) {
        self.state().farthest()
    }
    fn view_size(&self) -> (f32, f32) {
        self.state().view_size()
    }
    fn set_scrolled(&self, x: f32, y: f32) {
        self.state().set_scrolled(x, y);
    }
    fn dragging(&self, on: bool) {
        self.state().dragging(on);
    }
}

thread_local! {
    /// Where on the thumb the drag in progress holds it.
    static GRIP: Cell<f32> = const { Cell::new(0.) };
}

/// Where the thumb begins and how long it is, on a bar this long.
fn thumb(target: &impl Scrollable, across: bool, bar: f32) -> Option<(f32, f32)> {
    let along = |(x, y): (f32, f32)| if across { x } else { y };
    let (farthest, view) = (along(target.farthest()), along(target.view_size()));
    if farthest < 1. || view <= 0. {
        return None;
    }
    let length = (bar * view / (view + farthest)).max(SHORTEST).min(bar);
    let done = (along(target.scrolled()) / farthest).clamp(0., 1.);
    Some((done * (bar - length), length))
}

/// A scrollbar for what `target` scrolls, along the right edge of the
/// element it is put in. That needs to be `relative()`, with the bar after
/// the list, so that it is on top. It hides when everything fits. Drag the
/// thumb, or press beside it to go there.
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # use ripplet::gpui::UniformListScrollHandle;
/// # fn main() {
/// # let lines = signal(vec![String::new()]);
/// component(move || {
///     let scroll = UniformListScrollHandle::new();
///     move |_, _| {
///         div()
///             .relative()
///             .h_full()
///             .child(virtual_list("log", lines, |_, l: &String| div().child(l.clone())).track_scroll(&scroll).h_full())
///             .child(scrollbar("log-bar", &scroll))
///     }
/// })
/// # ;
/// # }
/// ```
///
/// For an element with `.overflow_y_scroll()`, use a
/// [`ScrollHandle`](gpui::ScrollHandle) and `.track_scroll(&handle)`, and put
/// the bar beside that element, not in it, or it scrolls along.
pub fn scrollbar(id: impl Into<SharedString>, target: &impl Scrollable) -> AnyElement {
    bar(id.into(), target.clone(), false)
}

/// A [`scrollbar`] along the bottom edge, for scrolling sideways.
pub fn scrollbar_x(id: impl Into<SharedString>, target: &impl Scrollable) -> AnyElement {
    bar(id.into(), target.clone(), true)
}

fn bar(id: SharedString, target: impl Scrollable, across: bool) -> AnyElement {
    let t = use_theme();
    // As of the last frame. The first one finds out.
    let shown = thumb(&target, across, 100.).is_some();
    let paint = {
        let target = target.clone();
        move |b: Bounds<Pixels>, (), window: &mut gpui::Window, _: &mut gpui::App| {
            let length = f32::from(if across { b.size.width } else { b.size.height });
            let place = thumb(&target, across, length);
            if place.is_some() != shown {
                // Known only once laid out: draw again to put the bar in place.
                crate::scheduler::invalidate(window.current_view());
            }
            let Some((from, length)) = place else { return };
            let inset = px((BAR - THUMB) / 2.);
            let thumb = if across {
                Bounds::new(b.origin + point(px(from), inset), size(px(length), px(THUMB)))
            } else {
                Bounds::new(b.origin + point(inset, px(from)), size(px(THUMB), px(length)))
            };
            window.paint_quad(fill(thumb, t.muted.opacity(0.55)).corner_radii(px(THUMB / 2.)));
        }
    };
    let drawing = canvas(|_, _, _| {}, paint).absolute().size_full();
    if !shown {
        // Nothing to press, and nothing in the way of what is under it.
        return div().absolute().inset_0().child(drawing).into_any_element();
    }
    let bar = drag_area(ElementId::Name(id), move |e, window, _| {
        if e.button != MouseButton::Left {
            return;
        }
        if e.phase == DragPhase::End {
            target.dragging(false);
            return;
        }
        let (at, bar) =
            if across { (e.local.x, e.bounds.size.width) } else { (e.local.y, e.bounds.size.height) };
        let (at, bar) = (f32::from(at), f32::from(bar));
        if e.phase == DragPhase::Start {
            target.dragging(true);
        }
        let Some((from, length)) = thumb(&target, across, bar) else { return };
        if e.phase == DragPhase::Start {
            let on_thumb = (from..=from + length).contains(&at);
            GRIP.with(|g| g.set(if on_thumb { at - from } else { length / 2. }));
            if on_thumb {
                return;
            }
        }
        let done = ((at - GRIP.with(Cell::get)) / (bar - length).max(1.)).clamp(0., 1.);
        let ((x, y), (far_x, far_y)) = (target.scrolled(), target.farthest());
        if across {
            target.set_scrolled(done * far_x, y);
        } else {
            target.set_scrolled(x, done * far_y);
        }
        window.refresh();
    })
    .block_mouse_except_scroll()
    .absolute()
    .cursor_default()
    .hover(move |s| s.bg(t.border.opacity(0.5)))
    .child(drawing);
    let bar = if across {
        bar.left_0().right_0().bottom_0().h(px(BAR))
    } else {
        bar.top_0().bottom_0().right_0().w(px(BAR))
    };
    bar.into_any_element()
}
