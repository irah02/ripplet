//! Background tasks with reactive progress, results and cancellation.
//!
//! Use [`task`] for CPU-heavy or blocking work that should report progress
//! and can be cancelled:
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # fn main() {
//! let extraction = task(|ctx: TaskCtx| {
//!     for i in 0..100 {
//!         if ctx.cancelled() {
//!             return None;
//!         }
//!         ctx.progress(i as f32 / 100.0);
//!         // ... work on chunk `i` ...
//!     }
//!     Some("extracted pages")
//! });
//! // in render: extraction.progress(), extraction.status(), extraction.result()
//! # }
//! ```
//!
//! A task runs on GPUI's background executor. Its [`TaskCtx`] reports
//! progress and asks whether the handle was dropped or cancelled. Dropping
//! the returned [`TaskHandle`] cancels the task too, so a component that
//! keeps the handle has its work stopped when it unmounts.
//!
//! [`job`](crate::job) is a task with a window of its own: progress, Cancel, and
//! something to do at the end.
//!
//! [`restartable`] is the "latest wins" variant: it reruns whenever its
//! reactive source changes, cancelling the previous run, and publishes only
//! the newest result. Add [`TaskHandle::debounce`] to wait for a quiet period
//! before starting, as for a search or filter preview:
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # use std::time::Duration;
//! # fn main() {
//! let query = signal(String::new());
//! let preview = restartable(query, |query, ctx: TaskCtx| {
//!     if ctx.cancelled() {
//!         return None;
//!     }
//!     Some(query.len())
//! })
//! .debounce(Duration::from_millis(150));
//! # }
//! ```

use std::cell::{Cell, RefCell};
use std::panic::AssertUnwindSafe;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use ripplet_reactive::{Effect, Memo, ReadSignal, Signal, current_owner, on_cleanup, signal, watch};

use crate::scheduler::{sleep, spawn_background, spawn_local};

/// The state of a [`TaskHandle`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TaskStatus {
    /// The task is queued or running (or waiting for a debounce delay).
    Running,
    /// The task returned `Some(result)`.
    Done,
    /// The task was cancelled, returned `None`, or its handle was dropped.
    Cancelled,
    /// The task panicked.
    Failed,
}

/// Context passed to a [`task`] or [`restartable`] closure running on the
/// background executor. Progress updates are delivered to the handle's
/// reactive signals on the UI thread.
pub struct TaskCtx {
    stage: Arc<Stage>,
    on_progress: Arc<dyn Fn(f32) + Send + Sync>,
}

/// How far a run is: whether it can still be cancelled.
#[derive(Default)]
struct Stage(AtomicU8);

const OPEN: u8 = 0;
const STOPPED: u8 = 1;
const COMMITTED: u8 = 2;

impl Stage {
    fn go(&self, to: u8) -> bool {
        let was = self.0.compare_exchange(OPEN, to, Ordering::AcqRel, Ordering::Acquire);
        was.is_ok() || was == Err(to)
    }

    /// False if it is too late.
    fn stop(&self) -> bool {
        self.go(STOPPED)
    }

    fn stopped(&self) -> bool {
        self.0.load(Ordering::Acquire) == STOPPED
    }
}

/// A run was cancelled; see [`TaskCtx::commit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Cancelled")
    }
}

impl std::error::Error for Cancelled {}

impl From<Cancelled> for String {
    fn from(c: Cancelled) -> String {
        c.to_string()
    }
}

/// For the same work without a task, as in a test or a command run by another
/// program: never cancelled, its progress goes nowhere.
impl Default for TaskCtx {
    fn default() -> Self {
        TaskCtx { stage: Arc::default(), on_progress: Arc::new(|_| {}) }
    }
}

impl TaskCtx {
    /// Call right before writing or sending the result. From then on the run
    /// can't be cancelled, so nobody is told that it was while the file is
    /// there. An error if it was cancelled before.
    ///
    /// ```no_run
    /// # use ripplet::prelude::*;
    /// # fn work(ctx: &TaskCtx, bytes: Vec<u8>) -> Result<(), String> {
    /// ctx.commit()?;
    /// std::fs::write("report.pdf", bytes).map_err(|e| e.to_string())
    /// # }
    /// ```
    pub fn commit(&self) -> Result<(), Cancelled> {
        if self.stage.go(COMMITTED) { Ok(()) } else { Err(Cancelled) }
    }

