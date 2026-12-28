//! Scrollbars.

use gpui::{ScrollHandle, TestAppContext, UniformListScrollHandle};
use ripplet::prelude::*;
use ripplet::testing::{click, drag, exists, mount, settle};
use ripplet::{ListHandle, Scrollable, scrollbar_x};

#[gpui::test]
fn dragging_the_thumb_scrolls_a_list_and_hides_when_all_fits(cx: &mut TestAppContext) {
    let rows = signal((0..100).collect::<Vec<i32>>());
    let picked = signal(0);
    let scroll = UniformListScrollHandle::new();
    let handle = scroll.clone();
    let cx = mount(cx, move || {
        component(move || {
            move |_, _| {
                let list = virtual_list("rows", rows, move |i, _: &i32| {
                    div().id(i).h(px(20.)).w_full().on_click(move |_, _, _| picked.update(|p| *p += 1))
                });
                div()
                    .relative()
                    .size(px(200.))
                    .child(list.track_scroll(&scroll).h_full())
                    .child(scrollbar("bar", &scroll))
            }
        })
    });
    settle(cx);
    assert!(exists(cx, "bar"), "it appears without anything else changing");
    // The thumb is 28 px long (its least), so it travels 172 px for 1800.
    drag(cx, "bar", (0.5, 0.05), (0.5, 0.05 + 0.43), 5);
    let (_, y) = handle.scrolled();
    assert!((y - 900.).abs() < 5., "{y}");
    drag(cx, "bar", (0.5, 0.5), (0.5, 9.), 3);
    assert_eq!(handle.scrolled().1, 1800., "stops at the end");
    click(cx, "bar");
    assert!((handle.scrolled().1 - 900.).abs() < 1., "a press beside the thumb goes there");
    assert_eq!(picked.get_untracked(), 0, "the row under the bar isn't clicked");
    rows.set(vec![1, 2]);
    settle(cx);
    assert!(!exists(cx, "bar"));
}

#[gpui::test]
fn bars_for_mixed_heights_and_sideways(cx: &mut TestAppContext) {
    let rows = signal((0..50).collect::<Vec<i32>>());
    let (list, aside) = (ListHandle::new(), ScrollHandle::new());
    let (list2, aside2) = (list.clone(), aside.clone());
    let cx = mount(cx, move || {
        component(move || {
            move |_, _| {
                let tall =
                    variable_list(rows, &list, |i, _: &i32| div().h(px(20. + (i % 3) as f32 * 10.)).w_full());
                let wide = div()
                    .id("wide")
                    .size_full()
                    .overflow_x_scroll()
                    .track_scroll(&aside)
                    .child(div().w(px(1000.)).h(px(10.)));
                div()
                    .child(
                        div().relative().size(px(200.)).child(tall.h_full()).child(scrollbar("tall", &list)),
                    )
                    .child(div().relative().size(px(200.)).child(wide).child(scrollbar_x("wide-bar", &aside)))
            }
        })
    });
    settle(cx);
    drag(cx, "tall", (0.5, 0.01), (0.5, 2.), 4);
    let ((_, y), (_, far)) = (list2.scrolled(), list2.farthest());
    assert!(y > 100. && y <= far, "{y} of {far}");
    drag(cx, "wide-bar", (0.05, 0.5), (3., 0.5), 4);
    assert_eq!(aside2.scrolled().0, 800.);
}
