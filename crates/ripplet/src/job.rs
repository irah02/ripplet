//! A task with a window of its own; see [`job`].

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui::prelude::*;
use gpui::{IntoElement, SharedString, div, px, relative};
use ripplet_reactive::{Root, Signal, batch, effect, signal, untrack};

use crate::component::Component;
use crate::overlay::modal;
use crate::task::{TaskCtx, TaskHandle, TaskStatus, task};
use crate::ui::{Variant, button, use_theme};

/// Why a [`Job`] has no result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobError {
    /// The user cancelled it.
    Cancelled,
    /// It failed, for this reason.
    Failed(String),
}

impl std::fmt::Display for JobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JobError::Cancelled => f.write_str("Cancelled"),
            JobError::Failed(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for JobError {}

impl From<JobError> for String {
    fn from(e: JobError) -> String {
        e.to_string()
    }
}

type Done = Box<dyn FnOnce(TaskStatus)>;

struct Run {
    label: SharedString,
    // Its signals live in `_scope`: gone with it.
    task: TaskHandle<()>,
    done: RefCell<Option<Done>>,
    _scope: Root,
}

/// Long work with its own window: what it does, how far it is, and a Cancel
/// button. Make one with [`job`]; it can be copied into closures.
#[derive(Clone, Copy)]
pub struct Job {
    run: Signal<Option<Rc<Run>>>,
    open: Signal<bool>,
    /// Cancel was pressed when it was too late.
    late: Signal<bool>,
}

/// One place for long work that the user waits for, such as an export: a
/// [`task`](crate::task) with a window that shows its progress and has a
/// Cancel button. One runs at a time. It is cancelled with the component that
/// made it.
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # fn save_page(_: usize) -> Result<(), String> { Ok(()) }
/// fn export_button() -> Component {
///     component(|| {
///         let export = job();
///         let start = move || {
///             export.run(
///                 "Exporting 40 pages",
///                 |ctx| {
///                     for page in 0..40 {
///                         if ctx.cancelled() {
///                             break;
///                         }
///                         save_page(page)?;
///                         ctx.progress(page as f32 / 40.);
///                     }
///                     Ok(40)
///                 },
///                 |result| match result {
///                     Ok(pages) => drop(toast::success(format!("Exported {pages} pages"))),
///                     Err(why) => drop(toast::error(why.to_string())),
///                 },
///             );
///         };
///         move |_, _| {
///             div()
///                 .child(ui::button("export", "Export", Variant::Primary).on_click(move |_, _, _| start()))
///                 .child(export.dialog())
///         }
///     })
/// }
/// # fn main() {}
/// ```
pub fn job() -> Job {
    let job = Job { run: signal(None), open: signal(false), late: signal(false) };
    effect(move || {
        let Some(run) = job.run.get() else { return };
        let open = job.open.get();
        let status = run.task.status();
        untrack(|| {
            if status == TaskStatus::Running {
                // Escape and a click beside the window cancel it too.
                if !open && !run.task.cancel() {
                    batch(|| {
                        job.late.set(true);
                        job.open.set(true);
                    });
                }
                return;
            }
            batch(|| {
                job.run.set_always(None);
                job.open.set(false);
            });
            // Last: it may start the next one.
            let done = run.done.borrow_mut().take();
            if let Some(done) = done {
                done(status);
            }
        });
    });
    job
}

impl Job {
    /// Does `work` in the background and gives what came of it to `done`, on
    /// the UI thread and when the window is closed. `label` is the window's
    /// title: what is being done.
    ///
    /// `work` should look at [`TaskCtx::cancelled`] every now and then, and
    /// call [`TaskCtx::commit`] before it writes its result.
    ///
    /// False, with nothing done, if another one is running.
    pub fn run<T: Send + 'static>(
        &self,
        label: impl Into<SharedString>,
        work: impl FnOnce(&TaskCtx) -> Result<T, String> + Send + 'static,
        done: impl FnOnce(Result<T, JobError>) + 'static,
    ) -> bool {
        if self.running() {
            return false;
        }
        let slot = Arc::new(Mutex::new(None));
        let (scope, task) = Root::new({
            let slot = slot.clone();
            || {
                task(move |ctx| {
                    let result = work(&ctx);
                    if ctx.cancelled() {
                        return None;
                    }
                    *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
                    Some(())
                })
            }
        });
        let done = move |status| {
            let result = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
            done(match (status, result) {
                (TaskStatus::Done, Some(result)) => result.map_err(JobError::Failed),
                (TaskStatus::Cancelled, _) => Err(JobError::Cancelled),
                _ => Err(JobError::Failed("It stopped unexpectedly".into())),
            });
        };
        let run = Run { label: label.into(), task, done: RefCell::new(Some(Box::new(done))), _scope: scope };
        untrack(|| {
            batch(|| {
                self.late.set(false);
                self.open.set(true);
                self.run.set_always(Some(Rc::new(run)));
            })
        });
        true
    }

    /// Whether one is running.
    pub fn running(&self) -> bool {
        self.run.with_untracked(|run| run.is_some())
    }

    /// How far it is, 0 to 1 (tracked); 0 if none is running.
    pub fn progress(&self) -> f32 {
        self.run.get().map_or(0., |run| run.task.progress())
    }

    /// Cancels it, as the button does. One that has begun to write its result
    /// goes on, and the window says so.
    pub fn cancel(&self) {
        if self.running() {
            self.open.set(false);
        }
    }

    /// The window. Put it in your component's render, anywhere.
    #[track_caller]
    pub fn dialog(&self) -> Component {
        let job = *self;
        let label = self.run.with(|run| run.as_ref().map(|r| r.label.clone())).unwrap_or_default();
        modal(self.open, label.clone(), move || job.body(label.clone()))
    }

    fn body(self, label: SharedString) -> impl IntoElement {
        let t = use_theme();
        let done = self.progress();
        div()
            .w(px(420.))
            .max_w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .id("job-progress")
                    .debug_selector(|| "job-progress".into())
                    .role(gpui::Role::ProgressIndicator)
                    .aria_label(label)
                    .aria_numeric_value((done * 100.).round() as f64)
                    .aria_min_numeric_value(0.)
                    .aria_max_numeric_value(100.)
                    .h(px(8.))
                    .w_full()
                    .rounded_full()
                    .bg(t.border)
                    .overflow_hidden()
                    .child(div().h_full().w(relative(done)).bg(t.accent)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(div().min_w_0().text_size(t.scaled(12.)).text_color(t.muted).child(
                        if self.late.get() {
                            "Too late to cancel: the result is being written".to_string()
                        } else {
                            format!("{:.0}%", done * 100.)
                        },
                    ))
                    .child(
                        button("job-cancel", "Cancel", Variant::Ghost).on_click(move |_, _, _| self.cancel()),
                    ),
            )
    }
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::component::component;
    use crate::testing::{exists, mount_app, settle};

    #[gpui::test]
    fn one_that_writes_its_result_goes_on_and_says_so(cx: &mut gpui::TestAppContext) {
        let slot: Rc<Cell<Option<Job>>> = Rc::default();
        let (give, got) = (slot.clone(), Rc::new(Cell::new(None)));
        let cx = mount_app(cx, move || {
            component(move || {
                let job = job();
                give.set(Some(job));
                move |_, _| div().size_full().child(job.dialog())
            })
        });
        let (job, tell) = (slot.get().unwrap(), got.clone());
        job.run("Writing", |_| Ok(5), move |result| tell.set(Some(result.unwrap())));
        job.run.with_untracked(|run| run.as_ref().unwrap().task.committed());
        // Before anything else runs, so in the middle of it.
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("job-cancel").is_some());
        assert!(!job.late.get_untracked());
        job.cancel();
        assert!(job.running() && job.open.get_untracked() && job.late.get_untracked());
        settle(cx);
        assert_eq!(got.get(), Some(5), "it was not cancelled");
        assert!(!exists(cx, "modal"));

        // The next one starts afresh.
        job.run("Again", |_| Ok(6), |_| {});
        assert!(!job.late.get_untracked());
        settle(cx);
    }
}
