//! Panes that share the room between them: [`share_space`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use ripplet_reactive::{Signal, watch};

/// A pane of [`share_space`]: its size, limits and whether it is shown.
pub struct SharedPane {
    size: Signal<f32>,
    min: f32,
    max: f32,
    open: Rc<dyn Fn() -> bool>,
}

impl SharedPane {
    /// A pane that is always shown. `size` is the signal its
    /// [`split`](crate::split) has.
    pub fn new(size: Signal<f32>, min: f32, max: f32) -> Self {
        SharedPane { size, min, max, open: Rc::new(|| true) }
    }

    /// The pane takes no room while `open` returns false. Reactive.
    pub fn open_when(mut self, open: impl Fn() -> bool + 'static) -> Self {
        self.open = Rc::new(open);
        self
    }
}

/// Makes panes give way to each other. `room` is what they may take together:
/// the window's width less what has to stay free, such as the least width of
/// the document between them.
///
/// The pane dragged last gets the size it was dragged to, as long as the
/// others keep their least; those shrink, and grow back when there is room
/// again. Give each [`split`](crate::split) the limits of its pane:
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # fn files() -> Div {
/// #     div()
/// # }
/// # fn page() -> Div {
/// #     div()
/// # }
/// # fn notes() -> Div {
/// #     div()
/// # }
/// # fn main() {
/// component(|| {
///     let (left, right) = (signal(240.), signal(320.));
///     let space = share_space(
///         || window_size().0 - 400., // the page's least width
///         vec![SharedPane::new(left, 160., 480.), SharedPane::new(right, 200., 900.)],
///     );
///     move |_, _| {
///         let main = split("left", left, files(), page()).min(160.).max(space.most(0));
///         split("right", right, main, notes()).size_second().min(200.).max(space.most(1))
///     }
/// });
/// # }
/// ```
pub fn share_space(room: impl Fn() -> f32 + 'static, panes: Vec<SharedPane>) -> SharedSpace {
    let space = SharedSpace { room: Rc::new(room), panes: Rc::new(panes) };
    let sizes: Vec<f32> = space.panes.iter().map(|p| p.size.get_untracked()).collect();
    // What was asked for, and what the signals were last set to here: a
    // signal that differs from that was changed by the user.
    let (want, shown) = (RefCell::new(sizes.clone()), RefCell::new(sizes));
    let first = Cell::new(0);
    let (deps, panes) = (space.clone(), space.panes.clone());
    watch(
        move || {
            let panes: Vec<(bool, f32)> = deps.panes.iter().map(|p| ((p.open)(), p.size.get())).collect();
            ((deps.room)(), panes)
        },
        move |(room, now), _| {
            let changes: Vec<(usize, f32)> = {
                let (mut want, mut shown) = (want.borrow_mut(), shown.borrow_mut());
                for (i, &(open, size)) in now.iter().enumerate() {
                    if size != shown[i] {
                        want[i] = size;
                        shown[i] = size;
                        if open {
                            first.set(i);
                        }
                    }
                }
                let asks: Vec<Ask> = panes
                    .iter()
                    .zip(now)
                    .zip(want.iter())
                    .map(|((p, &(open, _)), &want)| Ask { want, min: p.min, max: p.max, open })
                    .collect();
                for (i, size) in fit(*room, &asks, first.get()).into_iter().enumerate() {
                    if let Some(size) = size {
                        shown[i] = size;
                    }
                }
                shown.iter().copied().enumerate().filter(|&(i, size)| now[i].1 != size).collect()
            };
            // With nothing borrowed: this brings us back here.
            for (i, size) in changes {
                panes[i].size.set(size);
            }
        },
        true,
    );
    space
}

/// Returned by [`share_space`].
#[derive(Clone)]
pub struct SharedSpace {
    room: Rc<dyn Fn() -> f32>,
    panes: Rc<Vec<SharedPane>>,
}

impl SharedSpace {
    /// The largest size pane `index` can be dragged to now, for
    /// [`Split::max`](crate::Split::max). Reactive.
    pub fn most(&self, index: usize) -> f32 {
        let taken: f32 = self
            .panes
            .iter()
            .enumerate()
            .filter(|(i, p)| *i != index && (p.open)())
            .map(|(_, p)| p.min)
            .sum();
        let pane = &self.panes[index];
        ((self.room)() - taken).min(pane.max).max(pane.min)
    }
}

struct Ask {
    want: f32,
    min: f32,
    max: f32,
    open: bool,
}

/// The size of each open pane: `first` before the others, which keep at least
/// their least.
fn fit(room: f32, panes: &[Ask], first: usize) -> Vec<Option<f32>> {
    let mut left = room;
    let mut least: f32 = panes.iter().filter(|p| p.open).map(|p| p.min).sum();
    let mut sizes = vec![None; panes.len()];
    let order = std::iter::once(first).chain((0..panes.len()).filter(|&i| i != first));
    for i in order {
        let Some(pane) = panes.get(i).filter(|p| p.open) else { continue };
        least -= pane.min;
        let size = pane.want.min(pane.max).min(left - least).max(pane.min);
        left -= size;
        sizes[i] = Some(size);
    }
    sizes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sizes(room: f32, left: f32, right: Option<f32>, first: usize) -> (f32, Option<f32>) {
        let asks = [
            Ask { want: left, min: 160., max: 480., open: true },
            Ask { want: right.unwrap_or(0.), min: 300., max: 1200., open: right.is_some() },
        ];
        let sizes = fit(room, &asks, first);
        (sizes[0].unwrap(), sizes[1])
    }

    #[test]
    fn the_dragged_pane_wins_and_the_others_keep_their_least() {
        assert_eq!(sizes(1200., 240., Some(420.), 0), (240., Some(420.)));
        assert_eq!(sizes(776., 240., Some(560.), 1), (216., Some(560.)));
        assert_eq!(sizes(776., 240., Some(900.), 1), (160., Some(616.)));
        assert_eq!(sizes(776., 400., Some(420.), 0), (400., Some(376.)));
        assert_eq!(sizes(336., 480., None, 0), (336., None));
        // Not even the least fits: nothing goes below it.
        assert_eq!(sizes(100., 480., Some(400.), 0), (160., Some(300.)));
    }
}
