//! Headless end-to-end tests for lists, shortcuts, overlays and controls.

use std::cell::Cell;
use std::rc::Rc;

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{click, exists, mount, mount_app, press, type_text};

fn sel(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

#[derive(Clone, PartialEq)]
struct Item {
    id: u64,
    label: String,
}

#[gpui::test]
fn for_each_keeps_row_state_across_reorders_and_cached_rows_rerender_alone(cx: &mut TestAppContext) {
    let renders: Rc<[Cell<u32>; 4]> = Rc::default();
    let handle: Rc<Cell<Option<Signal<Vec<Item>>>>> = Rc::default();
    let (renders2, handle2) = (renders.clone(), handle.clone());
    let cx = mount(cx, move || {
        component(move || {
            let items = signal((1..=3).map(|id| Item { id, label: format!("item{id}") }).collect::<Vec<_>>());
            handle2.set(Some(items));
            let renders = renders2.clone();
            let rows = for_each(
                move || items.get(),
                |item| item.id,
                move |item: Memo<Item>| {
                    let renders = renders.clone();
                    component(move || {
                        let clicks = signal(0);
                        let id = item.get_untracked().id;
                        move |_, _| {
                            renders[id as usize].set(renders[id as usize].get() + 1);
                            let item = item.get();
                            let label = format!("row-{}-{}-{}", item.id, item.label, clicks.get());
                            div()
                                .id(("row", id))
                                .debug_selector(move || label.clone())
                                .h(px(20.))
                                .on_click(move |_, _, _| clicks.update(|c| *c += 1))
                        }
                    })
                },
            )
            .cached_rows(StyleRefinement::default().w_full().h(px(20.)));
            move |_, _| div().flex().flex_col().children(rows.render())
        })
    });
    let items = handle.get().unwrap();
    assert!(exists(cx, "row-2-item2-0"));

    click(cx, "row-2-item2-0");
    assert!(exists(cx, "row-2-item2-1"));

    items.update(|v| v.reverse());
    cx.run_until_parked();
    assert!(exists(cx, "row-2-item2-1"), "row state survives reordering");

    let before: Vec<u32> = renders.iter().map(Cell::get).collect();
    items.update(|v| v.iter_mut().find(|i| i.id == 3).unwrap().label = "edited".into());
    cx.run_until_parked();
    assert!(exists(cx, "row-3-edited-0"));
    let after: Vec<u32> = renders.iter().map(Cell::get).collect();
    assert!(after[3] > before[3], "edited row re-rendered");
    assert_eq!((after[1], after[2]), (before[1], before[2]), "other rows did not");
}

#[gpui::test]
fn shortcuts_fire_and_plain_keys_are_left_to_focused_inputs(cx: &mut TestAppContext) {
    let hits = Rc::new(Cell::new((0, 0)));
    let text: Rc<Cell<Option<Signal<String>>>> = Rc::default();
    let (hits2, text2) = (hits.clone(), text.clone());
    let cx = mount(cx, move || {
        component(move || {
            let (h1, h2) = (hits2.clone(), hits2.clone());
            shortcut("mod-k", move |_, _| h1.set((h1.get().0 + 1, h1.get().1)));
            shortcut("j", move |_, _| h2.set((h2.get().0, h2.get().1 + 1)));
            let value = signal(String::new());
            text2.set(Some(value));
            let show_input = signal(false);
            move |_, _| {
                div()
                    .size_full()
                    .child(
                        div()
                            .id("show")
                            .debug_selector(|| "show".into())
                            .size(px(20.))
                            .on_click(move |_, _, _| show_input.set(true)),
                    )
                    .children(show_input.get().then(|| text_input(value).autofocus()))
            }
        })
    });
    press(cx, if cfg!(target_os = "macos") { "cmd-k" } else { "ctrl-k" });
    press(cx, "j");
    assert_eq!(hits.get(), (1, 1));

    click(cx, "show");
    type_text(cx, "j");
    press(cx, "j");
    assert_eq!(hits.get().1, 1, "plain shortcut ignored while typing");
    assert!(text.get().unwrap().get_untracked().contains('j'));
}

#[gpui::test]
fn modal_closes_on_escape_and_ignores_clicks_inside(cx: &mut TestAppContext) {
    let handle: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let handle2 = handle.clone();
    let cx = mount(cx, move || {
        component(move || {
            let open = signal(true);
            handle2.set(Some(open));
            move |_, _| {
                div().size_full().child(modal(open, "Delete?", || {
                    div().debug_selector(|| "modal-body".into()).h(px(40.)).child("Sure?")
                }))
            }
        })
    });
    let open = handle.get().unwrap();
    assert!(exists(cx, "modal"));
    click(cx, "modal-body");
    assert!(open.get_untracked(), "click inside keeps it open");
    press(cx, "escape");
    assert!(!open.get_untracked());
    assert!(!exists(cx, "modal"));
}

#[gpui::test]
fn toasts_show_and_dismiss_on_click(cx: &mut TestAppContext) {
    let cx = mount_app(cx, || {
        component(|| {
            move |_, _| {
                div().size_full().child(
                    div().id("save").debug_selector(|| "save".into()).size(px(30.)).on_click(|_, _, _| {
                        toast::success("Saved");
                    }),
                )
            }
        })
    });
    click(cx, "save");
    let shown = toast::current();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].message.as_ref(), "Saved");
    let selector = sel(format!("toast-{}", shown[0].id));
    assert!(exists(cx, selector));
    // The toast stack is a cached view: toasts still sit at the window's
    // bottom-right corner, not at its top-left.
    let window = cx.debug_bounds("save").expect("painted").origin;
    let toast_at = cx.debug_bounds(selector).expect("toast painted");
    let viewport = cx.update(|window, _| window.viewport_size());
    assert!(
        f32::from(toast_at.origin.x) > f32::from(window.x) + f32::from(viewport.width) / 2.
            && f32::from(toast_at.origin.y) > f32::from(window.y) + f32::from(viewport.height) / 2.,
        "toast at {toast_at:?} in a {viewport:?} window"
    );
    click(cx, selector);
    assert!(toast::current().is_empty());
}