    /// Whether the handle was cancelled or dropped. Check this between
    /// batches of work and return `None` when it becomes `true`.
    pub fn cancelled(&self) -> bool {
        self.stage.stopped()
    }

    /// Reports progress in `0..=1` (values outside that range are clamped).
    /// Ignored once the task is cancelled.
    pub fn progress(&self, value: f32) {
        if !self.cancelled() {
            (self.on_progress)(value.clamp(0.0, 1.0));
        }
    }
}

impl std::fmt::Debug for TaskCtx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskCtx").field("cancelled", &self.cancelled()).finish()
    }
}

/// A reactive input that [`restartable`], [`crate::debounced`] and
/// [`crate::throttled`] can watch: a [`Signal`], [`ReadSignal`], [`Memo`], or
/// any closure that reads signals.
pub trait TaskSource<S> {
    /// Reads the current value and subscribes the current scope to changes.
    fn read(&self) -> S;
}

impl<S: Clone + 'static> TaskSource<S> for Signal<S> {
    fn read(&self) -> S {
        self.get()
    }
}

impl<S: Clone + 'static> TaskSource<S> for ReadSignal<S> {
    fn read(&self) -> S {
        self.get()
    }
}

impl<S: Clone + PartialEq + 'static> TaskSource<S> for Memo<S> {
    fn read(&self) -> S {
        self.get()
    }
}

impl<S, F: Fn() -> S + 'static> TaskSource<S> for F {
    fn read(&self) -> S {
        self()
    }
}

enum RunEvent<T> {
    /// The latest progress is in the run's shared slot; see [`start_run`].
    Progress,
    Done(T),
    Cancelled,
    Failed,
}

#[derive(Default)]
struct RunTasks {
    /// A debounce timer waiting to start the next run.
    pending: Option<gpui::Task<()>>,
    background: Option<gpui::Task<()>>,
    listener: Option<gpui::Task<()>>,
}

struct Inner<T: 'static> {
    progress: Signal<f32>,
    status: Signal<TaskStatus>,
    result: Signal<Option<T>>,
    /// Increases whenever a run is started or cancelled, so stale events and
    /// debounce timers do nothing.
    generation: Cell<u64>,
    /// Cancellation flag of the current (or most recent) run.
    stage: RefCell<Arc<Stage>>,
    /// The background work and its UI-side listener for the current run.
    tasks: RefCell<RunTasks>,
    /// For [`restartable`]: the effect watching the source.
    effect: RefCell<Option<Effect>>,
    /// For [`restartable`]: the debounce setting, read reactively by the
    /// effect so calling [`TaskHandle::debounce`] reconfigures it.
    debounce: Option<Signal<Option<Duration>>>,
}

/// A handle to a background task, with reactive signals for its progress,
/// status and result. Dropping the handle cancels the task.
pub struct TaskHandle<T: 'static> {
    inner: Rc<Inner<T>>,
}

impl<T: 'static> TaskHandle<T> {
    /// Current progress in `0..=1` (tracked; starts at 0).
    pub fn progress(&self) -> f32 {
        self.inner.progress.get()
    }

    /// Current status (tracked).
    pub fn status(&self) -> TaskStatus {
        self.inner.status.get()
    }

    /// Cancels the running task (or a pending debounce). Dropping the handle
    /// does the same. Cancelling an already finished task is a no-op.
    ///
    /// False if it is too late, as the task has said by [`TaskCtx::commit`]:
    /// it goes on then.
    pub fn cancel(&self) -> bool {
        let running = self.inner.status.with_untracked(|s| *s == TaskStatus::Running);
        if !running {
            return true;
        }
        if !self.inner.stage.borrow().stop() {
            return false;
        }
        cancel_current(&self.inner);
        self.inner.status.set(TaskStatus::Cancelled);
        true
    }

    /// Delays each [`restartable`] run by `delay`, restarting the debounce
    /// timer whenever the source changes. Has no effect on a single [`task`].
    ///
    /// ```no_run
    /// # use ripplet::prelude::*;
    /// # use std::time::Duration;
    /// # fn main() {
    /// # let query = signal(String::new());
    /// let preview = restartable(query, |query, ctx: TaskCtx| {
    ///     if ctx.cancelled() { return None }
    ///     Some(query.len())
    /// })
    /// .debounce(Duration::from_millis(150));
    /// # }
    /// ```
    pub fn debounce(self, delay: Duration) -> Self {
        if let Some(debounce) = self.inner.debounce {
            debounce.set(Some(delay));
        }
        self
    }
}

