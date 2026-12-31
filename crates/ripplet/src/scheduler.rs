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
use std::sync::Arc;

use gpui::{App, BackgroundExecutor, EntityId, ForegroundExecutor, RenderImage};

/// Work queued for the next tick that needs the app.
type AppWork = Box<dyn FnOnce(&mut App)>;

struct Scheduler {
    dirty: HashSet<EntityId>,
    /// Images to remove from every window's GPU atlas.
    stale_images: Vec<Arc<RenderImage>>,
    /// Work that needs `&mut App`, queued from code without it.
    later: Vec<AppWork>,
    wake: UnboundedSender<()>,
    foreground: ForegroundExecutor,
    background: BackgroundExecutor,
}

thread_local! {
    static IMAGES_FREED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static SCHEDULER: RefCell<Option<Scheduler>> = const { RefCell::new(None) };
}

struct Installed;
impl gpui::Global for Installed {}

/// Installs Ripplet into a GPUI app. [`crate::App::run`] does this for you;
/// call it yourself only when embedding Ripplet components in an existing
/// GPUI application.
pub fn init(cx: &mut App) {
    // Per app, not per thread: tests start several on one.
    if cx.has_global::<Installed>() {
        return;
    }
    cx.set_global(Installed);
    crate::input::bind_keys(cx);
    crate::shortcut::install(cx);
    crate::focus::install(cx);
    crate::app_menu::install(cx);
    crate::motion::install(cx);
    crate::notify::install(cx);
    cx.on_app_quit(|_| {
        #[cfg(feature = "persist")]
        let backups = crate::recovery::quit();
        crate::exit::quit();
        async move {
            #[cfg(feature = "persist")]
            backups.await;
        }
    })
    .detach();
    let (wake, mut woken) = unbounded::<()>();
    cx.spawn(async move |cx| {
        while woken.next().await.is_some() {
            let (dirty, stale, later) = SCHEDULER.with(|s| {
                s.borrow_mut()
                    .as_mut()
                    .map(|s| {
                        (
                            std::mem::take(&mut s.dirty),
                            std::mem::take(&mut s.stale_images),
                            std::mem::take(&mut s.later),
                        )
                    })
                    .unwrap_or_default()
            });
            if dirty.is_empty() && stale.is_empty() && later.is_empty() {
                continue;
            }
            cx.update(|cx| {
                for work in later {
                    work(cx);
                }
                for image in stale {
                    cx.drop_image(image, None);
                    IMAGES_FREED.with(|n| n.set(n.get() + 1));
                }
                for id in dirty {
                    cx.notify(id);
                }
            });
        }
    })
    .detach();
    let foreground = cx.foreground_executor().clone();
    let background = cx.background_executor().clone();
    SCHEDULER.with(|s| {
        *s.borrow_mut() = Some(Scheduler {
            dirty: HashSet::new(),
            stale_images: Vec::new(),
            later: Vec::new(),
            wake,
            foreground,
            background,
        })
    });
}

/// Whether [`init`] ran on this thread.
pub(crate) fn is_installed() -> bool {
    SCHEDULER.with(|s| s.borrow().is_some())
}

/// Frees `image`'s GPU texture in every window on the next tick. For code
/// without `&mut App` at hand, such as `on_cleanup`.
pub(crate) fn free_image_later(image: Arc<RenderImage>) {
    // Also called while the thread ends, when there is nothing left to free.
    let _ = SCHEDULER.try_with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            if s.dirty.is_empty() && s.stale_images.is_empty() && s.later.is_empty() {
                let _ = s.wake.unbounded_send(());
            }
            s.stale_images.push(image);
        }
    });
}

/// Runs `f` with the app on the next tick: for code without `&mut App` at
/// hand (signal handlers, channel handlers, cleanups).
pub(crate) fn with_app_later(f: impl FnOnce(&mut App) + 'static) {
    SCHEDULER.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            if s.dirty.is_empty() && s.stale_images.is_empty() && s.later.is_empty() {
                let _ = s.wake.unbounded_send(());
            }
            s.later.push(Box::new(f));
        }
    });
}

/// How many images [`free_image_later`] has freed on this thread.
#[cfg(feature = "test-support")]
pub(crate) fn images_freed() -> usize {
    IMAGES_FREED.with(|n| n.get())
}

/// `id` is being drawn, with everything that changed so far.
pub(crate) fn rendered(id: EntityId) {
    SCHEDULER.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            s.dirty.remove(&id);
        }
    });
}

pub(crate) fn invalidate(id: EntityId) {
    SCHEDULER.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            let was_idle = s.dirty.is_empty() && s.stale_images.is_empty() && s.later.is_empty();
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
///
/// Which of these you want:
///
/// | To | Use |
/// | --- | --- |
/// | load a value, and again when something changes | [`resource`](crate::resource()) |
/// | compute it on a background thread, where only the newest result counts | [`restartable`](crate::restartable) |
/// | do one long piece of work, with progress and Cancel | [`task`](crate::task()) |
/// | `await` something on the UI thread, and set signals | `spawn_local` |
/// | the same, only while a document or window exists | [`spawn_for`] |
/// | get slow work off the UI thread, inside one of the above | [`spawn_background`] |
pub fn spawn_local<R: 'static>(future: impl Future<Output = R> + 'static) -> gpui::Task<R> {
    with(|s| s.foreground.spawn(future))
}

/// Like [`spawn_local`], for work that belongs to something: once `owner` (a
/// signal, memo or scope) is gone, the future is dropped at its next step
/// instead of going on, and the task gives `None`.
///
/// Use it whenever a future touches signals after an `.await` and could
/// outlive them: a file picker or a download is still there when the document
/// it was for has been closed, and using a signal of that document would panic.
///
/// ```no_run
/// # use ripplet::dialogs::{self, OpenDialog};
/// # use ripplet::prelude::*;
/// # fn f(images: Signal<Vec<std::path::PathBuf>>) {
/// spawn_for(images, async move {
///     if let Some(paths) = dialogs::open(OpenDialog::files().multiple()).await {
///         images.update(|i| i.extend(paths)); // `images` is still there
///     }
/// })
/// .detach();
/// # }
/// ```
pub fn spawn_for<R: 'static>(
    owner: impl Into<ripplet_reactive::NodeId>,
    future: impl Future<Output = R> + 'static,
) -> gpui::Task<Option<R>> {
    let owner = owner.into();
    let mut future = Some(Box::pin(future));
    spawn_local(std::future::poll_fn(move |cx| {
        if !ripplet_reactive::owner_alive(owner) {
            future = None;
        }
        match &mut future {
            Some(f) => f.as_mut().poll(cx).map(Some),
            None => std::task::Poll::Ready(None),
        }
    }))
}

/// Runs CPU-heavy or blocking work off the UI thread; `.await` the task
/// from a [`spawn_local`] future (which has a table of what to use when) or a
/// resource fetcher.
pub fn spawn_background<R: Send + 'static>(
    future: impl Future<Output = R> + Send + 'static,
) -> gpui::Task<R> {
    with(|s| s.background.spawn(future))
}

/// Resolves after `duration` (timers run on GPUI's executor).
pub fn sleep(duration: std::time::Duration) -> gpui::Task<()> {
    // GPUI 0.3's `timer` returns a `Task`, later versions a `Timer` future:
    // spawning it as a task works with both.
    with(|s| {
        let timer = s.background.timer(duration);
        s.background.spawn(timer)
    })
}
