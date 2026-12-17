//! Headless tests for `debounced` and `throttled` signals: quiet periods,
//! leading/trailing throttle windows, zero durations and timer cleanup.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gpui::{TestAppContext, VisualTestContext};
use ripplet::prelude::*;
use ripplet::testing::{exists, mount, settle};

fn advance(cx: &mut VisualTestContext, millis: u64) {
    cx.executor().advance_clock(Duration::from_millis(millis));
    settle(cx);
}

#[gpui::test]
fn debounced_updates_only_after_the_source_has_been_quiet(cx: &mut TestAppContext) {
    let handle: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let h = handle.clone();
    let cx = mount(cx, move || {
        component(move || {
            let source = signal(1u32);
            h.set(Some(source));
            let value = debounced(source, Duration::from_millis(100));
            move |_, _| {
                let label = format!("debounced-{}", value.get());
                div().size(px(10.)).debug_selector(move || label.clone())
            }
        })
    });
    assert!(exists(cx, "debounced-1"), "starts with the source's current value");
    let source = handle.get().unwrap();

    source.set(2);
    settle(cx);
    assert!(exists(cx, "debounced-1"), "does not publish on change");
    advance(cx, 50);
    assert!(exists(cx, "debounced-1"), "still inside the quiet period");

    source.set(3);
    settle(cx);
    advance(cx, 50);
    assert!(exists(cx, "debounced-1"), "a change restarts the timer");

    advance(cx, 60);
    assert!(exists(cx, "debounced-3"), "publishes the latest value after the quiet period");
}

#[gpui::test]
fn debounced_accepts_a_memo_and_zero_duration_updates_immediately(cx: &mut TestAppContext) {
    let handle: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let h = handle.clone();
    let cx = mount(cx, move || {
        component(move || {
            let source = signal(2u32);
            h.set(Some(source));
            let doubled = derived(move || source.get() * 2);
            let value = debounced(doubled, Duration::ZERO);
            move |_, _| {
                let label = format!("doubled-{}", value.get());
                div().size(px(10.)).debug_selector(move || label.clone())
            }
        })
    });
    assert!(exists(cx, "doubled-4"));
    let source = handle.get().unwrap();
    source.set(3);
    settle(cx);
    assert!(exists(cx, "doubled-6"), "zero duration publishes on change");
}

#[gpui::test]
fn throttled_publishes_leading_and_trailing_values_at_most_once_per_interval(cx: &mut TestAppContext) {
    let handle: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let h = handle.clone();
    let cx = mount(cx, move || {
        component(move || {
            let source = signal(0u32);
            h.set(Some(source));
            let value = throttled(move || source.get(), Duration::from_millis(100));
            move |_, _| {
                let label = format!("throttled-{}", value.get());
                div().size(px(10.)).debug_selector(move || label.clone())
            }
        })
    });
    assert!(exists(cx, "throttled-0"));
    let source = handle.get().unwrap();

    source.set(1);
    settle(cx);
    assert!(exists(cx, "throttled-1"), "the first change is published immediately");
    advance(cx, 30);
    source.set(2);
    settle(cx);
    source.set(3);
    settle(cx);
    assert!(exists(cx, "throttled-1"), "changes inside the interval are held");
    advance(cx, 60);
    assert!(exists(cx, "throttled-1"), "the interval has not ended yet");
    advance(cx, 20);
    assert!(exists(cx, "throttled-3"), "the latest value is delivered at the end");

    source.set(4);
    settle(cx);
    assert!(exists(cx, "throttled-3"), "the trailing update starts a new interval");
    advance(cx, 50);
    assert!(exists(cx, "throttled-3"));
    advance(cx, 50);
    assert!(exists(cx, "throttled-4"), "the latest value is delivered at the next end");

    advance(cx, 100);
    assert!(exists(cx, "throttled-4"), "no further update once the burst is over");
}

#[gpui::test]
fn throttled_zero_duration_publishes_every_change(cx: &mut TestAppContext) {
    let handle: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let h = handle.clone();
    let cx = mount(cx, move || {
        component(move || {
            let source = signal(0u32);
            h.set(Some(source));
            let value = throttled(source, Duration::ZERO);
            move |_, _| {
                let label = format!("zero-{}", value.get());
                div().size(px(10.)).debug_selector(move || label.clone())
            }
        })
    });
    let source = handle.get().unwrap();
    source.set(1);
    settle(cx);
    assert!(exists(cx, "zero-1"));
    source.set(2);
    settle(cx);
    assert!(exists(cx, "zero-2"));
}

#[derive(Clone)]
struct Tracked {
    id: u32,
    _marker: Rc<()>,
}

impl PartialEq for Tracked {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

type Sources = Rc<Cell<Option<(Signal<Tracked>, Signal<Tracked>)>>>;

#[gpui::test]
fn disposing_the_owner_cancels_timers_and_frees_their_nodes(cx: &mut TestAppContext) {
    let show_handle: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let sources: Sources = Rc::default();
    let marker_handle: Rc<RefCell<Option<Rc<()>>>> = Rc::default();
    let show_for_mount = show_handle.clone();
    let sources_for_mount = sources.clone();
    let marker_for_mount = marker_handle.clone();
    let cx = mount(cx, move || {
        component(move || {
            let show = signal(false);
            show_for_mount.set(Some(show));
            let sources = sources_for_mount.clone();
            let marker_handle = marker_for_mount.clone();
            move |_, _| {
                let child = show.get().then(|| {
                    let sources = sources.clone();
                    let marker_handle = marker_handle.clone();
                    component(move || {
                        let marker = Rc::new(());
                        *marker_handle.borrow_mut() = Some(marker.clone());
                        let a = signal(Tracked { id: 0, _marker: marker.clone() });
                        let b = signal(Tracked { id: 1, _marker: marker });
                        let da = debounced(a, Duration::from_millis(100));
                        let th = throttled(b, Duration::from_millis(100));
                        sources.set(Some((a, b)));
                        move |_, _| {
                            let label = format!("child-{}-{}", da.get().id, th.get().id);
                            div().size(px(10.)).debug_selector(move || label.clone())
                        }
                    })
                });
                div().size_full().children(child)
            }
        })
    });

    let baseline = ripplet::reactive::node_stats();
    let show = show_handle.get().unwrap();
    show.set(true);
    settle(cx);
    assert!(exists(cx, "child-0-1"));

    let (a, b) = sources.get().unwrap();
    let marker = marker_handle.borrow().clone().unwrap();
    a.set(Tracked { id: 2, _marker: marker.clone() });
    b.set(Tracked { id: 3, _marker: marker });
    settle(cx);
    assert!(exists(cx, "child-0-3"), "the throttle led while the debounce waits");

    show.set(false);
    settle(cx);
    let after = ripplet::reactive::node_stats();
    assert_eq!(
        (after.scopes, after.signals, after.memos, after.effects),
        (baseline.scopes, baseline.signals, baseline.memos, baseline.effects),
        "timed signals left no nodes behind"
    );
    assert_eq!(
        marker_handle.borrow().as_ref().map(Rc::strong_count),
        Some(1),
        "the timers and their state were dropped with the owner"
    );

    // Advancing past the delays must not wake anything for the dead scope.
    advance(cx, 200);
    assert!(!exists(cx, "child-0-3"));
    assert_eq!(
        marker_handle.borrow().as_ref().map(Rc::strong_count),
        Some(1),
        "a stale timer did not keep the value alive"
    );
}
