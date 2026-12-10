//! Bridges the reactive runtime to GPUI's invalidation.
//!
//! Signals can be written from anywhere on the main thread (click handlers,
//! async tasks, effects) without access to `&mut App`. When a component's
//! render observer is invalidated we record its `EntityId` and wake a
//! foreground task that calls `cx.notify(id)` for every dirty component on
//! the next run-loop tick. GPUI then re-renders only those views.

use std::cell::RefCell;
use std::collections::HashSet;

use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{App, BackgroundExecutor, EntityId, ForegroundExecutor};

struct Scheduler {
    dirty: HashSet<EntityId>,
    wake: UnboundedSender<()>,
    foreground: ForegroundExecutor,
    background: BackgroundExecutor,
}

thread_local! {
    static SCHEDULER: RefCell<Option<Scheduler>> = const { RefCell::new(None) };
}

/// Installs Ripplet into a GPUI app. [`crate::App::run`] does this for you;
/// call it yourself only when embedding Ripplet components in an existing
/// GPUI application.
pub fn init(cx: &mut App) {
    if SCHEDULER.with(|s| s.borrow().is_some()) {
        return;
    }
    crate::input::bind_keys(cx);
    crate::shortcut::install(cx);
    crate::focus::install(cx);
    let (wake, mut woken) = unbounded::<()>();
    cx.spawn(async move |cx| {
        while woken.next().await.is_some() {
            let dirty = SCHEDULER
                .with(|s| s.borrow_mut().as_mut().map(|s| std::mem::take(&mut s.dirty)).unwrap_or_default());
            if dirty.is_empty() {
                continue;
            }
            cx.update(|cx| {
                for id in dirty {
                    cx.notify(id);
                }
            });
        }
    })
    .detach();
    let foreground = cx.foreground_executor().clone();
    let background = cx.background_executor().clone();
    SCHEDULER
        .with(|s| *s.borrow_mut() = Some(Scheduler { dirty: HashSet::new(), wake, foreground, background }));
}

/// Whether [`init`] ran on this thread.
pub(crate) fn is_installed() -> bool {
    SCHEDULER.with(|s| s.borrow().is_some())
}

pub(crate) fn invalidate(id: EntityId) {
    SCHEDULER.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            let was_idle = s.dirty.is_empty();
            if s.dirty.insert(id) && was_idle {
                let _ = s.wake.unbounded_send(());
            }
        }
    });
}

fn with<R>(f: impl FnOnce(&Scheduler) -> R) -> R {
    SCHEDULER.with(|s| {
        f(s.borrow()
            .as_ref()
            .expect("ripplet: not initialised — start with ripplet::App::run or call ripplet::init(cx)"))
    })
}

/// Spawns a future on the UI thread. It may freely read and write signals.
pub fn spawn_local<R: 'static>(future: impl Future<Output = R> + 'static) -> gpui::Task<R> {
    with(|s| s.foreground.spawn(future))
}

/// Runs CPU-heavy or blocking work off the UI thread; `.await` the task
/// from a [`spawn_local`] future or a resource fetcher.
pub fn spawn_background<R: Send + 'static>(
    future: impl Future<Output = R> + Send + 'static,
) -> gpui::Task<R> {
    with(|s| s.background.spawn(future))
}

/// Resolves after `duration` (timers run on GPUI's executor).
pub fn sleep(duration: std::time::Duration) -> gpui::Task<()> {
    with(|s| s.background.timer(duration))
}
