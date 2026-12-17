//! [`error_boundary`] and [`suspense`].
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # fn profile_page() -> Div {
//! #     div()
//! # }
//! # fn main() {
//! error_boundary(
//!     |error, reset| div().child(format!("Something broke: {error}")).child(
//!         ui::button("retry", "Try again", Variant::Primary).on_click(move |_, _, _| reset.reset())),
//!     || suspense(|| ui::muted("Loading…"), || profile_page()),
//! );
//! # }
//! ```

use std::any::Any;
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, Location, catch_unwind};
use std::rc::Rc;

use gpui::{AnyElement, IntoElement, ParentElement, SharedString, Styled, div};
use ripplet_reactive::{Signal, effect, on_cleanup, provide_context, signal, untrack, use_context};

use crate::component::Component;

// ===========================================================================
// Error boundary
// ===========================================================================

/// The nearest error boundary, found through context.
#[derive(Clone, Copy)]
pub(crate) struct Boundary {
    error: Signal<Option<SharedString>>,
}

impl Boundary {
    /// The boundary enclosing the current owner, if any.
    pub(crate) fn current() -> Option<Boundary> {
        use_context::<Boundary>()
    }

    fn report(&self, message: SharedString) {
        // Keep the first error: later ones are usually knock-on effects.
        if self.error.with_untracked(Option::is_none) {
            self.error.set(Some(message));
        }
    }
}

/// Runs `f`; if it panics, reports the panic to `boundary` and returns
/// `None`. Without a boundary the panic continues unwinding.
pub(crate) fn catch<R>(boundary: Option<Boundary>, f: impl FnOnce() -> R) -> Option<R> {
    let Some(boundary) = boundary else { return Some(f()) };
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(value) => Some(value),
        Err(payload) => {
            boundary.report(panic_message(payload.as_ref()));
            None
        }
    }
}

fn panic_message(payload: &(dyn Any + Send)) -> SharedString {
    if let Some(s) = payload.downcast_ref::<&str>() {
        SharedString::new(*s)
    } else if let Some(s) = payload.downcast_ref::<String>() {
        SharedString::from(s.clone())
    } else {
        "unknown error".into()
    }
}

/// Resets an [`error_boundary`]: its children are built again from scratch.
#[derive(Clone, Copy)]
pub struct ErrorReset(Signal<Option<SharedString>>);

impl ErrorReset {
    /// Clears the error, so the boundary builds its children again.
    pub fn reset(&self) {
        self.0.set(None);
    }
}

/// Renders `children`, or `fallback(message, reset)` once a component
/// inside it panics while setting up or rendering. The broken subtree is
/// disposed; `reset.reset()` builds it again.
///
/// Panics in event handlers, effects and async tasks aren't caught: they
/// don't happen while rendering. Return errors from those through state.
#[track_caller]
pub fn error_boundary<F: IntoElement, C: IntoElement>(
    fallback: impl Fn(SharedString, ErrorReset) -> F + 'static,
    children: impl Fn() -> C + 'static,
) -> Component {
    Component::build(Location::caller(), move |_, _| {
        let error = signal(None::<SharedString>);
        let boundary = Boundary { error };
        provide_context(boundary);
        move |_: &mut gpui::Window, _: &mut gpui::App| -> AnyElement {
            if let Some(message) = error.get() {
                return fallback(message, ErrorReset(error)).into_any_element();
            }
            match catch(Some(boundary), || children().into_any_element()) {
                Some(el) => el,
                None => div().into_any_element(), // fallback shows next frame
            }
        }
    })
}

// ===========================================================================
// Suspense
// ===========================================================================

/// The nearest suspense, found through context: how many resources inside
/// it are loading with nothing to show yet.
#[derive(Clone, Copy)]
pub(crate) struct Suspense {
    pending: Signal<usize>,
}

impl Suspense {
    /// Counts the resource whose loading state is `loading` towards the
    /// nearest suspense, for as long as the current owner lives.
    pub(crate) fn register(loading: impl Fn() -> bool + 'static) {
        let Some(suspense) = use_context::<Suspense>() else { return };
        let counted = Rc::new(Cell::new(false));
        let c = counted.clone();
        effect(move || {
            let now = loading();
            if now != c.get() {
                c.set(now);
                untrack(|| suspense.pending.update(|n| if now { *n += 1 } else { *n -= 1 }));
            }
        });
        on_cleanup(move || {
            if counted.get() {
                suspense.pending.update(|n| *n -= 1);
            }
        });
    }
}

/// Shows `fallback` while any [`resource`](crate::resource) created inside
/// `children` is loading with no value yet, then the children. The children
/// are mounted (and their resources fetching) all along, just not shown.
/// A [`refetch`](crate::Resource::refetch) keeps the old value and doesn't
/// bring the fallback back; a change of a resource's source does.
#[track_caller]
pub fn suspense<F: IntoElement, C: IntoElement>(
    fallback: impl Fn() -> F + 'static,
    children: impl Fn() -> C + 'static,
) -> Component {
    Component::build(Location::caller(), move |_, _| {
        let pending = signal(0usize);
        provide_context(Suspense { pending });
        move |_: &mut gpui::Window, _: &mut gpui::App| -> AnyElement {
            let content = children().into_any_element();
            if pending.get() == 0 {
                return content;
            }
            div()
                .size_full()
                .child(fallback())
                .child(div().absolute().size_0().overflow_hidden().opacity(0.).child(content))
                .into_any_element()
        }
    })
}
