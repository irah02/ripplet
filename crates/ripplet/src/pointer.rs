//! Pointer dragging that keeps tracking outside the element: sliders,
//! colour fields, splitters, brush strokes, panning.
//!
//! ```no_run
//! # use ripplet::gpui::{Pixels, Point};
//! # use ripplet::prelude::*;
//! # struct Stroke;
//! # impl Stroke {
//! #     fn begin(&self, _: Point<Pixels>) {}
//! #     fn extend(&self, _: Point<Pixels>) {}
//! #     fn finish(&self) {}
//! # }
//! # fn main() {
//! # let stroke = Stroke;
//! drag_area("canvas", move |e, _, _| match e.phase {
//!     DragPhase::Start => stroke.begin(e.local),
//!     DragPhase::Move => stroke.extend(e.local),
//!     DragPhase::End => stroke.finish(),
//!     _ => {}
//! })
//! .size_full();
//! # }
//! ```

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gpui::{
    AnyWindowHandle, App, Bounds, DispatchPhase, Div, ElementId, InteractiveElement, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, SharedString, Stateful,
    Styled, Window, canvas, div, point, px,
};
use ripplet_reactive::NodeId;

use crate::scheduler::with_app_later;

/// Which part of a drag an event is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DragPhase {
    /// The button went down.
    Start,
    /// The pointer moved with the button held.
    Move,
    /// The button was released, or the area disappeared from the window. Not
    /// sent when the component the area belongs to is unmounted, because its
    /// state is gone: use [`on_cleanup`](crate::on_cleanup) for that.
    End,
}

/// One step of a drag, from [`drag_area`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct DragEvent {
    /// Where in the drag this event is.
    pub phase: DragPhase,
    /// The button that started the drag.
    pub button: MouseButton,
    /// Pointer position in window coordinates.
    pub position: Point<Pixels>,
    /// Pointer position relative to the area's top-left corner (can be
    /// outside the area while dragging).
    pub local: Point<Pixels>,
    /// Where the drag started, relative to the area.
    pub start: Point<Pixels>,
    /// Movement since the previous event of this drag.
    pub delta: Point<Pixels>,
    /// The area's bounds in window coordinates.
    pub bounds: Bounds<Pixels>,
    /// Modifier keys held during this event.
    pub modifiers: Modifiers,
    /// Clicks in quick succession: 2 for a double-click (on `Start`).
    pub click_count: usize,
}

impl DragEvent {
    /// Movement since the drag started.
    pub fn total(&self) -> Point<Pixels> {
        self.local - self.start
    }

    /// `local` as fractions of the area's size, clamped to 0..=1.
    pub fn fraction(&self) -> (f32, f32) {
        let w = f32::from(self.bounds.size.width).max(1.);
        let h = f32::from(self.bounds.size.height).max(1.);
        ((f32::from(self.local.x) / w).clamp(0., 1.), (f32::from(self.local.y) / h).clamp(0., 1.))
    }
}

type Handler = Rc<dyn Fn(&DragEvent, &mut Window, &mut App)>;

/// The drag in progress. There is one pointer, so one drag at a time; it
/// lives outside the element because the element is rebuilt on every
/// render (often by the drag itself).
struct Drag {
    key: SharedString,
    button: MouseButton,
    start: Point<Pixels>,
    last: Point<Pixels>,
    bounds: Bounds<Pixels>,
    handler: Handler,
    modifiers: Modifiers,
    window: AnyWindowHandle,
    /// The scope the handler belongs to.
    owner: Option<NodeId>,
    /// Gone when the area is no longer in the window's current frame.
    shown: Weak<Shown>,
}

/// Held by a painted area's mouse listeners. They live exactly as long as
/// the frame they are in, also when a cached view is reused.
struct Shown(SharedString);

impl Drop for Shown {
    fn drop(&mut self) {
        let gone = |key: &SharedString| {
            DRAG.try_with(|d| {
                let d = d.try_borrow().ok()?;
                d.as_ref().filter(|d| d.key == *key && d.shown.strong_count() == 0).map(|d| d.window)
            })
            .ok()
            .flatten()
        };
        let Some(window) = gone(&self.0) else { return };
        let key = self.0.clone();
        // This runs while a frame is drawn: end the drag right after it.
        with_app_later(move |cx| {
            if gone(&key).is_none() {
                return;
            }
            let Some(drag) = DRAG.with(|d| d.borrow_mut().take()) else { return };
            if drag.owner.is_some_and(|o| !ripplet_reactive::owner_alive(o)) {
                return;
            }
            let event = DragEvent {
                phase: DragPhase::End,
                button: drag.button,
                position: drag.last,
                local: drag.last - drag.bounds.origin,
                start: drag.start,
                delta: point(px(0.), px(0.)),
                bounds: drag.bounds,
                modifiers: drag.modifiers,
                click_count: 1,
            };
            let _ = window.update(cx, |_, window, cx| {
                (drag.handler)(&event, window, cx);
                window.refresh();
            });
        });
    }
}

