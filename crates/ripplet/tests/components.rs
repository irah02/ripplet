//! Headless end-to-end tests: real GPUI windows, simulated clicks.

use std::cell::Cell;
use std::rc::Rc;

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{click, mount, settle};

fn renders() -> (Rc<Cell<u32>>, impl Fn() + Clone + 'static) {
    let n = Rc::new(Cell::new(0));
    let n2 = n.clone();
    (n, move || n2.set(n2.get() + 1))
}

#[gpui::test]
fn signal_write_renders_reader_once_and_skips_cached_siblings(cx: &mut TestAppContext) {
    let (reader_renders, bump_reader) = renders();
    let (sibling_renders, bump_sibling) = renders();
    let shown = Rc::new(Cell::new(-1));
    let handle: Rc<Cell<Option<Signal<i32>>>> = Rc::default();
    let (shown2, handle2) = (shown.clone(), handle.clone());

    let cx = mount(cx, move || {
        component(move || {
            move |_, _| {
                let (bump_reader, bump_sibling) = (bump_reader.clone(), bump_sibling.clone());
                let (shown, handle) = (shown2.clone(), handle2.clone());
                let reader = component(move || {
                    let count = signal(0);
                    handle.set(Some(count));
                    move |_, _| {
                        bump_reader();
                        shown.set(count.get());
                        div()
                            .id("inc")
                            .debug_selector(|| "inc".into())
                            .size(px(40.))
                            .on_click(move |_, _, _| count.update(|n| *n += 1))
                    }
                });
                let sibling = component(move || {
                    move |_, _| {
                        bump_sibling();
                        div().size(px(40.))
                    }
                })
                .cached(gpui::StyleRefinement::default().size(px(40.)));
                div().child(reader).child(sibling)
            }
        })
    });
    assert_eq!((reader_renders.get(), sibling_renders.get(), shown.get()), (1, 1, 0));

    // Two writes outside any GPUI event: coalesced into one reader render,
    // and the cached sibling is skipped.
    let count = handle.get().unwrap();
    count.set(10);
    count.set(11);
    cx.run_until_parked();
    assert_eq!((reader_renders.get(), sibling_renders.get(), shown.get()), (2, 1, 11));

    // Clicks work end to end. (GPUI also refreshes the whole window on mouse
    // down/up to track the pressed state, so render counts are not checked here.)
    click(cx, "inc");
    click(cx, "inc");
    assert_eq!(shown.get(), 13);
}

