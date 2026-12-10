//! `feed`: variable-height virtualized lists.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{ScrollDelta, ScrollEvent, TestAppContext, point};
use ripplet::prelude::*;
use ripplet::testing::{exists, mount, settle};

#[derive(Clone, PartialEq)]
struct Msg {
    id: u32,
    lines: u32,
}

fn bubble(m: &Msg) -> impl IntoElement + use<> {
    let id = m.id;
    // Heights differ per row: 20px per line.
    div().h(px(20. * m.lines as f32)).debug_selector(move || format!("m{id}")).child(format!("message {id}"))
}

fn msgs(range: std::ops::Range<u32>) -> Vec<Msg> {
    range.map(|id| Msg { id, lines: 1 + id % 4 }).collect()
}

type Handle<T> = Rc<Cell<Option<T>>>;

#[gpui::test]
fn renders_variable_rows_and_only_visible_ones(cx: &mut TestAppContext) {
    let built = Rc::new(Cell::new(0usize));
    let b = built.clone();
    let cx = mount(cx, move || {
        component(move || {
            let items = signal(msgs(0..10_000));
            let b = b.clone();
            let log = feed(
                move || items.get(),
                |m| m.id,
                move |m: &Msg| {
                    b.set(b.get() + 1);
                    bubble(m)
                },
            );
            move |_, _| div().size(px(400.)).child(log.render().size_full())
        })
    });
    assert!(exists(cx, "m0"));
    assert!(!exists(cx, "m500"));
    assert!(built.get() < 300, "built {} rows", built.get());
}

#[gpui::test]
fn bottom_aligned_feed_follows_new_messages(cx: &mut TestAppContext) {
    let handle: Handle<Signal<Vec<Msg>>> = Rc::default();
    let h = handle.clone();
    let cx = mount(cx, move || {
        component(move || {
            let items = signal(msgs(0..200));
            h.set(Some(items));
            let log = feed(move || items.get(), |m| m.id, bubble).align_bottom().follow_tail();
            move |_, _| div().size(px(400.)).child(log.render().size_full())
        })
    });
    assert!(exists(cx, "m199"), "opens at the newest message");
    assert!(!exists(cx, "m0"));

    let items = handle.get().unwrap();
    items.update(|v| v.push(Msg { id: 200, lines: 3 }));
    assert!(exists(cx, "m200"), "follows the new message");

    // Edit an item in place: re-measured, still shown.
    items.update(|v| v.last_mut().unwrap().lines = 1);
    assert!(exists(cx, "m200"));
}

#[gpui::test]
fn prepending_keeps_position_and_reach_start_loads_more(cx: &mut TestAppContext) {
    let handle: Handle<Signal<Vec<Msg>>> = Rc::default();
    let loads = Rc::new(Cell::new(0u32));
    let (h, l) = (handle.clone(), loads.clone());
    let cx = mount(cx, move || {
        component(move || {
            let items = signal(msgs(100..140));
            h.set(Some(items));
            let l = l.clone();
            let log = feed(move || items.get(), |m| m.id, bubble).align_bottom().on_reach_start(move || {
                l.set(l.get() + 1);
                let first = items.with_untracked(|v| v[0].id);
                items.update(|v| {
                    let older = msgs(first.saturating_sub(20)..first);
                    v.splice(0..0, older);
                });
            });
            move |_, _| div().size(px(400.)).child(log.render().size_full())
        })
    });
    assert!(exists(cx, "m139"));

    // Scroll up to the top in big wheel steps.
    for _ in 0..40 {
        cx.simulate_event(ScrollEvent {
            position: point(px(200.), px(200.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(400.))),
            ..Default::default()
        });
        settle(cx);
        if loads.get() > 0 {
            break;
        }
    }
    assert_eq!(loads.get(), 1, "reaching the start loads one page");
    assert_eq!(handle.get().unwrap().with_untracked(|v| v.len()), 60);
    assert!(!exists(cx, "m80"), "the prepended page appears above, not in place of the view");
}
