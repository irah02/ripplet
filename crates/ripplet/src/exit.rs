//! Saving things when the app ends.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use ripplet_reactive::{on_cleanup, untrack};

type Work = Rc<RefCell<Option<Box<dyn FnOnce()>>>>;

thread_local! {
    static WAITING: RefCell<Vec<(u64, Work)>> = const { RefCell::new(Vec::new()) };
    static NEXT: Cell<u64> = const { Cell::new(0) };
}

/// Runs `f` once when this scope ends: its window is closed, by a button or
/// by the system, or the app quits with the window still open. All that the
/// scope holds can still be read and written, and what `f` changes in
/// [`persisted`](crate::persist::persisted) signals is saved.
///
/// Use it instead of GPUI's `on_app_quit` for anything that reads signals:
/// closing the last window takes its signals away first and quits after, so
/// such a handler would panic, but only for those who close the window that way.
///
/// Of several, the last one registered runs first, so register it after what
/// it relies on. Does nothing outside a component or other scope.
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # fn write_down(_: &str) {}
/// fn note() -> Component {
///     component(|| {
///         let draft = signal(String::new());
///         on_exit(move || draft.with(|d| write_down(d)));
///         move |_, _| text_input(draft)
///     })
/// }
/// ```
pub fn on_exit(f: impl FnOnce() + 'static) {
    if ripplet_reactive::current_owner().is_none() {
        return;
    }
    let id = NEXT.replace(NEXT.get() + 1);
    let work: Work = Rc::new(RefCell::new(Some(Box::new(f))));
    WAITING.with(|w| w.borrow_mut().push((id, work.clone())));
    on_cleanup(move || {
        // Nothing may be left of it when the thread itself is ending.
        let _ = WAITING.try_with(|w| w.borrow_mut().retain(|(other, _)| *other != id));
        run(&work);
    });
}

fn run(work: &Work) {
    let f = work.borrow_mut().take();
    if let Some(f) = f {
        untrack(f);
    }
}

/// The app quits: runs what no closed window has run.
pub(crate) fn quit() {
    while let Some((_, work)) = WAITING.with(|w| w.borrow_mut().pop()) {
        // One that panics must not cost the others their work. The panic has
        // been printed.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&work)));
    }
    #[cfg(feature = "persist")]
    {
        crate::remember::quit();
        crate::persist::flush();
    }
}
