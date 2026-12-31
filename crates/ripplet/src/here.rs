//! Which window code belongs to, so that a shortcut or command acts in the
//! window it was used in.

use std::cell::Cell;

use gpui::WindowId;
use ripplet_reactive::{provide_context, use_context};

#[derive(Clone, Copy)]
struct InWindow(WindowId);

thread_local! {
    /// The window whose shortcut or menu item is running.
    static ACTING: Cell<Option<WindowId>> = const { Cell::new(None) };
    /// The window the user was in last.
    static ACTIVE: Cell<Option<WindowId>> = const { Cell::new(None) };
}

/// Everything made in the current scope belongs to `window`.
pub(crate) fn provide(window: &gpui::Window) {
    provide_context(InWindow(window.window_handle().window_id()));
}

/// The window the current scope belongs to; none outside every window.
pub(crate) fn of_scope() -> Option<WindowId> {
    use_context::<InWindow>().map(|w| w.0)
}

/// The window that is meant when code doesn't say which.
pub(crate) fn current() -> Option<WindowId> {
    ACTING.get().or_else(of_scope).or_else(|| ACTIVE.get())
}

pub(crate) fn activated(window: &gpui::Window) {
    ACTIVE.set(Some(window.window_handle().window_id()));
}

/// Runs `f` for something the user did in `window`.
pub(crate) fn acting_in<R>(window: WindowId, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<WindowId>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTING.set(self.0);
        }
    }
    let _restore = Restore(ACTING.replace(Some(window)));
    f()
}
