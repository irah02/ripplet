//! Headless tests for background tasks: progress, cancellation and
//! latest-wins restartable work.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{exists, mount, settle};

fn quiet_panics() {
    std::panic::set_hook(Box::new(|_| {}));
}

#[gpui::test]
fn task_reports_progress_status_and_result_in_render(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        component(|| {
            let extraction = task(|ctx: TaskCtx| {
                for i in 1..=4 {
                    if ctx.cancelled() {
                        return None;
                    }
                    ctx.progress(i as f32 / 5.0);
                }
                Some(String::from("pages"))
            });
            move |_, _| {
                let label = format!(
                    "task-{:.2}-{:?}-{}",
                    extraction.progress(),
                    extraction.status(),
                    extraction.result().unwrap_or_default()
                );
                div().size(px(10.)).debug_selector(move || label.clone())
            }
        })
    });
    assert!(exists(cx, "task-0.80-Done-pages"));
}

#[gpui::test]
fn dropping_a_task_handle_cancels_it(cx: &mut TestAppContext) {
    let cx = mount(cx, || component(|| move |_, _| div().size(px(10.))));
    let ran = Arc::new(AtomicBool::new(false));
    let ran_work = ran.clone();
    let handle = task(move |ctx: TaskCtx| {
        if ctx.cancelled() {
            return None;
        }
        ran_work.store(true, Ordering::SeqCst);
        Some(1u32)
    });
    drop(handle);
    settle(cx);
    assert!(!ran.load(Ordering::SeqCst), "dropping the handle stops the work");
}

#[gpui::test]
fn cancel_marks_the_status_and_ignores_the_result(cx: &mut TestAppContext) {
    let cx = mount(cx, || component(|| move |_, _| div().size(px(10.))));
    let handle = task(|ctx: TaskCtx| {
        if ctx.cancelled() {
            return None;
        }
        Some(5u32)
    });
    handle.cancel();
    assert_eq!(handle.status(), TaskStatus::Cancelled);
    settle(cx);
    assert_eq!(handle.status(), TaskStatus::Cancelled);
    assert_eq!(handle.result(), None);
}

#[gpui::test]
fn task_panic_marks_it_failed(cx: &mut TestAppContext) {
    quiet_panics();
    let cx = mount(cx, || component(|| move |_, _| div().size(px(10.))));
    let handle = task(|_ctx: TaskCtx| -> Option<u32> { panic!("work exploded") });
    settle(cx);
    assert_eq!(handle.status(), TaskStatus::Failed);
    assert_eq!(handle.result(), None);
}

#[gpui::test]
fn restartable_cancels_previous_runs_and_publishes_the_latest_result(cx: &mut TestAppContext) {
    let cx = mount(cx, || component(|| move |_, _| div().size(px(10.))));
    let source = signal(1u32);
    let runs = Arc::new(Mutex::new(Vec::new()));
    let runs_work = runs.clone();
    let handle = restartable(source, move |value, ctx: TaskCtx| {
        if ctx.cancelled() {
            return None;
        }
        runs_work.lock().unwrap().push(value);
        Some(value * 10)
    });
    source.set(2);
    source.set(3);
    settle(cx);
    assert_eq!(handle.status(), TaskStatus::Done);
    assert_eq!(handle.result(), Some(30));
    assert_eq!(*runs.lock().unwrap(), vec![3], "only the newest source ran");
}

#[gpui::test]
fn restartable_debounce_waits_for_a_quiet_period(cx: &mut TestAppContext) {
    let cx = mount(cx, || component(|| move |_, _| div().size(px(10.))));
    let source = signal(1u32);
    let runs = Arc::new(Mutex::new(Vec::new()));
    let runs_work = runs.clone();
    let handle = restartable(
        move || source.get(),
        move |value, ctx: TaskCtx| {
            if ctx.cancelled() {
                return None;
            }
            runs_work.lock().unwrap().push(value);
            Some(value)
        },
    )
    .debounce(Duration::from_millis(100));

    source.set(2);
    settle(cx);
    cx.executor().advance_clock(Duration::from_millis(50));
    settle(cx);
    assert!(runs.lock().unwrap().is_empty(), "debounce has not elapsed");
    assert_eq!(handle.status(), TaskStatus::Running);

    source.set(3);
    settle(cx);
    cx.executor().advance_clock(Duration::from_millis(50));
    settle(cx);
    assert!(runs.lock().unwrap().is_empty(), "a change restarts the timer");

    cx.executor().advance_clock(Duration::from_millis(60));
    settle(cx);
    assert_eq!(handle.status(), TaskStatus::Done);
    assert_eq!(handle.result(), Some(3));
    assert_eq!(*runs.lock().unwrap(), vec![3]);
}
