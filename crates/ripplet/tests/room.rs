//! `measure`, `share_space`, `reduced_motion` and the slider's track.

use std::cell::Cell;
use std::rc::Rc;

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{mount, settle};

#[gpui::test]
fn a_measured_element_follows_its_own_width(cx: &mut TestAppContext) {
    let seen: Rc<Cell<(f32, u32)>> = Rc::default();
    let inside = seen.clone();
    let side: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let side2 = side.clone();
    let cx = mount(cx, move || {
        let seen = inside.clone();
        let side = side2.clone();
        component(move || {
            let panel = signal(100f32);
            side.set(Some(panel));
            let seen = seen.clone();
            move |_, _| {
                let seen = seen.clone();
                let main = component(move || {
                    let room = measure();
                    let seen = seen.clone();
                    move |_, _| {
                        seen.set((room.width(), seen.get().1 + 1));
                        div().relative().size_full().child(room.probe())
                    }
                });
                div()
                    .size_full()
                    .flex()
                    .child(div().flex_none().w(px(panel.get())))
                    .child(div().flex_1().min_w_0().child(main))
            }
        })
    });
    cx.simulate_resize(gpui::size(px(800.), px(600.)));
    settle(cx);
    settle(cx);
    assert_eq!(seen.get().0, 700.);
    side.get().unwrap().set(300.);
    settle(cx);
    settle(cx);
    assert_eq!(seen.get().0, 500.);
    let renders = seen.get().1;
    settle(cx);
    assert_eq!(seen.get().1, renders, "it settles");
}

#[gpui::test]
fn shared_panes_give_way_and_come_back(cx: &mut TestAppContext) {
    cx.update(ripplet::init);
    let (_root, (left, right, room, open)) = ripplet::Root::new(|| {
        let (left, right) = (signal(240f32), signal(420f32));
        let (room, open) = (signal(776f32), signal(true));
        let space = share_space(
            move || room.get(),
            vec![
                SharedPane::new(left, 160., 480.),
                SharedPane::new(right, 300., 1200.).open_when(move || open.get()),
            ],
        );
        assert_eq!((space.most(0), space.most(1)), (476., 616.));
        (left, right, room, open)
    });
    let now = || (left.get_untracked(), right.get_untracked());
    assert_eq!(now(), (240., 420.));
    right.set(600.);
    assert_eq!(now(), (176., 600.));
    right.set(420.);
    assert_eq!(now(), (240., 420.), "what gave way comes back");
    left.set(470.);
    assert_eq!(now(), (470., 306.));
    // A smaller window, and one with more room again.
    room.set(500.);
    assert_eq!(now(), (200., 300.));
    room.set(1000.);
    assert_eq!(now(), (470., 420.));
    open.set(false);
    left.set(480.);
    assert_eq!(now(), (480., 420.));
}

#[gpui::test]
fn an_app_can_ask_for_less_motion_itself(cx: &mut TestAppContext) {
    cx.update(ripplet::init);
    assert!(!ripplet::reduced_motion());
    cx.update(|cx| {
        ripplet::set_reduced_motion(cx, true);
        assert!(cx.reduce_motion(), "GPUI's own animations stand still as well");
    });
    assert!(ripplet::reduced_motion());
    cx.update(|cx| ripplet::set_reduced_motion(cx, false));
}

#[gpui::test]
fn a_sliders_ends_are_where_its_knob_stops(cx: &mut TestAppContext) {
    let value: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let out = value.clone();
    let cx = mount(cx, move || {
        let out = out.clone();
        component(move || {
            let v = signal(0.5f32);
            out.set(Some(v));
            move |_, _| div().w(px(114.)).child(slider("s", v, 0.0..=1.0))
        })
    });
    let v = value.get().unwrap();
    let at = cx.debug_bounds("s").unwrap();
    let mut press = |x: f32| {
        cx.simulate_click(gpui::point(at.left() + px(x), at.center().y), gpui::Modifiers::default());
        settle(cx);
        v.get_untracked()
    };
    assert_eq!(press(7.), 0.);
    assert_eq!(press(57.), 0.5);
    assert_eq!(press(107.), 1.);
    assert_eq!(press(113.), 1.);
}