impl<T: Clone + 'static> TaskHandle<T> {
    /// The result once the task is [`TaskStatus::Done`] (tracked).
    pub fn result(&self) -> Option<T> {
        self.inner.result.get()
    }
}

impl<T> Drop for TaskHandle<T> {
    fn drop(&mut self) {
        self.inner.stage.take().stop();
        bump_generation(&self.inner);
        *self.inner.tasks.borrow_mut() = RunTasks::default();
        if let Some(effect) = self.inner.effect.borrow_mut().take() {
            effect.dispose();
        }
    }
}

fn new_inner<T: 'static>(debounce: Option<Signal<Option<Duration>>>) -> Rc<Inner<T>> {
    let inner = Rc::new(Inner {
        progress: signal(0.0),
        status: signal(TaskStatus::Running),
        result: signal(None),
        generation: Cell::new(0),
        stage: RefCell::default(),
        tasks: RefCell::new(RunTasks::default()),
        effect: RefCell::new(None),
        debounce,
    });
    // The handle may be dropped later than the scope whose signals it uses.
    if current_owner().is_some() {
        let inner = Rc::downgrade(&inner);
        on_cleanup(move || {
            if let Some(inner) = inner.upgrade() {
                cancel_current(&inner);
            }
        });
    }
    inner
}

fn bump_generation<T>(inner: &Inner<T>) {
    inner.generation.set(inner.generation.get().wrapping_add(1));
}

/// Stops the current run and invalidates pending debounce timers.
fn cancel_current<T>(inner: &Rc<Inner<T>>) {
    bump_generation(inner);
    inner.stage.take().stop();
    *inner.tasks.borrow_mut() = RunTasks::default();
}

/// Starts a new run, cancelling the previous one. With a delay, waits before
/// spawning so quick source changes coalesce into one run; a delay of zero
/// only waits for the current update to end.
fn begin_run<T: Send + 'static>(
    inner: &Rc<Inner<T>>,
    work: impl FnOnce(TaskCtx) -> Option<T> + Send + 'static,
    delay: Option<Duration>,
) {
    cancel_current(inner);
    inner.progress.set(0.0);
    inner.status.set(TaskStatus::Running);
    inner.result.set_always(None);

    let Some(delay) = delay else {
        start_run(inner, work);
        return;
    };

    let generation = inner.generation.get();
    let weak = Rc::downgrade(inner);
    let timer = spawn_local(async move {
        sleep(delay).await;
        let Some(inner) = weak.upgrade() else { return };
        if inner.generation.get() != generation || inner.stage.borrow().stopped() {
            return;
        }
        start_run(&inner, work);
    });
    // Dropping the handle (or restarting) drops this task and its timer.
    inner.tasks.borrow_mut().pending = Some(timer);
}

fn start_run<T: Send + 'static>(
    inner: &Rc<Inner<T>>,
    work: impl FnOnce(TaskCtx) -> Option<T> + Send + 'static,
) {
    let generation = inner.generation.get();
    let cancel = inner.stage.borrow().clone();
    let (tx, mut rx) = unbounded::<RunEvent<T>>();
    let progress_tx: UnboundedSender<RunEvent<T>> = tx.clone();
    // Progress goes through one slot: a worker reporting in a tight loop
    // overwrites the value and wakes the UI only when it has read the last
    // one, so the UI sets the signal at most once per wake, not once per call.
    let latest = Arc::new(AtomicU32::new(0f32.to_bits()));
    let unread = Arc::new(AtomicBool::new(false));
    let (slot, flag) = (latest.clone(), unread.clone());
    let on_progress = Arc::new(move |value: f32| {
        slot.store(value.to_bits(), Ordering::Release);
        if !flag.swap(true, Ordering::AcqRel) {
            let _ = progress_tx.unbounded_send(RunEvent::Progress);
        }
    });
    let ctx = TaskCtx { stage: cancel.clone(), on_progress };
    let final_tx = tx;
    let background_cancel = cancel.clone();
    let background = spawn_background(async move {
        let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| work(ctx)));
        let event = match outcome {
            Ok(Some(value)) if !background_cancel.stopped() => RunEvent::Done(value),
            Ok(Some(_)) | Ok(None) => RunEvent::Cancelled,
            Err(_) if background_cancel.stopped() => RunEvent::Cancelled,
            Err(_) => RunEvent::Failed,
        };
        let _ = final_tx.unbounded_send(event);
    });

    let listener_weak = Rc::downgrade(inner);
    let listener = spawn_local(async move {
        while let Some(event) = rx.next().await {
            let Some(inner) = listener_weak.upgrade() else { break };
            if inner.generation.get() != generation || inner.stage.borrow().stopped() {
                break;
            }
            match event {
                RunEvent::Progress => {
                    unread.store(false, Ordering::Release);
                    inner.progress.set(f32::from_bits(latest.load(Ordering::Acquire)));
                }
                RunEvent::Done(value) => {
                    inner.result.set_always(Some(value));
                    inner.status.set(TaskStatus::Done);
                    break;
                }
                RunEvent::Cancelled => {
                    inner.status.set(TaskStatus::Cancelled);
                    break;
                }
                RunEvent::Failed => {
                    inner.status.set(TaskStatus::Failed);
                    break;
                }
            }
        }
    });

    let mut tasks = inner.tasks.borrow_mut();
    tasks.background = Some(background);
    tasks.listener = Some(listener);
}