#[gpui::test]
fn context_props_and_unmount(cx: &mut TestAppContext) {
    #[derive(Clone)]
    struct Greeting(&'static str);
    let seen = Rc::new(std::cell::RefCell::new(String::new()));
    let cleaned = Rc::new(Cell::new(false));
    let (seen2, cleaned2) = (seen.clone(), cleaned.clone());

    let cx = mount(cx, move || {
        component(move || {
            provide_context(Greeting("hello"));
            let show = signal(true);
            let name = signal(String::from("ada"));
            move |_, _| {
                let (seen, cleaned) = (seen2.clone(), cleaned2.clone());
                let child = show.get().then(|| {
                    let name: Prop<String> = name.into();
                    component(move || {
                        let greeting = expect_context::<Greeting>();
                        on_cleanup(move || cleaned.set(true));
                        move |_, _| {
                            *seen.borrow_mut() = format!("{} {}", greeting.0, name.get());
                            div()
                        }
                    })
                });
                div()
                    .children(child)
                    .child(
                        div()
                            .id("rename")
                            .debug_selector(|| "rename".into())
                            .size(px(20.))
                            .on_click(move |_, _, _| name.set("grace".into())),
                    )
                    .child(
                        div()
                            .id("hide")
                            .debug_selector(|| "hide".into())
                            .size(px(20.))
                            .on_click(move |_, _, _| show.set(false)),
                    )
            }
        })
    });

    assert_eq!(*seen.borrow(), "hello ada");
    click(cx, "rename");
    assert_eq!(*seen.borrow(), "hello grace", "reactive prop flowed into the child");
    assert!(!cleaned.get());
    click(cx, "hide");
    assert!(cleaned.get(), "unmounting the child disposed its scope and ran on_cleanup");
}

#[gpui::test]
fn router_navigates_and_resets_page_state(cx: &mut TestAppContext) {
    let page = Rc::new(std::cell::RefCell::new(String::new()));
    let page2 = page.clone();

    let cx = mount(cx, move || {
        let (p1, p2) = (page2.clone(), page2.clone());
        Router::new()
            .route("/", move |_| {
                *p1.borrow_mut() = "home".into();
                link("/users/7?tab=posts").debug_selector(|| "to-user".into()).size(px(20.))
            })
            .route("/users/:id", move |params| {
                *p2.borrow_mut() =
                    format!("user {} {}", params.get("id").unwrap(), params.query("tab").unwrap());
                let nav = use_navigator();
                div()
                    .id("back")
                    .debug_selector(|| "back".into())
                    .size(px(20.))
                    .on_click(move |_, _, _| nav.go_back())
            })
            .into_component()
    });

    assert_eq!(*page.borrow(), "home");
    click(cx, "to-user");
    assert_eq!(*page.borrow(), "user 7 posts");
    click(cx, "back");
    assert_eq!(*page.borrow(), "home");
}

#[gpui::test]
async fn resource_loads_asynchronously(cx: &mut TestAppContext) {
    let states = Rc::new(std::cell::RefCell::new(Vec::new()));
    let states2 = states.clone();
    let cx = mount(cx, move || {
        component(move || {
            let id = signal(1u32);
            let user = resource(move || id.get(), |id| async move { Ok::<_, String>(format!("user-{id}")) });
            move |_, _| {
                states2.borrow_mut().push(user.state());
                div()
                    .id("next")
                    .debug_selector(|| "next".into())
                    .size(px(20.))
                    .on_click(move |_, _, _| id.update(|i| *i += 1))
            }
        })
    });
    assert_eq!(states.borrow().last(), Some(&AsyncState::Ready("user-1".into())));
    click(cx, "next");
    assert_eq!(states.borrow().last(), Some(&AsyncState::Ready("user-2".into())));
    assert!(states.borrow().contains(&AsyncState::Loading));
}

#[gpui::test]
fn text_input_two_way_binding_editing_and_submit(cx: &mut TestAppContext) {
    let handle: Rc<Cell<Option<Signal<String>>>> = Rc::default();
    let submitted = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let (handle2, submitted2) = (handle.clone(), submitted.clone());

    let cx = mount(cx, move || {
        component(move || {
            let text = signal(String::new());
            handle2.set(Some(text));
            let submitted = submitted2.clone();
            move |_, _| {
                let submitted = submitted.clone();
                div().w(px(300.)).child(text_input(text).placeholder("Type here").autofocus().on_submit(
                    move |value| {
                        submitted.borrow_mut().push(value);
                        text.set(String::new()); // clear after submit, like a chat box
                    },
                ))
            }
        })
    });
    let text = handle.get().unwrap();

    cx.simulate_input("héllo 👋🏽");
    assert_eq!(text.get_untracked(), "héllo 👋🏽");

    // Backspace removes one grapheme cluster (the emoji + skin tone), not one char.
    cx.simulate_keystrokes("backspace");
    assert_eq!(text.get_untracked(), "héllo ");

    // Select-all then type replaces everything.
    cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
    cx.simulate_input("ripplet");
    assert_eq!(text.get_untracked(), "ripplet");

    // Cursor movement + insertion in the middle.
    cx.simulate_keystrokes("home right right");
    cx.simulate_input("-");
    assert_eq!(text.get_untracked(), "ri-pplet");

    // Enter submits; the handler clears the signal and the field follows.
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(*submitted.borrow(), vec!["ri-pplet".to_string()]);
    assert_eq!(text.get_untracked(), "");

    // External writes are adopted, with the cursor placed at the end.
    text.set("abc".into());
    cx.run_until_parked();
    cx.simulate_input("d");
    assert_eq!(text.get_untracked(), "abcd");
}

#[gpui::test]
fn password_input_edits_the_real_value(cx: &mut TestAppContext) {
    let handle: Rc<Cell<Option<Signal<String>>>> = Rc::default();
    let handle2 = handle.clone();
    let cx = mount(cx, move || {
        component(move || {
            let secret = signal(String::new());
            handle2.set(Some(secret));
            move |_, _| div().w(px(300.)).child(text_input(secret).password().autofocus())
        })
    });
    let secret = handle.get().unwrap();
    cx.simulate_input("p4ss✓");
    cx.simulate_keystrokes("left left backspace");
    assert_eq!(secret.get_untracked(), "p4s✓");
}

#[gpui::test]
fn frame_images_reuse_unchanged_images_and_rerender_on_key_change(cx: &mut TestAppContext) {
    use ripplet::paint::{FrameImages, PixelBuffer};
    use std::cell::RefCell;

    let images = Rc::new(RefCell::new(FrameImages::new()));
    let images2 = images.clone();
    let handle: Rc<Cell<Option<Signal<u64>>>> = Rc::default();
    let handle2 = handle.clone();
    let cx = mount(cx, move || {
        component(move || {
            let image_key = signal(1u64);
            handle2.set(Some(image_key));
            let images = images2.clone();
            move |_, _| {
                let k = image_key.get();
                let images = images.clone();
                div().size(px(64.)).child(
                    gpui::canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let mut images = images.borrow_mut();
                            images.paint(window, k, || {
                                Some((PixelBuffer::from_rgba(2, 2, vec![255; 16])?, bounds))
                            });
                            images.finish(window);
                        },
                    )
                    .size_full(),
                )
            }
        })
    });
    assert_eq!(images.borrow_mut().take_stats(), (1, 0), "first frame renders");

    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let (rendered, reused) = images.borrow_mut().take_stats();
    assert_eq!(rendered, 0, "same key must not re-render");
    assert!(reused >= 1);

    handle.get().unwrap().set(2);
    cx.run_until_parked();
    assert_eq!(images.borrow_mut().take_stats().0, 1, "new key renders again");
}