thread_local! {
    static DRAG: RefCell<Option<Drag>> = const { RefCell::new(None) };
    /// Set by the innermost area that took the current press.
    static CLAIMED: Cell<bool> = const { Cell::new(false) };
}

/// Whether a [`drag_area`] is being dragged right now.
pub fn is_dragging() -> bool {
    DRAG.with(|d| d.borrow().is_some())
}

/// An element that reports pointer drags to `on_drag`, with any mouse
/// button. While a button is held the drag keeps reporting moves (and the
/// release) even outside the element and the window. Style it and add
/// children like any `div`. Give each area a distinct `id`; it is also the
/// area's debug selector.
pub fn drag_area(
    id: impl Into<ElementId>,
    on_drag: impl Fn(&DragEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id = id.into();
    let key: SharedString = id.to_string().into();
    let handler: Handler = Rc::new(on_drag);
    let bounds = Rc::new(Cell::new(Bounds::default()));
    let owner = ripplet_reactive::current_owner();
    let shown = Rc::new(RefCell::new(Weak::new()));
    let tracker = canvas(
        {
            let (key, handler, bounds) = (key.clone(), handler.clone(), bounds.clone());
            move |b, window, _| {
                bounds.set(b);
                // The newest render's handler sees the newest state.
                let window = window.window_handle();
                DRAG.with(|d| {
                    let mut d = d.borrow_mut();
                    if let Some(drag) = d.as_mut().filter(|d| d.key == key && d.window == window) {
                        drag.bounds = b;
                        drag.handler = handler;
                        drag.owner = owner;
                    }
                });
            }
        },
        {
            let (key, shown) = (key.clone(), shown.clone());
            move |_, (), window, _| {
                let here = Rc::new(Shown(key.clone()));
                *shown.borrow_mut() = Rc::downgrade(&here);
                let handle = window.window_handle();
                DRAG.with(|d| {
                    let mut d = d.borrow_mut();
                    // Another window may show an area of the same name.
                    if let Some(drag) = d.as_mut().filter(|d| d.key == key && d.window == handle) {
                        drag.shown = Rc::downgrade(&here);
                    }
                });
                // Registered on every paint: cached frames replay listeners.
                window.on_mouse_event(|_: &MouseDownEvent, phase, _, _| {
                    if phase == DispatchPhase::Capture {
                        CLAIMED.with(|c| c.set(false));
                    }
                });
                let k = key.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        dispatch(&k, DragPhase::Move, e.position, e.modifiers, None, window, cx);
                    }
                });
                window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                    let _ = &here;
                    if phase == DispatchPhase::Capture {
                        dispatch(&key, DragPhase::End, e.position, e.modifiers, Some(e.button), window, cx);
                    }
                });
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    let selector = key.to_string();
    div().id(id).debug_selector(move || selector.clone()).relative().child(tracker).on_any_mouse_down(
        move |e: &MouseDownEvent, window, cx| {
            // The innermost area takes the press. Propagation isn't stopped,
            // so the area still gets focus.
            if CLAIMED.with(|c| c.replace(true)) {
                return;
            }
            // Another button pressed during a drag doesn't replace it, here or
            // over another area: the first button's release would then never be
            // reported.
            let here = window.window_handle();
            if DRAG.with(|d| d.borrow().as_ref().is_some_and(|d| d.window == here && d.button != e.button)) {
                return;
            }
            let b = bounds.get();
            let local = e.position - b.origin;
            DRAG.with(|d| {
                *d.borrow_mut() = Some(Drag {
                    key: key.clone(),
                    button: e.button,
                    start: local,
                    last: e.position,
                    bounds: b,
                    handler: handler.clone(),
                    modifiers: e.modifiers,
                    window: window.window_handle(),
                    owner,
                    shown: shown.borrow().clone(),
                })
            });
            let event = DragEvent {
                phase: DragPhase::Start,
                button: e.button,
                position: e.position,
                local,
                start: local,
                delta: point(px(0.), px(0.)),
                bounds: b,
                modifiers: e.modifiers,
                click_count: e.click_count,
            };
            handler(&event, window, cx);
            window.refresh();
        },
    )
}

fn dispatch(
    key: &SharedString,
    phase: DragPhase,
    position: Point<Pixels>,
    modifiers: Modifiers,
    released: Option<MouseButton>,
    window: &mut Window,
    cx: &mut App,
) {
    let found = DRAG.with(|d| {
        let mut slot = d.borrow_mut();
        let here = window.window_handle();
        let drag = slot.as_mut().filter(|d| d.key == *key && d.window == here)?;
        if released.is_some_and(|b| b != drag.button) {
            return None;
        }
        let event = DragEvent {
            phase,
            button: drag.button,
            position,
            local: position - drag.bounds.origin,
            start: drag.start,
            delta: position - drag.last,
            bounds: drag.bounds,
            modifiers,
            click_count: 1,
        };
        drag.last = position;
        drag.modifiers = modifiers;
        let handler = drag.handler.clone();
        if phase == DragPhase::End {
            *slot = None;
        }
        Some((handler, event))
    });
    if let Some((handler, event)) = found {
        handler(&event, window, cx);
        window.refresh();
    }
}
