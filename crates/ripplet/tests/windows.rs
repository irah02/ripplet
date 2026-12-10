//! `open_window`: more windows, sharing app state, cleaned up on close.

use std::cell::Cell;
use std::rc::Rc;

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{click, mount, settle};

#[gpui::test]
fn opens_a_second_window_that_shares_state_and_cleans_up(cx: &mut TestAppContext) {
    let mounted = Rc::new(Cell::new(0));
    let disposed = Rc::new(Cell::new(false));
    let seen = Rc::new(Cell::new(0));
    let (m, d, s) = (mounted.clone(), disposed.clone(), seen.clone());
    let visual = mount(cx, move || {
        let (m, d, s) = (m.clone(), d.clone(), s.clone());
        component(move || {
            let count = signal(7);
            let (m, d, s) = (m.clone(), d.clone(), s.clone());
            move |_, _| {
                let (m, d, s) = (m.clone(), d.clone(), s.clone());
                div().id("open").debug_selector(|| "open".into()).size(px(40.)).on_click(move |_, _, cx| {
                    let (m, d, s) = (m.clone(), d.clone(), s.clone());
                    open_window(cx, NewWindow::new("Second").size(300., 200.), move || {
                        component(move || {
                            m.set(m.get() + 1);
                            let d = d.clone();
                            on_cleanup(move || d.set(true));
                            let s = s.clone();
                            move |_, _| {
                                s.set(count.get());
                                div().child("second window")
                            }
                        })
                    });
                })
            }
        })
    });
    let first = visual.windows()[0];
    click(visual, "open");
    settle(visual);
    visual.run_until_parked();
    assert_eq!(visual.windows().len(), 2, "a second window opened");
    assert_eq!(mounted.get(), 1, "its root mounted once");
    assert_eq!(seen.get(), 7, "it reads state captured from the opener");

    let second = visual.windows().into_iter().find(|w| *w != first).unwrap();
    visual.update_window(second, |_, window, _| window.remove_window()).unwrap();
    visual.run_until_parked();
    assert_eq!(visual.windows().len(), 1);
    assert!(disposed.get(), "closing the window disposed its components");
}