#[gpui::test]
fn unmounting_by_signal_disposes_the_child_in_the_same_frame(cx: &mut TestAppContext) {
    let cleaned = Rc::new(Cell::new(0u32));
    let effect_runs = Rc::new(Cell::new(0u32));
    let handle: Rc<Cell<Option<ShowAndTick>>> = Rc::default();
    let (c, e, h) = (cleaned.clone(), effect_runs.clone(), handle.clone());
    let cx = mount(cx, move || {
        component(move || {
            let show = signal(true);
            let tick = signal(0u32);
            h.set(Some((show, tick)));
            let (c, e) = (c.clone(), e.clone());
            move |_, _| {
                let (c, e) = (c.clone(), e.clone());
                div().children(show.get().then(|| {
                    component(move || {
                        let (c, e) = (c.clone(), e.clone());
                        on_cleanup(move || c.set(c.get() + 1));
                        effect(move || {
                            tick.track();
                            e.set(e.get() + 1);
                        });
                        |_, _| div()
                    })
                }))
            }
        })
    });
    let (show, tick) = handle.get().unwrap();
    assert_eq!(effect_runs.get(), 1);
    show.set(false);
    settle(cx);
    assert_eq!(cleaned.get(), 1, "cleanup ran without waiting for another event");
    tick.set(1);
    assert_eq!(effect_runs.get(), 1, "the removed child's effects no longer run");
}

type ShowAndTick = (Signal<bool>, Signal<u32>);

#[gpui::test]
fn a_password_can_be_shown_and_hidden_again(cx: &mut TestAppContext) {
    let hidden = signal(false);
    let secret = signal("open".to_string());
    let cx = mount(cx, move || {
        component(move || {
            move |_, _| {
                let input = text_input(secret).autofocus();
                div().w(px(300.)).child(if hidden.get() { input.password() } else { input })
            }
        })
    });
    let copied = |cx: &mut gpui::VisualTestContext| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("nothing".into()));
        cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a cmd-c" } else { "ctrl-a ctrl-c" });
        cx.read_from_clipboard().and_then(|c| c.text()).unwrap()
    };
    assert_eq!(copied(cx), "open");
    hidden.set(true);
    cx.run_until_parked();
    assert_eq!(copied(cx), "nothing");
    hidden.set(false);
    cx.run_until_parked();
    assert_eq!(copied(cx), "open");
}

#[gpui::test]
fn images_are_freed_with_the_view_that_painted_them(cx: &mut TestAppContext) {
    use ripplet::paint::{AsyncImages, FrameImages, PixelBuffer};
    use ripplet::testing::images_freed;

    let shown = signal(true);
    let cx = mount(cx, move || {
        component(move || {
            move |_, _| {
                div().size(px(50.)).children(shown.get().then(|| {
                    component(|| {
                        let pixels = || PixelBuffer::from_bgra(2, 2, vec![255; 16]).unwrap();
                        let frames = Rc::new(std::cell::RefCell::new(FrameImages::new()));
                        let mut loaded = AsyncImages::new(1 << 20);
                        loaded.insert(1, pixels());
                        loaded.insert(1, pixels());
                        move |_, _| {
                            let _ = &loaded;
                            let frames = frames.clone();
                            gpui::canvas(
                                |_, _, _| (),
                                move |b, _, window, _| {
                                    let mut frames = frames.borrow_mut();
                                    frames.paint(window, 1, || Some((pixels(), b)));
                                    frames.finish(window);
                                },
                            )
                            .size(px(10.))
                        }
                    })
                }))
            }
        })
    });
    let before = images_freed();
    shown.set(false);
    // GPUI lets go of the view itself a frame later.
    for _ in 0..2 {
        ripplet::testing::settle(cx);
        cx.update(|window, _| window.refresh());
    }
    ripplet::testing::settle(cx);
    assert_eq!(images_freed(), before + 3, "one painted, one loaded, one replaced");
}

#[gpui::test]
fn the_cursor_moves_in_text_lower_than_a_pixel(cx: &mut TestAppContext) {
    let text = signal("one\ntwo".to_string());
    let cx = mount(cx, move || {
        component(move || {
            move |_, _| {
                let field = text_area(text).in_place().text_size(px(0.4)).line_height(px(0.4));
                div().size(px(50.)).child(field.autofocus())
            }
        })
    });
    cx.simulate_keystrokes("up down up");
    cx.simulate_input("x");
    assert_eq!(text.get_untracked().len(), 8);
}

