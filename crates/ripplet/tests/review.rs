//! Regressions found in a full review of the crate.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{Modifiers, MouseButton, MouseMoveEvent, ScrollDelta, ScrollEvent, TestAppContext, point};
use ripplet::prelude::*;
use ripplet::testing::{click, exists, mount, press, settle};

type Slot<T> = Rc<Cell<Option<T>>>;

#[gpui::test]
fn showing_a_number_field_does_not_round_its_value(cx: &mut TestAppContext) {
    let slot: Slot<Signal<f32>> = Rc::default();
    let s = slot.clone();
    let cx = mount(cx, move || {
        component(move || {
            let v = signal(0.75f32);
            s.set(Some(v));
            move |_, _| div().size_full().child(number_field("n", v).label("N"))
        })
    });
    let v = slot.get().unwrap();
    assert_eq!(v.get_untracked(), 0.75, "shown with 0 decimals, stored in full");

    // Alt scrubs a tenth of a step per pixel.
    v.set(5.);
    settle(cx);
    let at = cx.debug_bounds("n-scrub").unwrap().center();
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    for i in 1..=3 {
        cx.simulate_event(MouseMoveEvent {
            position: at + point(px(i as f32), px(0.)),
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers { alt: true, ..Modifiers::none() },
        });
    }
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert!((v.get_untracked() - 5.3).abs() < 1e-4, "got {}", v.get_untracked());
}

#[gpui::test]
fn inspecting_a_number_does_not_change_it(cx: &mut TestAppContext) {
    #[derive(Store, Inspect, Clone, PartialEq)]
    struct Precise {
        ratio: f64,
        id: i64,
    }
    let slot: Rc<RefCell<Option<PreciseStore>>> = Rc::default();
    let s = slot.clone();
    let _cx = mount(cx, move || {
        component(move || {
            let store = field_store(Precise { ratio: 0.1, id: 16_777_217 });
            *s.borrow_mut() = Some(store);
            move |_, _| ripplet::inspector::inspector("p", store)
        })
    });
    let store = slot.borrow().unwrap();
    assert_eq!(store.ratio.get_untracked(), 0.1);
    assert_eq!(store.id.get_untracked(), 16_777_217);
}

#[test]
fn hex_colours_reject_text_that_is_not_hex() {
    for bad in ["aéabc", "+f+f+f", "é1", "日本"] {
        assert!(ripplet::widgets::parse_hex(bad).is_none(), "{bad}");
    }
}

#[test]
fn resetting_a_form_hides_errors_of_edited_fields() {
    let (_root, (form, name)) = ripplet::reactive::Root::new(|| {
        let form = form();
        (form, form.field(signal("Ada".to_string()), [rules::required("Required")]))
    });
    form.submit(|| {});
    name.value.set(String::new());
    assert!(name.error().is_some());
    form.reset();
    assert_eq!(name.error(), None);
}

#[gpui::test]
fn the_wheel_scrolls_a_text_area_away_from_its_cursor(cx: &mut TestAppContext) {
    let slot: Slot<Signal<String>> = Rc::default();
    let s = slot.clone();
    let cx = mount(cx, move || {
        component(move || {
            // The cursor starts at the end, so the field starts scrolled down.
            let text = signal((0..40).map(|i| format!("line {i}\n")).collect::<String>());
            s.set(Some(text));
            move |_, _| {
                div()
                    .w(px(300.))
                    .debug_selector(|| "area".into())
                    .child(text_area(text).rows(3, 3).autofocus())
            }
        })
    });
    let area = cx.debug_bounds("area").unwrap();
    // The wrapper fills the window's height; aim at the field at its top.
    let field = area.origin + point(px(100.), px(40.));
    cx.simulate_mouse_move(field, None, Modifiers::none());
    cx.simulate_event(ScrollEvent {
        position: field,
        delta: ScrollDelta::Pixels(point(px(0.), px(5000.))),
        ..Default::default()
    });
    settle(cx);
    // Clicking the first visible line and typing shows where the view is.
    cx.simulate_click(area.origin + point(px(14.), px(14.)), Modifiers::none());
    ripplet::testing::type_text(cx, "X");
    let text = slot.get().unwrap().get_untracked();
    let line = text.lines().position(|l| l.contains('X'));
    assert_eq!(line, Some(0), "the click landed on the first line");
}

#[gpui::test]
fn window_size_is_the_components_own_window(cx: &mut TestAppContext) {
    let sizes: Rc<RefCell<Vec<(f32, f32)>>> = Rc::new(RefCell::new(vec![(0., 0.); 2]));
    let renders = Rc::new(Cell::new(0));
    cx.update(ripplet::init);
    for (i, width) in [300f32, 500.].into_iter().enumerate() {
        let (sizes, renders) = (sizes.clone(), renders.clone());
        cx.update(|cx| {
            open_window(cx, NewWindow::new("w").size(width, 200.), move || {
                component(move || {
                    move |_, _| {
                        renders.set(renders.get() + 1);
                        assert!(renders.get() < 100, "the windows re-render each other forever");
                        sizes.borrow_mut()[i] = window_size();
                        div()
                    }
                })
            })
        });
    }
    cx.run_until_parked();
    let sizes = sizes.borrow();
    assert_ne!(sizes[0], (0., 0.));
    assert_ne!(sizes[0].0, sizes[1].0, "each window reports its own width: {sizes:?}");
}

#[gpui::test]
fn listen_does_not_poll_a_finished_stream(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        component(|| {
            let seen = signal(0);
            // `unfold` panics when polled again after its end.
            let stream = futures::stream::unfold(0, |n| async move { (n < 3).then_some((n, n + 1)) });
            listen(stream, move |_| seen.update(|s| *s += 1));
            move |_, _| {
                let label = format!("seen-{}", seen.get());
                div().size(px(10.)).debug_selector(move || label.clone())
            }
        })
    });
    assert!(exists(cx, "seen-3"));
}

#[gpui::test]
fn arrow_keys_redraw_the_menu_highlight(cx: &mut TestAppContext) {
    let built = Rc::new(Cell::new(0));
    let b = built.clone();
    let cx = mount(cx, move || {
        component(move || {
            let open = signal(false);
            let b = b.clone();
            move |_, _| {
                let b = b.clone();
                let trigger = div()
                    .id("t")
                    .debug_selector(|| "t".into())
                    .size(px(30.))
                    .on_click(move |_, _, _| open.set(true));
                menu("m", open, trigger, move || {
                    b.set(b.get() + 1);
                    vec![MenuItem::new("One", || {}), MenuItem::new("Two", || {})]
                })
            }
        })
    });
    click(cx, "t");
    let before = built.get();
    press(cx, "down");
    // Once to find the next item, and again to draw it highlighted.
    assert!(built.get() >= before + 2, "the open menu was not redrawn");
}

#[gpui::test]
fn right_on_an_open_folder_without_children_stays_there(cx: &mut TestAppContext) {
    let slot: Slot<Signal<Option<u32>>> = Rc::default();
    let s = slot.clone();
    let cx = mount(cx, move || {
        component(move || {
            let selected = signal(None::<u32>);
            let expanded = signal(std::collections::HashSet::from([1u32]));
            s.set(Some(selected));
            move |_, _| {
                let items = || vec![TreeItem::new(1, "loading").expandable(), TreeItem::new(2, "next")];
                div().size(px(300.)).child(tree_view("tree", items, selected, expanded))
            }
        })
    });
    let selected = slot.get().unwrap();
    click(cx, "tree");
    press(cx, "home right");
    assert_eq!(selected.get_untracked(), Some(1), "its sibling is not its child");
}
