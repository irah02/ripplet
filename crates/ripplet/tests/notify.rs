//! `notify`: system notifications and their click handlers.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{SystemNotificationResponse, TestAppContext};
use ripplet::prelude::*;
use ripplet::testing::{mount, settle};

#[gpui::test]
fn notifications_reach_the_platform_and_route_clicks(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_app_identity("dev.ripplet.Test", "Test"));
    let log: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let cx = mount(cx, || component(|| move |_, _| div().size_full()));

    let (a, b) = (log.clone(), log.clone());
    notify(
        Notification::new("Ana")
            .body("See you at 6")
            .tag("chat-ana")
            .on_click(move |_, _| a.borrow_mut().push("open"))
            .action("Mark read", move |_, _| b.borrow_mut().push("read")),
    );
    settle(cx);
    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 1);
    assert_eq!(
        (shown[0].title.as_ref(), shown[0].body.as_ref(), shown[0].tag.as_ref()),
        ("Ana", "See you at 6", "chat-ana")
    );
    assert_eq!(shown[0].actions[0].label.as_ref(), "Mark read");

    // The action button.
    let id = shown[0].actions[0].id.clone();
    cx.simulate_system_notification_response(SystemNotificationResponse {
        tag: "chat-ana".into(),
        action_id: Some(id),
    });
    settle(cx);
    assert_eq!(*log.borrow(), vec!["read"]);

    // A newer one for the same chat, then a click on its body.
    let c = log.clone();
    notify(
        Notification::new("Ana")
            .body("Running late")
            .tag("chat-ana")
            .on_click(move |_, _| c.borrow_mut().push("open")),
    );
    settle(cx);
    assert_eq!(
        cx.delivered_system_notifications().iter().filter(|n| n.tag.as_ref() == "chat-ana").count(),
        1,
        "replaced, not stacked"
    );
    cx.simulate_system_notification_response(SystemNotificationResponse {
        tag: "chat-ana".into(),
        action_id: None,
    });
    settle(cx);
    assert_eq!(*log.borrow(), vec!["read", "open"]);
}