#[gpui::test]
fn checkbox_switch_segmented_and_select_write_their_signals(cx: &mut TestAppContext) {
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Size {
        S,
        M,
        L,
    }
    type Handles = (Signal<bool>, Signal<bool>, Signal<Size>, Signal<Size>);
    let handle: Rc<Cell<Option<Handles>>> = Rc::default();
    let handle2 = handle.clone();
    let cx = mount(cx, move || {
        component(move || {
            let (agree, dark, seg, sel) = (signal(false), signal(false), signal(Size::S), signal(Size::S));
            handle2.set(Some((agree, dark, seg, sel)));
            move |_, _| {
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(checkbox("agree", agree, "I agree"))
                    .child(switch("dark", dark))
                    .child(segmented("seg", seg, [(Size::S, "S"), (Size::M, "M"), (Size::L, "L")]))
                    .child(select(
                        "size",
                        sel,
                        vec![
                            (Size::S, "Small".into()),
                            (Size::M, "Medium".into()),
                            (Size::L, "Large".into()),
                        ],
                    ))
            }
        })
    });
    let (agree, dark, seg, sel) = handle.get().unwrap();
    click(cx, "agree");
    click(cx, "dark");
    click(cx, "seg-opt-2");
    assert!(!exists(cx, "size-item-1"), "dropdown starts closed");
    click(cx, "size");
    click(cx, "size-item-1");
    assert_eq!(
        (agree.get_untracked(), dark.get_untracked(), seg.get_untracked(), sel.get_untracked()),
        (true, true, Size::L, Size::M)
    );
    assert!(!exists(cx, "size-item-1"), "picking closes the dropdown");
}