/// Runs `work` on the background executor and returns a reactive handle to
/// its progress, status and result.
///
/// The closure returns `Some(result)` on success or `None` to stop early
/// (normally after observing [`TaskCtx::cancelled`]); returning `None` marks
/// the task [`TaskStatus::Cancelled`]. A panic in `work` marks it
/// [`TaskStatus::Failed`]. Progress is reported with [`TaskCtx::progress`]
/// and can be read from [`TaskHandle::progress`] in render.
///
/// Dropping the handle or calling [`TaskHandle::cancel`] cancels the task:
/// [`TaskCtx::cancelled`] becomes `true`, pending progress/result updates are
/// ignored, and no `result()` is published.
///
/// For other kinds of work, see the table at
/// [`spawn_local`](crate::spawn_local).
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # fn main() {
/// let t = task(|ctx: TaskCtx| {
///     for i in 0..100 {
///         if ctx.cancelled() {
///             return None;
///         }
///         ctx.progress(i as f32 / 100.0);
///     }
///     Some(42)
/// });
/// # }
/// ```
pub fn task<T: Send + 'static>(work: impl FnOnce(TaskCtx) -> Option<T> + Send + 'static) -> TaskHandle<T> {
    let inner = new_inner(None);
    begin_run(&inner, work, None);
    TaskHandle { inner }
}

/// "Latest wins": runs `work` on the background executor for the current
/// value of `source`, and starts over whenever `source` changes. The
/// previous run is cancelled and its progress or result is never published
/// after the newer run starts.
///
/// `source` can be a [`Signal`], [`ReadSignal`], [`Memo`], or a closure
/// reading signals. Chain [`TaskHandle::debounce`] to wait for a quiet
/// period after the last change before starting a run.
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # use std::time::Duration;
/// # fn main() {
/// let query = signal(String::new());
/// let preview = restartable(query, |query, ctx: TaskCtx| {
///     if ctx.cancelled() {
///         return None;
///     }
///     Some(filter_previews(&query))
/// })
/// .debounce(Duration::from_millis(150));
/// # }
/// # fn filter_previews(query: &str) -> Vec<String> { vec![query.to_owned()] }
/// ```
pub fn restartable<S, T, F>(source: impl TaskSource<S> + 'static, work: F) -> TaskHandle<T>
where
    S: Clone + PartialEq + Send + 'static,
    T: Send + 'static,
    F: Fn(S, TaskCtx) -> Option<T> + Send + Sync + 'static,
{
    let debounce = signal(None::<Duration>);
    let inner = new_inner(Some(debounce));
    let work = Arc::new(work);
    let effect_inner = Rc::downgrade(&inner);
    // `debounce` is only called on what this returns: give it the chance.
    let mut first = true;
    let effect = watch(
        move || (source.read(), debounce.get()),
        move |(value, delay), _| {
            let Some(inner) = effect_inner.upgrade() else { return };
            let value = value.clone();
            let delay = delay.or(std::mem::take(&mut first).then_some(Duration::ZERO));
            let work = work.clone();
            begin_run(&inner, move |ctx| work(value, ctx), delay);
        },
        true,
    );
    *inner.effect.borrow_mut() = Some(effect);
    TaskHandle { inner }
}

#[cfg(test)]
impl<T> TaskHandle<T> {
    /// As if its work had come to [`TaskCtx::commit`].
    pub(crate) fn committed(&self) {
        assert!(self.inner.stage.borrow().go(COMMITTED));
    }
}
