//! System notifications: [`notify`] posts to the operating system's
//! notification center (not in-app UI; for that see `toast`).
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # struct Contact {
//! #     name: String,
//! # }
//! # struct Message {
//! #     text: String,
//! # }
//! # struct Chat {
//! #     id: String,
//! # }
//! # #[derive(Clone, Copy)]
//! # struct State;
//! # impl State {
//! #     fn open(&self, _: &str) {}
//! #     fn mark_read(&self, _: &str) {}
//! # }
//! # fn main() {
//! # let contact = Contact { name: String::new() };
//! # let message = Message { text: String::new() };
//! # let chat = Chat { id: String::new() };
//! # let state = State;
//! # let chat_id = String::new();
//! # let chat_id2 = String::new();
//! notify(
//!     Notification::new(&contact.name)
//!         .body(&message.text)
//!         .tag(&chat.id) // a newer one for the same chat replaces it
//!         .on_click(move |_, _| state.open(&chat_id))
//!         .action("Mark read", move |_, _| state.mark_read(&chat_id2)),
//! );
//! # }
//! ```

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};

use gpui::{SharedString, SystemNotification, SystemNotificationAction, SystemNotificationResponse};

use crate::menu::Action;
use crate::scheduler::with_app_later;

/// A notification for [`notify`].
pub struct Notification {
    tag: Option<SharedString>,
    title: SharedString,
    body: SharedString,
    on_click: Option<Action>,
    actions: Vec<(SharedString, Action)>,
}

impl Notification {
    /// A notification with `title`; add a body with [`body`](Self::body).
    pub fn new(title: impl Into<SharedString>) -> Self {
        Notification {
            tag: None,
            title: title.into(),
            body: SharedString::default(),
            on_click: None,
            actions: Vec::new(),
        }
    }

    /// Text below the title.
    pub fn body(mut self, body: impl Into<SharedString>) -> Self {
        self.body = body.into();
        self
    }

    /// Identity: a later notification with the same tag replaces this one
    /// on macOS and Windows (on Linux both stay), and `dismiss_notification(tag)`
    /// removes it. Defaults to a fresh tag per notification.
    pub fn tag(mut self, tag: impl Into<SharedString>) -> Self {
        self.tag = Some(tag.into());
        self
    }

    /// Runs when the user clicks the notification, in the app's active
    /// window, or with `None` if no window is open. Without it, a click just brings the app to the front.
    pub fn on_click(mut self, f: impl Fn(Option<&mut gpui::Window>, &mut gpui::App) + 'static) -> Self {
        self.on_click = Some(std::rc::Rc::new(f));
        self
    }

    /// A button on the notification. Platforms that can't show buttons
    /// show the notification without them.
    pub fn action(
        mut self,
        label: impl Into<SharedString>,
        f: impl Fn(Option<&mut gpui::Window>, &mut gpui::App) + 'static,
    ) -> Self {
        self.actions.push((label.into(), std::rc::Rc::new(f)));
        self
    }
}

/// How many notifications without a tag can still be clicked. The system
/// doesn't say when one goes away unclicked.
const REMEMBERED: usize = 200;

/// On Linux GPUI can neither replace nor remove a notification, so several
/// with one tag may be on screen. Each gets a name of its own there, or a click
/// on an old one would do what the newest is for.
const KEEPS_OLD: bool = cfg!(all(target_os = "linux", not(any(test, feature = "test-support"))));

struct Handlers {
    on_click: Option<Action>,
    actions: HashMap<SharedString, Action>,
}

thread_local! {
    static HANDLERS: RefCell<HashMap<SharedString, Handlers>> = RefCell::new(HashMap::new());
    /// The tags made up for notifications without one, oldest first.
    static UNNAMED: RefCell<VecDeque<SharedString>> = const { RefCell::new(VecDeque::new()) };
    static NEXT_TAG: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Posts `notification` to the system's notification center on the next
/// tick. Needs no `cx`, so it works from channel handlers and effects. A
/// no-op where the platform has no notifications or the user denied them.
pub fn notify(notification: Notification) {
    let Notification { tag, title, body, on_click, actions } = notification;
    let named = tag.is_some() && !KEEPS_OLD;
    let tag = tag.filter(|_| named).unwrap_or_else(|| {
        let n = NEXT_TAG.with(|t| t.replace(t.get() + 1));
        format!("ripplet-{n}").into()
    });
    if !named {
        let old = UNNAMED.with_borrow_mut(|u| {
            u.push_back(tag.clone());
            if u.len() > REMEMBERED { u.pop_front() } else { None }
        });
        // Dropped outside the borrow: it may hold anything.
        let _dropped = old.and_then(|old| HANDLERS.with(|h| h.borrow_mut().remove(&old)));
    }
    let buttons = actions
        .iter()
        .enumerate()
        .map(|(i, (label, _))| SystemNotificationAction { id: format!("{i}").into(), label: label.clone() })
        .collect();
    let handlers = Handlers {
        on_click,
        actions: actions.into_iter().enumerate().map(|(i, (_, f))| (format!("{i}").into(), f)).collect(),
    };
    HANDLERS.with(|h| h.borrow_mut().insert(tag.clone(), handlers));
    with_app_later(move |cx| {
        cx.show_system_notification(SystemNotification { tag, title, body, actions: buttons })
    });
}

/// Removes the notification with `tag`, if the platform still shows it. Does
/// nothing on Linux, where GPUI has no way to: it stays until the user or the
/// desktop removes it, and can still be clicked.
pub fn dismiss_notification(tag: impl Into<SharedString>) {
    let tag = tag.into();
    HANDLERS.with(|h| h.borrow_mut().remove(&tag));
    with_app_later(move |cx| cx.dismiss_system_notification(&tag).detach());
}

/// Routes clicks on notifications to their handlers.
pub(crate) fn install(cx: &mut gpui::App) {
    cx.on_system_notification_response(|response: SystemNotificationResponse, cx| {
        let handler = HANDLERS.with(|h| {
            let h = h.borrow();
            let handlers = h.get(&response.tag)?;
            match &response.action_id {
                Some(id) => handlers.actions.get(id).cloned(),
                None => handlers.on_click.clone(),
            }
        });
        // Activated: it's no longer on screen in most notification centers.
        HANDLERS.with(|h| h.borrow_mut().remove(&response.tag));
        cx.activate(true);
        // The platform calls this outside any app update, where `defer`
        // wouldn't run until something else happens: use a task.
        cx.spawn(async move |cx| {
            cx.update(|cx| {
                let Some(window) = cx.active_window().or_else(|| cx.windows().first().copied()) else {
                    if let Some(handler) = handler {
                        handler(None, cx);
                    }
                    return;
                };
                let _ = window.update(cx, |_, window, cx| {
                    window.activate_window();
                    if let Some(handler) = handler {
                        crate::menu::run_action(&handler, window, cx);
                    }
                });
            })
        })
        .detach();
    });
}