#[gpui::test]
fn virtual_list_builds_only_visible_rows_and_tracks_changes(cx: &mut TestAppContext) {
    let built = Rc::new(Cell::new(0usize));
    let handle: Rc<Cell<Option<Signal<Vec<String>>>>> = Rc::default();
    let (built2, handle2) = (built.clone(), handle.clone());
    let cx = mount(cx, move || {
        component(move || {
            let rows = signal((0..100_000).map(|i| format!("r{i}")).collect::<Vec<_>>());
            handle2.set(Some(rows));
            let built = built2.clone();
            move |_, _| {
                let built = built.clone();
                div().size(px(400.)).child(
                    virtual_list("rows", rows, move |_, row: &String| {
                        built.set(built.get() + 1);
                        let s = row.clone();
                        div().h(px(20.)).debug_selector(move || s.clone()).child(row.clone())
                    })
                    .h_full(),
                )
            }
        })
    });
    assert!(exists(cx, "r0"));
    assert!(!exists(cx, "r5000"));
    assert!(built.get() < 200, "built {} rows", built.get());

    handle.get().unwrap().update(|r| r[0] = "changed".into());
    assert!(exists(cx, "changed"), "content changes re-render the list");
}

#[gpui::test]
fn variable_list_measures_rows_of_different_heights(cx: &mut TestAppContext) {
    let built = Rc::new(Cell::new(0usize));
    let rows: Rc<Cell<Option<Signal<Vec<u32>>>>> = Rc::default();
    let handle: Rc<Cell<Option<ListHandle>>> = Rc::default();
    let (built2, rows2, handle2) = (built.clone(), rows.clone(), handle.clone());
    let cx = mount(cx, move || {
        component(move || {
            // Row i is 10 px tall when even, 300 px when odd.
            let items = signal((0..10_000).collect::<Vec<u32>>());
            let list = ListHandle::new();
            rows2.set(Some(items));
            let h = list.clone();
            handle2.set(Some(h));
            let built = built2.clone();
            move |_, _| {
                let built = built.clone();
                div().size(px(400.)).child(
                    variable_list(items, &list, move |_, &n: &u32| {
                        built.set(built.get() + 1);
                        let height = if n % 2 == 0 { 10. } else { 300. };
                        div().h(px(height)).debug_selector(move || format!("v{n}")).child(n.to_string())
                    })
                    .h_full(),
                )
            }
        })
    });
    // 400 px shows rows 0..=2 (10 + 300 + 10), and row 3 starts in view.
    assert!(exists(cx, "v0") && exists(cx, "v2") && exists(cx, "v3"));
    assert!(!exists(cx, "v8"), "rows past the view aren't drawn");
    assert!(built.get() < 100, "built {} rows", built.get());

    let (items, list) = (rows.take().unwrap(), handle.take().unwrap());
    list.scroll_to_reveal(5000);
    cx.update(|window, _| window.refresh());
    assert!(exists(cx, "v5000"), "scrolls to a far row");

    items.update(|v| v.truncate(3));
    cx.run_until_parked();
    assert!(exists(cx, "v0"), "shrinking the list keeps it working");
    assert!(!exists(cx, "v5000"));
}

#[gpui::test]
fn variable_list_reveals_a_row_asked_for_before_the_list_has_rows(cx: &mut TestAppContext) {
    let cx = mount(cx, move || {
        component(move || {
            let items = signal((0..50).collect::<Vec<u32>>());
            let list = ListHandle::new();
            move |_, _| {
                // As a view that follows a current item does on its first
                // render: before variable_list has told GPUI about the rows.
                list.scroll_to_reveal(0);
                div().size(px(400.)).child(
                    variable_list(items, &list, |_, &n: &u32| {
                        div().h(px(100.)).debug_selector(move || format!("w{n}")).child(n.to_string())
                    })
                    .h_full(),
                )
            }
        })
    });
    assert!(exists(cx, "w0"), "the list starts at the row asked for, not at the end");
    assert!(!exists(cx, "w49"));
}

#[gpui::test]
fn component_props_stay_fresh_and_keep_instance_state(cx: &mut TestAppContext) {
    let handle: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let handle2 = handle.clone();
    fn badge(label: String) -> Component {
        component_props(label, |label: Signal<String>| {
            let clicks = signal(0);
            move |_, _| {
                let text = format!("badge-{}-{}", label.get(), clicks.get());
                div()
                    .id("badge")
                    .debug_selector(move || text.clone())
                    .size(px(20.))
                    .on_click(move |_, _, _| clicks.update(|c| *c += 1))
            }
        })
    }
    let cx = mount(cx, move || {
        component(move || {
            let n = signal(1u32);
            handle2.set(Some(n));
            move |_, _| div().size_full().child(badge(format!("v{}", n.get())))
        })
    });
    click(cx, "badge-v1-0");
    assert!(exists(cx, "badge-v1-1"));
    handle.get().unwrap().set(2);
    assert!(exists(cx, "badge-v2-1"), "new props, same instance state");
}

