//! Layouts that follow the room they really have: [`measure`].

use gpui::{IntoElement, Styled, canvas};
use ripplet_reactive::{Signal, signal};

/// The size of an element, for laying out what is in it. [`window_size`]
/// tells how big the window is, which isn't the same once a side panel takes
/// some of it.
///
/// Put [`probe`](Measured::probe) in the element to measure; [`width`] and
/// [`height`] re-render what reads them when its size changes. Before the
/// first frame they are the window's.
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # fn cards() -> Vec<Div> {
/// #     Vec::new()
/// # }
/// # fn main() {
/// component(|| {
///     let room = measure();
///     move |_, _| {
///         let columns = if room.width() < 500. { 1 } else { 3 };
///         div().size_full().child(room.probe()).child(div().grid().grid_cols(columns).children(cards()))
///     }
/// });
/// # }
/// ```
///
/// Don't let the measured size depend on what is laid out by it: an element
/// that grows with its contents would be measured again and again.
///
/// [`window_size`]: crate::window_size
/// [`width`]: Measured::width
/// [`height`]: Measured::height
pub fn measure() -> Measured {
    Measured { size: signal(None) }
}

/// Returned by [`measure`].
#[derive(Clone, Copy)]
pub struct Measured {
    size: Signal<Option<(f32, f32)>>,
}

impl Measured {
    /// Width and height in pixels.
    pub fn size(&self) -> (f32, f32) {
        self.size.get().unwrap_or_else(crate::window_size)
    }

    /// The width in pixels.
    pub fn width(&self) -> f32 {
        self.size().0
    }

    /// The height in pixels.
    pub fn height(&self) -> f32 {
        self.size().1
    }

    /// An invisible element that measures its parent. It takes no room and no
    /// clicks.
    pub fn probe(&self) -> impl IntoElement + use<> {
        let size = self.size;
        canvas(
            move |bounds, _, _| {
                let now = Some((f32::from(bounds.size.width), f32::from(bounds.size.height)));
                if size.is_alive() && size.get_untracked() != now {
                    size.set(now);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }
}
