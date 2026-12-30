//! Resizable split panes.
//!
//! ```no_run
//! # use ripplet::gpui::{div, Div};
//! # use ripplet::{persisted, split};
//! # fn tree_view() -> Div {
//! #     div()
//! # }
//! # fn editor() -> Div {
//! #     div()
//! # }
//! # fn main() {
//! let sidebar = persisted("sidebar-width", 260.0f32);
//! split("main", sidebar, tree_view(), editor()).min(160.).max(480.);
//! # }
//! ```
//!
//! `size` is the first pane's width (or height, with
//! [`vertical`](Split::vertical)) in pixels; the second pane takes the rest.
//! With [`size_second`](Split::size_second) it is the second pane's size
//! instead, for an inspector on the right. Drag the divider to resize;
//! with [`reset_to`](Split::reset_to), double-clicking it restores a size.
//! Splits nest.

use gpui::{
    AnyElement, App, CursorStyle, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    Window, div, px,
};
use ripplet_reactive::Signal;

use crate::pointer::{DragPhase, drag_area};
use crate::ui::use_theme;

/// Two panes side by side (or stacked) with a draggable divider. `size` is
/// the first pane's size in pixels.
pub fn split(
    id: impl Into<SharedString>,
    size: Signal<f32>,
    first: impl IntoElement,
    second: impl IntoElement,
) -> Split {
    Split {
        id: id.into(),
        size,
        first: first.into_any_element(),
        second: second.into_any_element(),
        vertical: false,
        second_sized: false,
        min: 80.,
        max: f32::MAX,
        reset: None,
        quiet: false,
        theme: use_theme(),
    }
}

/// Builder returned by [`split`].
#[derive(IntoElement)]
pub struct Split {
    id: SharedString,
    size: Signal<f32>,
    first: AnyElement,
    second: AnyElement,
    vertical: bool,
    second_sized: bool,
    min: f32,
    max: f32,
    reset: Option<f32>,
    quiet: bool,
    /// Read when built: `render` runs later, outside the component.
    theme: crate::ui::Theme,
}

impl Split {
    /// Stacks the panes top and bottom.
    pub fn vertical(mut self) -> Self {
        self.vertical = true;
        self
    }
    /// `size` sets the second pane; the first takes the rest.
    pub fn size_second(mut self) -> Self {
        self.second_sized = true;
        self
    }
    /// Smallest size of the sized pane (default 80px).
    pub fn min(mut self, min: f32) -> Self {
        self.min = min;
        self
    }
    /// Double-clicking the divider sets the size to `size`.
    pub fn reset_to(mut self, size: f32) -> Self {
        self.reset = Some(size);
        self
    }
    /// Shows no divider until the pointer is on it, for panes that already
    /// look apart (cards on a shared background).
    pub fn quiet(mut self) -> Self {
        self.quiet = true;
        self
    }
    /// Largest size of the sized pane.
    pub fn max(mut self, max: f32) -> Self {
        self.max = max;
        self
    }
}

impl gpui::RenderOnce for Split {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let Split { id, size, first, second, vertical, second_sized, min, max, reset, quiet, theme: t } =
            self;
        let current = size.get().clamp(min, max.max(min));
        let sized = |el: AnyElement| {
            // Gives way when the window is too small for it, so that the
            // divider stays in reach.
            let pane = div().flex_grow_0().flex_shrink(1.).min_w_0().min_h_0().overflow_hidden().child(el);
            if vertical { pane.h(px(current)).w_full() } else { pane.w(px(current)).h_full() }
        };
        let fill = |el: AnyElement| div().flex_1().min_w_0().min_h_0().overflow_hidden().child(el);
        let divider =
            drag_area(gpui::ElementId::Name(format!("{id}-divider").into()), move |e, window, _| {
                let along = |p: gpui::Point<gpui::Pixels>| f32::from(if vertical { p.y } else { p.x });
                match e.phase {
                    DragPhase::Start => {
                        if let Some(reset) = reset.filter(|_| e.click_count >= 2) {
                            size.set(reset);
                        }
                        // Larger than the window, it is shown smaller than it says.
                        let room = window.viewport_size();
                        let room = f32::from(if vertical { room.height } else { room.width });
                        if size.get_untracked() > room {
                            size.set(room.max(min));
                        }
                    }
                    DragPhase::Move => {
                        let d = along(e.delta);
                        let d = if second_sized { -d } else { d };
                        size.update(|s| *s = (*s + d).clamp(min, max.max(min)));
                    }
                    DragPhase::End => {}
                }
            })
            .flex_none()
            .bg(if quiet { gpui::transparent_black() } else { t.border })
            .hover(move |s| s.bg(t.accent))
            .cursor(if vertical {
                CursorStyle::ResizeUpDown
            } else {
                CursorStyle::ResizeLeftRight
            });
        let divider = if vertical { divider.h(px(4.)).w_full() } else { divider.w(px(4.)).h_full() };
        let (a, b) = if second_sized { (fill(first), sized(second)) } else { (sized(first), fill(second)) };
        let root = div().id(gpui::ElementId::Name(id)).flex().size_full().overflow_hidden();
        let root = if vertical { root.flex_col() } else { root.flex_row() };
        root.child(a).child(divider).child(b)
    }
}