#[gpui::test]
fn select_options_update_and_escape_closes(cx: &mut TestAppContext) {
    let handle: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let handle2 = handle.clone();
    let cx = mount(cx, move || {
        component(move || {
            let more = signal(false);
            handle2.set(Some(more));
            let value = signal(1);
            move |_, _| {
                let mut options = vec![(1, "One".into()), (2, "Two".into())];
                if more.get() {
                    options.push((3, "Three".into()));
                }
                div().size_full().child(select("pick", value, options))
            }
        })
    });
    click(cx, "pick");
    assert!(exists(cx, "pick-item-1") && !exists(cx, "pick-item-2"));
    handle.get().unwrap().set(true);
    assert!(exists(cx, "pick-item-2"), "new options appear in the open dropdown");
    press(cx, "escape");
    assert!(!exists(cx, "pick-item-0"), "escape closes the dropdown");
}

#[gpui::test]
fn router_keeps_page_state_across_query_changes_but_not_paths(cx: &mut TestAppContext) {
    let nav: Rc<Cell<Option<Navigator>>> = Rc::default();
    let nav2 = nav.clone();
    let cx = mount(cx, move || {
        let nav3 = nav2.clone();
        Router::new()
            .initial("/p?tab=1")
            .route("/p", move |params| {
                nav3.set(Some(use_navigator()));
                let tab = params.query("tab").unwrap_or_default();
                component_props(tab, |tab: Signal<String>| {
                    let clicks = signal(0);
                    move |_, _| {
                        let text = format!("page-{}-{}", tab.get(), clicks.get());
                        div()
                            .id("page")
                            .debug_selector(move || text.clone())
                            .size(px(20.))
                            .on_click(move |_, _, _| clicks.update(|c| *c += 1))
                    }
                })
            })
            .route("/other", |_| div().debug_selector(|| "other".into()).size(px(20.)))
            .into_component()
    });
    let nav = nav.get().unwrap();
    click(cx, "page-1-0");
    nav.push("/p?tab=two%20words");
    assert!(exists(cx, "page-two words-1"), "query change keeps state; params decoded");
    nav.push("/other");
    assert!(exists(cx, "other"));
    nav.push("/p?tab=3");
    assert!(exists(cx, "page-3-0"), "leaving the path resets state");
}

#[gpui::test]
fn refetch_keeps_showing_old_data_while_refreshing(cx: &mut TestAppContext) {
    let calls = Rc::new(Cell::new(0));
    let handle: Rc<Cell<Option<Resource<u32>>>> = Rc::default();
    let (calls2, handle2) = (calls.clone(), handle.clone());
    let cx = mount(cx, move || {
        component(move || {
            let calls = calls2.clone();
            let data = resource(
                || (),
                move |_| {
                    calls.set(calls.get() + 1);
                    let n = calls.get();
                    async move { Ok::<_, String>(n) }
                },
            );
            handle2.set(Some(data));
            move |_, _| div().child(data.view(|| "loading", |n| format!("n={n}")))
        })
    });
    let data = handle.get().unwrap();
    cx.run_until_parked();
    assert_eq!(data.state(), AsyncState::Ready(1));
    data.refetch();
    assert_eq!(data.state(), AsyncState::Ready(1), "old value stays visible");
    assert!(data.refreshing());
    cx.run_until_parked();
    assert_eq!(data.state(), AsyncState::Ready(2));
    assert!(!data.refreshing());
}

