//! Drag and drop between elements, and files dropped from other apps.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # #[derive(Clone)]
//! # struct Card(u32);
//! # fn place(_: Card) {}
//! # fn open(_: Vec<std::path::PathBuf>) {}
//! # fn main() {
//! div().id("card").draggable(Card(1), |_| div().p_2().child("A card"));
//! div().id("column").drop_target(|card: &Card| place(card.clone()));
//! div().id("window").drop_files(open);
//! # }
//! ```
//!
//! What is dragged is a value of any type, and a target only takes drops of
//! its own type. For drags that change something continuously (a slider, a
//! brush), use [`drag_area`](crate::drag_area).

use std::path::PathBuf;

use gpui::{
    AnyElement, AppContext as _, Context, ExternalPaths, IntoElement, Render, StatefulInteractiveElement,
    Styled as _, Window,
};
use ripplet_reactive::{current_owner, with_owner};

use crate::ui::use_theme;

/// What follows the pointer during a drag.
struct Preview(Box<dyn Fn() -> AnyElement>);

impl Render for Preview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        (self.0)()
    }
}

/// Dragging and dropping, for any element with an id. Call these in render.
pub trait DragDrop: StatefulInteractiveElement + Sized {
    /// Lets the element be dragged. `value` is what a target receives, and
    /// `preview` draws what follows the pointer.
    fn draggable<T: Clone + 'static, E: IntoElement>(
        self,
        value: T,
        preview: impl Fn(&T) -> E + Clone + 'static,
    ) -> Self {
        let owner = current_owner();
        self.on_drag(value, move |value, _, _, cx| {
            let (value, preview) = (value.clone(), preview.clone());
            cx.new(|_| Preview(Box::new(move || with_owner(owner, || preview(&value).into_any_element()))))
        })
    }

    /// Calls `on_drop` when a value of type `T` is dropped here. While one is
    /// over the element, it is tinted; style that with
    /// [`drag_over`](gpui::InteractiveElement::drag_over).
    fn drop_target<T: 'static>(self, on_drop: impl Fn(&T) + 'static) -> Self {
        let tint = use_theme().accent.opacity(0.12);
        self.drag_over::<T>(move |s, _, _, _| s.bg(tint)).on_drop::<T>(move |value, _, cx| {
            // The innermost target takes it.
            cx.stop_propagation();
            on_drop(value)
        })
    }

    /// Calls `on_drop` with the files and folders dropped here from another
    /// app, such as a file manager.
    fn drop_files(self, on_drop: impl Fn(Vec<PathBuf>) + 'static) -> Self {
        self.drop_target(move |files: &ExternalPaths| on_drop(files.paths().to_vec()))
    }
}

impl<E: StatefulInteractiveElement> DragDrop for E {}
