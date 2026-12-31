//! Headless tests for background tasks: progress, cancellation and
//! latest-wins latest_task work.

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
            let extraction = cancellable_task(|ctx: TaskCtx| {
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
    let handle = cancellable_task(move |ctx: TaskCtx| {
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
    let handle = cancellable_task(|ctx: TaskCtx| {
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
    let handle = cancellable_task(|_ctx: TaskCtx| -> Option<u32> { panic!("work exploded") });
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
    let handle = latest_task(source, move |value, ctx: TaskCtx| {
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
    let handle = latest_task(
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

#[gpui::test]
fn progress_reported_in_a_tight_loop_reaches_the_ui_coalesced(cx: &mut TestAppContext) {
    use std::sync::atomic::AtomicUsize;
    static SETS: AtomicUsize = AtomicUsize::new(0);
    static DONE: AtomicBool = AtomicBool::new(false);
    let cx = mount(cx, || {
        component(|| {
            let work = std::rc::Rc::new(cancellable_task(|ctx: TaskCtx| {
                for i in 0..=200_000u32 {
                    ctx.progress(i as f32 / 200_000.0);
                }
                Some(())
            }));
            let (a, b) = (work.clone(), work.clone());
            let progress = move || a.progress();
            let status = move || b.status();
            let counter = watch(
                progress.clone(),
                |_, _| {
                    SETS.fetch_add(1, Ordering::Relaxed);
                },
                false,
            );
            move |_, _| {
                let _keep = (&work, &counter);
                if status() == TaskStatus::Done && progress() == 1.0 {
                    DONE.store(true, Ordering::Relaxed);
                }
                div().child("work")
            }
        })
    });
    for _ in 0..50 {
        settle(cx);
        if DONE.load(Ordering::Relaxed) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(DONE.load(Ordering::Relaxed), "task finished with progress 1");
    let sets = SETS.load(Ordering::Relaxed);
    assert!(sets < 2_000, "200k progress reports set the signal {sets} times");
}

#[gpui::test]
fn the_first_run_is_debounced_too(cx: &mut TestAppContext) {
    let cx = mount(cx, || component(|| move |_, _| div().size(px(10.))));
    let (runs, source) = (Arc::new(Mutex::new(0)), signal(1u32));
    let count = runs.clone();
    let handle = latest_task(source, move |value, _| {
        *count.lock().unwrap() += 1;
        Some(value)
    })
    .debounce(Duration::from_millis(100));
    settle(cx);
    assert_eq!(*runs.lock().unwrap(), 0);
    cx.executor().advance_clock(Duration::from_millis(110));
    settle(cx);
    assert_eq!((*runs.lock().unwrap(), handle.result()), (1, Some(1)));
}

#[gpui::test]
fn a_task_stops_with_its_scope_even_if_the_handle_stays(cx: &mut TestAppContext) {
    let cx = mount(cx, || component(|| move |_, _| div().size(px(10.))));
    let ran = Arc::new(AtomicBool::new(false));
    let ran_work = ran.clone();
    let (root, _handle) = ripplet::reactive::Root::new(|| {
        cancellable_task(move |ctx: TaskCtx| {
            ran_work.store(!ctx.cancelled(), Ordering::SeqCst);
            Some(1u32)
        })
    });
    drop(root);
    settle(cx);
    assert!(!ran.load(Ordering::SeqCst));
}