#[derive(Clone)]
struct Tag(&'static str);

/// A row component with its own state that reads context, as a real row would.
fn counter_row(name: String) -> Component {
    component(move || {
        let tag = expect_context::<Tag>();
        let n = signal(0);
        move |_, _| {
            let shown = sel(format!("{name}-{}-{}", tag.0, n.get()));
            let inc = sel(format!("{name}-inc"));
            div().h(px(24.)).debug_selector(move || shown.into()).child(
                div()
                    .id(inc)
                    .debug_selector(move || inc.into())
                    .child("+")
                    .on_click(move |_, _, _| n.update(|n| *n += 1)),
            )
        }
    })
}

#[gpui::test]
fn virtual_list_rows_get_their_own_components_and_see_context(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        component(|| {
            provide_context(Tag("ctx"));
            let rows = signal(vec![0u32, 1, 2]);
            move |_, _| {
                div()
                    .size_full()
                    .child(virtual_list("rows", rows, |i, _| counter_row(format!("v{i}"))).h(px(200.)))
            }
        })
    });
    assert!(exists(cx, "v0-ctx-0") && exists(cx, "v1-ctx-0") && exists(cx, "v2-ctx-0"));
    click(cx, "v1-inc");
    assert!(exists(cx, "v1-ctx-1"), "the clicked row counts");
    assert!(exists(cx, "v0-ctx-0") && exists(cx, "v2-ctx-0"), "other rows keep their own state");
}

#[gpui::test]
fn two_for_each_lists_with_the_same_keys_keep_separate_rows(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        component(|| {
            provide_context(Tag("ctx"));
            let a = for_each(
                || vec![1u32, 2],
                |k| *k,
                |k: Memo<u32>| counter_row(format!("a{}", k.get_untracked())),
            );
            let b = for_each(
                || vec![1u32, 2],
                |k| *k,
                |k: Memo<u32>| counter_row(format!("b{}", k.get_untracked())),
            );
            move |_, _| div().size_full().children(a.render()).children(b.render())
        })
    });
    assert!(exists(cx, "a1-ctx-0") && exists(cx, "b1-ctx-0"), "both lists render their own rows");
    click(cx, "a1-inc");
    assert!(exists(cx, "a1-ctx-1") && exists(cx, "b1-ctx-0"));
}

#[gpui::test]
fn resource_refetches_on_source_only(cx: &mut TestAppContext) {
    let fetches: Rc<Cell<u32>> = Rc::default();
    let handle: Rc<Cell<Option<SignalPair>>> = Rc::default();
    let (fetches2, handle2) = (fetches.clone(), handle.clone());
    let cx = mount(cx, move || {
        component(move || {
            let id = signal(1u32);
            let other = signal(0u32);
            handle2.set(Some((id, other)));
            let fetches = fetches2.clone();
            let data = resource(
                move || id.get(),
                move |id| {
                    fetches.set(fetches.get() + 1);
                    let extra = other.get(); // read while building the future
                    async move { Ok::<_, String>(id + extra) }
                },
            );
            move |_, _| div().child(data.view(|| div().child("…"), |v| div().child(v.to_string())))
        })
    });
    let (id, other) = handle.get().unwrap();
    assert_eq!(fetches.get(), 1);
    other.set(5);
    ripplet::testing::settle(cx);
    assert_eq!(fetches.get(), 1, "a signal read by the fetcher isn't a dependency");
    id.set(2);
    ripplet::testing::settle(cx);
    assert_eq!(fetches.get(), 2, "a change of source refetches");
}

type SignalPair = (Signal<u32>, Signal<u32>);

#[gpui::test]
fn window_size_tracks_resizes(cx: &mut TestAppContext) {
    use std::cell::Cell;
    use std::rc::Rc;
    let seen: Rc<Cell<(f32, f32)>> = Rc::default();
    let record = seen.clone();
    let cx = mount_app(cx, move || {
        let record = record.clone();
        component(move || {
            let record = record.clone();
            move |_, _| {
                record.set(window_size());
                div().size_full()
            }
        })
    });
    ripplet::testing::settle(cx);
    let first = seen.get();
    assert!(first.0 > 0. && first.1 > 0., "{first:?}");
    cx.simulate_resize(gpui::size(px(640.), px(480.)));
    ripplet::testing::settle(cx);
    assert_eq!(seen.get(), (640., 480.));
}
