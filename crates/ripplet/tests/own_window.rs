//! Shortcuts, commands and menus with several windows, or none.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{AnyWindowHandle, SystemNotificationResponse, TestAppContext, VisualTestContext};
use ripplet::command::{self, Args};
use ripplet::prelude::*;
use ripplet::testing::settle;

type Log = Rc<RefCell<Vec<String>>>;

/// A document window with a shortcut, and a command that all of them have.
fn document(name: &'static str, log: Log) -> Component {
    component(move || {
        let note = |what: &'static str| {
            let log = log.clone();
            move || log.borrow_mut().push(format!("{what} {name}"))
        };
        let plain = note("shortcut");
        shortcut("ctrl-j", move |_, _| plain());
        command::register(Command::new("doc.save", "Save").keys("ctrl-s").run(note("save")));
        if name == "first" {
            command::register(
                Command::new("app.quit", "Quit").keys("ctrl-q").in_every_window().run(note("quit")),
            );
            command::register(Command::new("first.only", "Only").keys("ctrl-o").run(note("only")));
        }
        |_, _| div().size_full()
    })
}

fn open(cx: &mut TestAppContext, name: &'static str, log: &Log) -> AnyWindowHandle {
    let log = log.clone();
    let got: Rc<RefCell<Option<AnyWindowHandle>>> = Rc::default();
    let into = got.clone();
    cx.update(|cx| {
        let opening = open_window(cx, NewWindow::new(name), move || document(name, log));
        cx.spawn(async move |_| *into.borrow_mut() = Some(opening.await.expect("opens"))).detach();
    });
    cx.run_until_parked();
    let window = got.borrow_mut().take();
    window.expect("the window is given back")
}

fn press(cx: &mut TestAppContext, window: AnyWindowHandle, keys: &str) {
    let mut cx = VisualTestContext::from_window(window, cx);
    cx.simulate_keystrokes(keys);
    settle(&mut cx);
}

#[gpui::test]
fn keys_act_in_the_window_they_were_pressed_in(cx: &mut TestAppContext) {
    cx.update(ripplet::init);
    let log = Log::default();
    let (first, second) = (open(cx, "first", &log), open(cx, "second", &log));
    assert_ne!(first.window_id(), second.window_id());
    for window in [first, second] {
        for keys in ["ctrl-j", "ctrl-s", "ctrl-q", "ctrl-o"] {
            press(cx, window, keys);
        }
    }
    let expected = [
        "shortcut first",
        "save first",
        "quit first",
        "only first",
        "shortcut second",
        "save second",
        "quit first",
    ];
    assert_eq!(*log.borrow(), expected);
}

#[gpui::test]
fn a_command_runs_in_the_window_the_user_is_in(cx: &mut TestAppContext) {
    cx.update(ripplet::init);
    let log = Log::default();
    let (first, second) = (open(cx, "first", &log), open(cx, "second", &log));
    for window in [first, second, first] {
        window.update(cx, |_, window, _| window.activate_window()).unwrap();
        cx.run_until_parked();
        command::run("doc.save", Args::new()).unwrap();
    }
    assert_eq!(*log.borrow(), ["save first", "save second", "save first"]);
}

#[gpui::test]
fn notifications_work_without_a_window(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_app_identity("dev.ripplet.Test", "Test"));
    cx.update(ripplet::init);
    let log = Log::default();
    let window = open(cx, "first", &log);
    window.update(cx, |_, window, _| window.remove_window()).unwrap();
    cx.run_until_parked();
    assert!(cx.windows().is_empty());

    let clicked = log.clone();
    notify(Notification::new("Done").tag("done").on_click(move |window, _| {
        clicked.borrow_mut().push(format!("window: {}", window.is_some()));
    }));
    cx.run_until_parked();
    cx.simulate_system_notification_response(SystemNotificationResponse {
        tag: "done".into(),
        action_id: None,
    });
    cx.run_until_parked();
    assert_eq!(*log.borrow(), ["window: false"]);
}