#[gpui::test]
fn text_is_laid_out_again_when_anything_about_it_changes(cx: &mut TestAppContext) {
    let text = signal("a word or two".to_string());
    let (wide, big) = (signal(400f32), signal(10f32));
    let cx = mount(cx, move || {
        component(move || {
            move |_, _| {
                let field = text_area(text).rows(1, 50).text_size(px(big.get())).line_height(px(big.get()));
                div().w(px(wide.get())).child(div().debug_selector(|| "field".into()).child(field))
            }
        })
    });
    let height = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        f32::from(cx.debug_bounds("field").unwrap().size.height)
    };
    let one = height(cx);
    text.set("a word or two\nand more".into());
    let two = height(cx);
    assert_eq!(two, one + 10.);
    wide.set(60.);
    let narrow = height(cx);
    assert!(narrow > two, "it wraps");
    wide.set(400.);
    assert_eq!(height(cx), two);
    big.set(20.);
    assert_eq!(height(cx), two + 20.);
}

/// As in React: another component under the same key starts fresh.
#[gpui::test]
fn another_component_under_the_same_key_replaces_the_first(cx: &mut TestAppContext) {
    fn page_a() -> Component {
        component(|| |_, _| div().debug_selector(|| "page-a".into()).size(px(9.)))
    }
    fn page_b() -> Component {
        component(|| |_, _| div().debug_selector(|| "page-b".into()).size(px(9.)))
    }
    let first = Rc::new(std::cell::Cell::new(None));
    let out = first.clone();
    let cx = mount(cx, move || {
        let on_a = signal(true);
        out.set(Some(on_a));
        component(move || {
            move |_, _| div().child(if on_a.get() { page_a().key("page") } else { page_b().key("page") })
        })
    });
    assert!(ripplet::testing::exists(cx, "page-a"));
    first.get().unwrap().set(false);
    settle(cx);
    assert!(ripplet::testing::exists(cx, "page-b"));
}

#[gpui::test]
async fn a_resource_fetches_only_for_another_input(cx: &mut TestAppContext) {
    let fetched = Rc::new(std::cell::Cell::new(0));
    let count = fetched.clone();
    let slot = Rc::new(std::cell::Cell::new(None));
    let out = slot.clone();
    let cx = mount(cx, move || {
        component(move || {
            let settings = signal((7, "light"));
            let user = resource(
                move || settings.get().0,
                move |id| {
                    count.set(count.get() + 1);
                    async move { Ok::<_, String>(id) }
                },
            );
            out.set(Some((settings, user)));
            move |_, _| div()
        })
    });
    let (settings, user) = slot.get().unwrap();
    settle(cx);
    settings.set((7, "dark"));
    settle(cx);
    assert_eq!(fetched.get(), 1, "the same user");
    user.refetch();
    settle(cx);
    assert_eq!(fetched.get(), 2, "asked for");
    settings.set((8, "dark"));
    settle(cx);
    assert_eq!(fetched.get(), 3);
}

/// Each iteration is an app of its own, on one thread.
#[gpui::test(iterations = 2)]
fn a_second_app_on_the_thread_works(cx: &mut gpui::TestAppContext) {
    let count: std::rc::Rc<std::cell::Cell<Option<Signal<u32>>>> = Default::default();
    let out = count.clone();
    let cx = ripplet::testing::mount(cx, move || {
        let n = signal(0);
        out.set(Some(n));
        component(move || move |_, _| div().debug_selector(move || format!("n{}", n.get())).size(px(9.)))
    });
    count.get().unwrap().set(1);
    ripplet::testing::settle(cx);
    assert!(ripplet::testing::exists(cx, "n1"));
}

#[gpui::test]
fn a_changed_prop_draws_once(cx: &mut gpui::TestAppContext) {
    let slots: std::rc::Rc<std::cell::Cell<Option<Signal<u32>>>> = Default::default();
    let drawn = std::rc::Rc::new(std::cell::Cell::new(0));
    let (out, count) = (slots.clone(), drawn.clone());
    let cx = ripplet::testing::mount(cx, move || {
        let n = signal(0u32);
        out.set(Some(n));
        let count = count.clone();
        component(move || {
            move |_, _| {
                let count = count.clone();
                div().child(component_props(n.get(), move |n: Signal<u32>| {
                    move |_, _| {
                        count.set(count.get() + 1);
                        div().child(format!("{}", n.get()))
                    }
                }))
            }
        })
    });
    ripplet::testing::settle(cx);
    let before = drawn.get();
    slots.get().unwrap().set(1);
    ripplet::testing::settle(cx);
    assert_eq!(drawn.get(), before + 1);
}
