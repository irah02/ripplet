//! The flight recorder: what it keeps, and replaying it.

use gpui::TestAppContext;
use ripplet::flight_recorder::{self, Recording};
use ripplet::prelude::*;
use ripplet::testing::{click, mount, replay, settle, type_text};

/// A small shop. `broken` makes discounts wrong; `fragile` makes an empty
/// checkout panic.
fn shop(broken: bool, fragile: bool) -> Component {
    component(move || {
        let cart = signal(Vec::<String>::new());
        let price = signal(0u32);
        let note = signal(String::new());
        flight_recorder::track("cart", cart);
        flight_recorder::track("price", price);
        flight_recorder::track("note", note);
        effect(move || price.set(cart.with(|c| c.len() as u32 * if broken { 9 } else { 10 })));
        command::register(Command::new("cart.add", "Add").param(Param::string("what", "Item")).run_with(
            move |args| {
                cart.update(|c| c.push(args.get("what").unwrap()));
                Ok(command::Value::Null)
            },
        ));
        command::register(Command::new("cart.checkout", "Check out").run_with(move |_| {
            if cart.with(|c| c.is_empty()) {
                assert!(!fragile, "nothing to pay");
                return Err("the cart is empty".into());
            }
            cart.set(vec![]);
            Ok(command::Value::Null)
        }));
        move |_, _| {
            div()
                .child(div().debug_selector(|| "note".into()).w(px(200.)).child(text_input(note)))
                .child(format!("{}", price.get()))
        }
    })
}

fn add(what: &str) {
    command::run("cart.add", Args::new().with("what", what)).unwrap();
}

/// A session in which the cart starts with tea.
fn session(cx: &mut TestAppContext) -> Recording {
    let cx = mount(cx, || shop(false, false));
    add("tea");
    settle(cx);
    flight_recorder::start();
    click(cx, "note");
    type_text(cx, "hi");
    add("milk");
    settle(cx);
    command::run("cart.checkout", Args::new()).unwrap();
    assert!(command::run("cart.checkout", Args::new()).is_err());
    settle(cx);
    let recording = flight_recorder::recording();
    flight_recorder::stop();
    recording
}

#[gpui::test]
fn it_keeps_commands_and_changes_with_their_source(cx: &mut TestAppContext) {
    let recording = session(cx);
    assert_eq!(recording.before["cart"], serde_json::json!(["tea"]));
    assert_eq!(recording.before["price"], 10);
    let events = &recording.events;
    assert_eq!(events.len(), 5, "{recording}");
    assert_eq!((events[1].command.as_ref(), &events[1].changes[0].value), (None, &"hi".into()));
    let added = &events[2];
    assert_eq!((added.command.as_deref(), added.ok), (Some("cart.add"), Some(true)));
    let names: Vec<_> = added.changes.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["cart", "price"], "also what the change led to");
    assert!(added.changes[0].at.as_ref().unwrap().contains("recorder.rs:"), "{added}");
    assert_eq!(events[4].ok, Some(false));
    let printed = recording.to_string();
    assert!(printed.contains("command cart.add {\"what\":\"milk\"}"), "{printed}");
    assert!(printed.contains("price = 20"), "{printed}");
}

#[gpui::test]
fn it_replays_and_finds_the_step_that_differs(cx: &mut TestAppContext) {
    let recording = session(cx);
    let path = std::env::temp_dir().join(format!("ripplet-recording-{}.json", std::process::id()));
    recording.save(&path).unwrap();
    let loaded = Recording::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(loaded, recording);

    let mut same = cx.new_app();
    replay(mount(&mut same, || shop(false, false)), &loaded).unwrap();
    let mut other = cx.new_app();
    let error = replay(mount(&mut other, || shop(true, false)), &loaded).unwrap_err();
    assert!(error.contains("step 3") && error.contains("`price` is 18, but was 20"), "{error}");
}

#[gpui::test]
fn a_command_that_panics_is_kept_and_panics_again(cx: &mut TestAppContext) {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let first = mount(cx, || shop(false, true));
    flight_recorder::start();
    let crashed = catch_unwind(|| command::run("cart.checkout", Args::new()));
    let recording = flight_recorder::recording();
    flight_recorder::stop();
    settle(first);
    let last = recording.events.last().unwrap();
    assert!(crashed.is_err() && last.ok.is_none(), "{recording}");

    let mut again = cx.new_app();
    let again = mount(&mut again, || shop(false, true));
    assert!(catch_unwind(AssertUnwindSafe(|| replay(again, &recording))).is_err());
    std::panic::set_hook(hook);
}

#[gpui::test]
fn old_events_are_forgotten_but_not_what_they_did(cx: &mut TestAppContext) {
    let count = signal(0);
    let cx = mount(cx, move || {
        component(move || {
            flight_recorder::track("count", count);
            |_, _| div()
        })
    });
    flight_recorder::start();
    for i in 1..=2100 {
        count.set(i);
    }
    settle(cx);
    let recording = flight_recorder::recording();
    flight_recorder::stop();
    assert_eq!(recording.events.len(), 2000);
    assert_eq!(recording.before["count"], 100);
    assert_eq!(recording.events[0].changes[0].value, 101);
}
