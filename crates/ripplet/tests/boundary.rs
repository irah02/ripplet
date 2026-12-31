//! `error_boundary` and `suspense`.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{click, exists, mount, settle};

fn quiet_panics() {
    // The default hook still prints caught panics; keep the test output clean.
    std::panic::set_hook(Box::new(|_| {}));
}

#[gpui::test]
fn a_render_panic_shows_the_fallback_and_reset_rebuilds(cx: &mut TestAppContext) {
    quiet_panics();
    let broken: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let b = broken.clone();
    let cx = mount(cx, move || {
        let b = b.clone();
        component(move || {
            let fail = signal(false);
            b.set(Some(fail));
            move |_, _| {
                error_boundary(
                    |message, reset| {
                        div()
                            .id("retry")
                            .debug_selector(|| "fallback".into())
                            .size(px(50.))
                            .on_click(move |_, _, _| reset.reset())
                            .child(message)
                    },
                    move || {
                        component(move || {
                            move |_, _| {
                                if fail.get() {
                                    panic!("render exploded");
                                }
                                div().debug_selector(|| "content".into()).size(px(10.))
                            }
                        })
                    },
                )
            }
        })
    });
    assert!(exists(cx, "content"));
    let fail = broken.get().unwrap();
    fail.set(true);
    settle(cx);
    assert!(exists(cx, "fallback"));
    assert!(!exists(cx, "content"));

    fail.set(false);
    click(cx, "fallback");
    settle(cx);
    assert!(exists(cx, "content"), "reset rebuilds the children");
}

#[gpui::test]
fn a_setup_panic_in_a_nested_component_is_caught(cx: &mut TestAppContext) {
    quiet_panics();
    let cx = mount(cx, || {
        component(|| {
            move |_, _| {
                error_boundary(
                    |message, _| div().debug_selector(move || format!("error:{message}")).size(px(10.)),
                    || {
                        div().child(component(|| -> fn(&mut gpui::Window, &mut gpui::App) -> gpui::Div {
                            panic!("setup exploded")
                        }))
                    },
                )
            }
        })
    });
    settle(cx);
    assert!(exists(cx, "error:setup exploded"));
}

#[gpui::test]
fn without_a_boundary_panics_propagate(cx: &mut TestAppContext) {
    quiet_panics();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        mount(cx, || component(|| move |_, _| -> gpui::Div { panic!("unguarded") }));
    }));
    assert!(result.is_err());
}

#[gpui::test]
fn suspense_waits_for_resources_inside_it(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        component(|| {
            move |_, _| {
                suspense(
                    || div().debug_selector(|| "spinner".into()).size(px(10.)),
                    || {
                        component(|| {
                            let user = resource(
                                || (),
                                |_| async {
                                    sleep(Duration::from_millis(100)).await;
                                    Ok::<_, String>("Ada")
                                },
                            );
                            move |_, _| {
                                div()
                                    .debug_selector(|| "page".into())
                                    .size(px(10.))
                                    .child(user.get().unwrap_or("?"))
                            }
                        })
                    },
                )
            }
        })
    });
    assert!(exists(cx, "spinner"));
    cx.executor().advance_clock(Duration::from_millis(150));
    settle(cx);
    assert!(!exists(cx, "spinner"));
    assert!(exists(cx, "page"));
}

#[gpui::test]
fn a_memo_that_panics_on_an_update_shows_the_fallback(cx: &mut TestAppContext) {
    quiet_panics();
    let items: Rc<Cell<Option<Signal<Vec<u32>>>>> = Rc::default();
    let out = items.clone();
    let cx = mount(cx, move || {
        let out = out.clone();
        component(move || {
            let items = signal(vec![1]);
            out.set(Some(items));
            move |_, _| {
                error_boundary(
                    |_, _| div().debug_selector(|| "fallback".into()).size(px(10.)),
                    move || {
                        component(move || {
                            let first = derived(move || items.with(|i| i[0]));
                            move |_, _| {
                                div().debug_selector(|| "content".into()).child(format!("{}", first.get()))
                            }
                        })
                    },
                )
            }
        })
    });
    assert!(exists(cx, "content"));
    items.get().unwrap().set(vec![]);
    settle(cx);
    assert!(exists(cx, "fallback") && !exists(cx, "content"));
}
