//! The router in a window, and the themed building blocks.

use std::cell::Cell;
use std::rc::Rc;

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{click, exists, mount, mount_app, press, settle};
use ripplet::ui::{self, Theme, Variant};
use ripplet::{Navigator, Router, link, use_navigator};

#[gpui::test]
fn links_history_and_fallback(cx: &mut TestAppContext) {
    let slot = Rc::new(Cell::new(None::<Navigator>));
    let nav = slot.clone();
    let shown = signal(String::new());
    let mounts = signal(0);
    let cx = mount(cx, move || {
        Router::new()
            .initial("/users/1?tab=posts")
            .route("/", |_| div().debug_selector(|| "home".into()).size_4())
            .route("/users/:id", move |p| {
                let text = format!("{} {:?}", p.get("id").unwrap(), p.query("tab"));
                component(move || {
                    mounts.update(|n| *n += 1);
                    shown.set(text);
                    move |_, _| div()
                })
            })
            .fallback(move |p| {
                let text = format!("no {}", p.path());
                component(move || {
                    shown.set(text);
                    move |_, _| div()
                })
            })
            .layout(move |outlet, _, _| {
                nav.set(Some(use_navigator()));
                div()
                    .child(link("/users/2").debug_selector(|| "two".into()).size_8())
                    .child(link("/nowhere").debug_selector(|| "nowhere".into()).size_8())
                    .child(outlet)
            })
            .into_component()
    });
    settle(cx);
    let nav = slot.get().unwrap();
    assert_eq!(shown.get_untracked(), r#"1 Some("posts")"#);
    assert_eq!((nav.path().as_str(), nav.can_go_back()), ("/users/1", false));

    click(cx, "two");
    assert_eq!((shown.get_untracked().as_str(), mounts.get_untracked()), ("2 None", 2), "a page of its own");
    assert!(nav.is_active("/users/2") && !nav.is_active("/users/1"));
    click(cx, "nowhere");
    assert_eq!(shown.get_untracked(), "no /nowhere");

    nav.go_back();
    nav.go_back();
    settle(cx);
    assert_eq!(nav.location(), "/users/1?tab=posts");
    assert!(nav.can_go_forward() && !nav.can_go_back());
    nav.go_back(); // nowhere to go
    nav.go_forward();
    settle(cx);
    assert_eq!(shown.get_untracked(), "2 None");
    nav.replace("/");
    settle(cx);
    assert!(exists(cx, "home") && nav.can_go_back());
    nav.push("/users/3");
    assert!(!nav.can_go_forward(), "a new page ends the forward history");
    nav.go_forward();
    assert_eq!(nav.path(), "/users/3");
}

#[gpui::test]
fn buttons_work_by_mouse_and_keyboard_in_every_theme(cx: &mut TestAppContext) {
    for theme in [Theme::dark(), Theme::light(), Theme::studio()] {
        let pressed = signal(Vec::<&str>::new());
        let cx = mount_app(cx, move || {
            component(move || {
                provide_context(theme);
                move |_, _| {
                    let log = |what| {
                        move |_: &gpui::ClickEvent, _: &mut gpui::Window, _: &mut gpui::App| {
                            pressed.update(|p| p.push(what));
                        }
                    };
                    let buttons = ui::row()
                        .child(ui::button("save", "Save", Variant::Primary).on_click(log("save")))
                        .child(ui::button("remove", "Remove", Variant::Danger).on_click(log("remove")))
                        .child(ui::icon_button("find", Icon::Search, "Find", true).on_click(log("find")));
                    ui::page().child(
                        ui::card()
                            .child(ui::heading("Title"))
                            .child(ui::muted("Text"))
                            .child(ui::column().child(buttons)),
                    )
                }
            })
        });
        for id in ["save", "remove", "find"] {
            click(cx, id);
        }
        assert_eq!(pressed.get_untracked(), ["save", "remove", "find"]);
        pressed.set(Vec::new());
        press(cx, "tab");
        press(cx, "enter");
        press(cx, "tab");
        press(cx, "space");
        let keyed = pressed.get_untracked();
        assert!(keyed.len() == 2 && keyed[0] != keyed[1], "Tab moves on: {keyed:?}");
    }
}
