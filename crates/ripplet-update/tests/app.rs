//! The updater in a headless app that never goes online.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{TestAppContext, VisualTestContext};
use ripplet::prelude::*;
use ripplet::testing::{click, exists, mount, settle};
use ripplet_update::{Updater, Updates, key};
use serde_json::json;

const KEY: [u8; 32] = key("0000000000000000000000000000000000000000000000000000000000000000");

fn setup(cx: &mut TestAppContext) -> (&mut VisualTestContext, Updater, Rc<RefCell<u32>>) {
    let slot = Rc::new(RefCell::new(None));
    let restarts = Rc::new(RefCell::new(0));
    let (out, count) = (slot.clone(), restarts.clone());
    let cx = mount(cx, move || {
        component_with(move |_, cx| {
            let updater = Updates::new("Notes", "1.0.0", "https://example.com/releases/", KEY)
                .changelog("## 1.0.0\n\n- First\n")
                .offline(true)
                .on_restart(move |_, _| *count.borrow_mut() += 1)
                .start(cx);
            updater.register_commands();
            *out.borrow_mut() = Some(updater);
            move |_, _| div().size_full().child(updater.badge()).child(updater.dialogs())
        })
    });
    let updater = slot.borrow().unwrap();
    (cx, updater, restarts)
}

#[gpui::test]
fn an_update_is_shown_and_restarts_only_when_told(cx: &mut TestAppContext) {
    let (cx, updater, restarts) = setup(cx);
    assert!(!exists(cx, "update-badge") && !exists(cx, "update-notes"), "nothing to say on a first start");
    updater.pretend_found("1.1.0", "### Better\n\n- **Fast.** Very\n  fast\n");
    settle(cx);
    assert_eq!(updater.available().as_deref(), Some("1.1.0"));
    assert!(!exists(cx, "update-notes"), "a badge, not a dialog nobody asked for");
    click(cx, "update-badge");
    settle(cx);
    assert!(exists(cx, "update-notes") && exists(cx, "update-page"));
    // Tab leaves the main button for "Later", not for "Skip This Version".
    ripplet::testing::press(cx, "tab enter");
    settle(cx);
    assert!(!exists(cx, "update-notes") && updater.available().is_some(), "put off, not skipped");
    click(cx, "update-badge");
    settle(cx);
    updater.pretend_installed();
    settle(cx);
    assert!(updater.is_installed());
    assert_eq!(*restarts.borrow(), 0);
    click(cx, "update-restart");
    settle(cx);
    assert_eq!(*restarts.borrow(), 1);
}

#[gpui::test]
fn a_skipped_version_stays_away_until_asked_for(cx: &mut TestAppContext) {
    let (cx, updater, _) = setup(cx);
    updater.pretend_found("1.1.0", "- x");
    settle(cx);
    click(cx, "update-badge");
    settle(cx);
    click(cx, "update-skip");
    settle(cx);
    updater.pretend_found("1.1.0", "- x");
    settle(cx);
    assert!(!exists(cx, "update-badge"));
    updater.pretend_found("1.1.1", "- x");
    settle(cx);
    assert!(exists(cx, "update-badge"), "a later one shows again");
}

#[gpui::test]
fn commands_answer_and_nothing_goes_online(cx: &mut TestAppContext) {
    let (cx, updater, _) = setup(cx);
    let mut run = |id: &str, args| {
        let asked = json!({ "command": id, "args": args });
        cx.update(|_, _| ripplet::automation::handle_json(&asked))
    };
    assert_eq!(run("help.whats-new", json!({}))["ok"]["notes"], "- First");
    assert!(run("help.check-updates", json!({}))["error"].as_str().unwrap().contains("off"));
    assert_eq!(run("help.auto-updates", json!({ "on": false }))["ok"]["on"], false);
    assert!(!updater.is_automatic().get_untracked());
}
