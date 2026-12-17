//! Debounced and throttled reactive values.
//!
//! Both functions take a reactive source (a signal, memo or closure that
//! reads signals) and a duration, and return a read-only signal that lags
//! behind the source. Timers run on GPUI's executor through [`crate::sleep`]
//! and are cancelled when the owning scope is disposed, so an unmounted
//! component cannot wake up later and update a dead signal.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use ripplet_reactive::{ReadSignal, Signal, signal, untrack, watch};

use crate::scheduler::{sleep, spawn_local};
use crate::task::TaskSource;

/// A read-only signal that follows `source` after it has been quiet for
/// `duration`.
///
/// The initial value is read from `source` right away. Every later change
/// restarts the timer, and when it fires the latest value is published.
/// `Duration::ZERO` publishes changes immediately. `source` can be a
/// [`Signal`], [`ReadSignal`](ripplet_reactive::ReadSignal),
/// [`Memo`](ripplet_reactive::Memo), or a closure that reads signals.
///
/// Use it for search-as-you-type: filter or fetch after typing pauses instead
/// of on every keystroke. The timer is cancelled when the owning scope is
/// disposed.
///
/// ```no_run
/// # use std::time::Duration;
/// # use ripplet::prelude::*;
/// # fn main() {
/// let query = signal(String::new());
/// let search = debounced(query, Duration::from_millis(200));
/// // Read `search.get()` in render, or pass it to `resource`/`restartable`.
/// # }
/// ```
#[track_caller]
pub fn debounced<T: Clone + PartialEq + 'static>(
    source: impl TaskSource<T> + 'static,
    duration: Duration,
) -> ReadSignal<T> {
    let initial = untrack(|| source.read());
    let output = signal(initial);
    let pending: Rc<RefCell<Option<gpui::Task<()>>>> = Rc::default();
    let timers = pending.clone();
    let _ = watch(
        move || source.read(),
        move |value, _| {
            let value = value.clone();
            if duration.is_zero() {
                output.set_if_changed(value);
                return;
            }
            let task = spawn_local(async move {
                sleep(duration).await;
                output.set_if_changed(value);
            });
            // Replacing the task cancels the previous wait: the source has to
            // stay quiet for the full duration.
            *timers.borrow_mut() = Some(task);
        },
        false,
    );
    output.read_only()
}

struct ThrottleState<T> {
    output: Signal<T>,
    latest: T,
    /// A source change arrived since the last published value.
    pending: bool,
    /// A cooldown interval is running; changes wait for its end.
    cooling: bool,
    /// The active cooldown timer (or the last completed one, until replaced).
    timer: Option<gpui::Task<()>>,
}

/// A read-only signal that follows `source` at most once per `duration`,
/// always delivering the latest value at the end of a burst.
///
/// The first change after a quiet period is published immediately. Changes
/// that arrive during the next `duration` are held, and the latest one is
/// published when the interval ends; that trailing update starts a new
/// interval, so values are never published closer together than `duration`.
/// `Duration::ZERO` publishes changes immediately. `source` can be a
/// [`Signal`], [`ReadSignal`](ripplet_reactive::ReadSignal),
/// [`Memo`](ripplet_reactive::Memo), or a closure that reads signals.
///
/// Use it for live histograms or charts fed by a stream of updates: redraw at
/// a bounded rate instead of once per sample, while still showing the newest
/// value when the burst stops. The timer is cancelled when the owning scope is
/// disposed.
///
/// ```no_run
/// # use std::time::Duration;
/// # use ripplet::prelude::*;
/// # fn main() {
/// let samples = signal(Vec::<f32>::new());
/// let plotted = throttled(samples, Duration::from_millis(100));
/// // Read `plotted.get()` in render; it updates at most ten times a second.
/// # }
/// ```
#[track_caller]
pub fn throttled<T: Clone + PartialEq + 'static>(
    source: impl TaskSource<T> + 'static,
    duration: Duration,
) -> ReadSignal<T> {
    let initial = untrack(|| source.read());
    let output = signal(initial.clone());
    let state = Rc::new(RefCell::new(ThrottleState {
        output,
        latest: initial,
        pending: false,
        cooling: false,
        timer: None,
    }));
    let watch_state = state.clone();
    let _ = watch(
        move || source.read(),
        move |value, _| {
            let value = value.clone();
            let mut publish = None;
            {
                let mut state = watch_state.borrow_mut();
                state.latest = value.clone();
                if duration.is_zero() {
                    state.pending = false;
                    publish = Some(value);
                } else if state.cooling {
                    state.pending = true;
                } else {
                    state.cooling = true;
                    state.pending = false;
                    let weak = Rc::downgrade(&watch_state);
                    state.timer = Some(spawn_local(cooldown(weak, duration)));
                    publish = Some(value);
                }
            }
            if let Some(value) = publish {
                output.set_if_changed(value);
            }
        },
        false,
    );
    output.read_only()
}

/// Sleeps for `duration` per cooldown window. A trailing publication keeps the
/// loop going so the next value cannot be published too soon; once a window
/// ends without a publication the timer stops.
async fn cooldown<T: Clone + PartialEq + 'static>(weak: Weak<RefCell<ThrottleState<T>>>, duration: Duration) {
    loop {
        sleep(duration).await;
        let Some(state) = weak.upgrade() else { return };
        let publish = {
            let mut state = state.borrow_mut();
            if !state.cooling {
                return;
            }
            if !state.pending {
                state.cooling = false;
                return;
            }
            state.pending = false;
            let changed = state.output.with_untracked(|current| *current != state.latest);
            if !changed {
                state.cooling = false;
                return;
            }
            state.latest.clone()
        };
        let output = state.borrow().output;
        output.set_if_changed(publish);
    }
}
