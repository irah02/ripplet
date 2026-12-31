//! Saving when the app ends, however it does.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{mount_app, settle};

type Told = Rc<RefCell<Vec<String>>>;

fn app(told: Told) -> Component {
    component(move || {
        let draft = signal("half a thought".to_string());
        for name in ["first", "second"] {
            let told = told.clone();
            on_exit(move || told.borrow_mut().push(format!("{name}: {}", draft.get())));
        }
        move |_, _| div().child(draft.get())
    })
}

#[gpui::test]
fn a_closed_window_saves_once_while_its_signals_are_there(cx: &mut TestAppContext) {
    let told = Told::default();
    let window = mount_app(cx, {
        let told = told.clone();
        move || app(told.clone())
    });
    settle(window);
    assert!(told.borrow().is_empty());
    window.update(|window, _| window.remove_window());
    window.executor().run_until_parked();
    assert_eq!(*told.borrow(), ["second: half a thought", "first: half a thought"]);
    window.cx.update(|cx| cx.shutdown());
    assert_eq!(told.borrow().len(), 2, "not again");
}

#[gpui::test]
fn quitting_saves_what_an_open_window_holds(cx: &mut TestAppContext) {
    let told = Told::default();
    let window = mount_app(cx, {
        let told = told.clone();
        move || app(told.clone())
    });
    settle(window);
    window.cx.update(|cx| cx.shutdown());
    assert_eq!(*told.borrow(), ["second: half a thought", "first: half a thought"]);
}

/// The state is made in the closure given to `RippletApp::run` or `open_window`,
/// outside the component.
#[gpui::test]
fn state_made_around_the_root_component_is_still_there(cx: &mut TestAppContext) {
    let told = Told::default();
    cx.update(ripplet::init);
    cx.update(|cx| {
        let told = told.clone();
        open_window(cx, NewWindow::new("Notes"), move || {
            let draft = signal("outside".to_string());
            component(move || {
                let told = told.clone();
                on_exit(move || told.borrow_mut().push(draft.get()));
                move |_, _| div().child(draft.get())
            })
        })
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    window.update(cx, |_, window, _| window.remove_window()).unwrap();
    cx.run_until_parked();
    assert_eq!(*told.borrow(), ["outside"]);
}

#[gpui::test]
fn one_that_panics_does_not_stop_the_others(cx: &mut TestAppContext) {
    let told = Told::default();
    let window = mount_app(cx, {
        let told = told.clone();
        move || {
            let told = told.clone();
            component(move || {
                on_exit(move || told.borrow_mut().push("saved".into()));
                on_exit(|| panic!("a bug in the app"));
                |_, _| div()
            })
        }
    });
    settle(window);
    window.cx.update(|cx| cx.shutdown());
    assert_eq!(*told.borrow(), ["saved"]);
}
