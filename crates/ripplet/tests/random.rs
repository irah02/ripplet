//! Random actions, compared with the simplest thing that is right.

use gpui::TestAppContext;
use ripplet::dock::DockZone;
use ripplet::prelude::*;
use ripplet::testing::{mount, press, settle};

struct Dice(u64);

impl Dice {
    fn new(seed: u64) -> Self {
        Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }
}

const PANELS: [&str; 6] = ["a", "b", "c", "d", "e", "f"];
const ZONES: [DockZone; 5] =
    [DockZone::Center, DockZone::Left, DockZone::Right, DockZone::Top, DockZone::Bottom];

/// Every group's panels, and which is in front.
fn groups(layout: &DockLayout) -> Vec<(Vec<String>, usize)> {
    match layout {
        DockLayout::Tabs { panels, active } => vec![(panels.clone(), *active)],
        DockLayout::Split { first, second, .. } => [groups(first), groups(second)].concat(),
    }
}

/// A group is never empty unless it is the only one, and one of its panels is in front.
fn sound(layout: &DockLayout, context: &str) {
    let all = groups(layout);
    for (panels, active) in &all {
        assert!(!panels.is_empty() || all.len() == 1, "{context}: an empty group in {layout:?}");
        assert!(*active < panels.len().max(1), "{context}: nothing in front in {layout:?}");
    }
    let mut names = layout.panels();
    let count = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), count, "{context}: a panel twice in {layout:?}");
}

#[test]
fn panels_are_never_lost_or_doubled() {
    for seed in 1..400 {
        let mut dice = Dice::new(seed);
        let mut layout = DockLayout::columns(
            0.3,
            DockLayout::tabs(["a", "b"]),
            DockLayout::rows(0.5, DockLayout::tabs(["c"]), DockLayout::tabs(["d"])),
        );
        let mut model: Vec<&str> = vec!["a", "b", "c", "d"];
        for step in 0..120 {
            let panel = PANELS[dice.below(6)];
            let context = format!("{seed}.{step} {panel}");
            match dice.below(6) {
                0 => {
                    assert_eq!(layout.close(panel), model.contains(&panel), "{context}");
                    model.retain(|p| *p != panel);
                }
                1 => {
                    layout.show(panel);
                    assert!(layout.is_front(panel), "{context}: {layout:?}");
                    if !model.contains(&panel) {
                        model.push(panel);
                    }
                }
                _ => {
                    let (target, zone) = (PANELS[dice.below(6)], ZONES[dice.below(5)]);
                    let before = layout.clone();
                    if layout.place(panel, target, zone) {
                        assert!(model.contains(&target), "{context}");
                        assert!(layout.is_front(panel), "{context} on {target} {zone:?}: {layout:?}");
                        if !model.contains(&panel) {
                            model.push(panel);
                        }
                    } else {
                        assert_eq!(layout, before, "{context} on {target} {zone:?}: changed nothing?");
                    }
                }
            }
            sound(&layout, &context);
            let mut has = layout.panels();
            has.sort();
            model.sort();
            assert_eq!(has, model, "{context}");
        }
    }
}

/// A saved layout may have been written by another version, or by hand.
fn odd_layout(dice: &mut Dice, depth: usize) -> DockLayout {
    if depth == 0 || dice.below(3) == 0 {
        let count = dice.below(4);
        let panels = (0..count).map(|_| PANELS[dice.below(6)].to_string()).collect();
        return DockLayout::Tabs { panels, active: [0, 1, 7, usize::MAX][dice.below(4)] };
    }
    DockLayout::Split {
        vertical: dice.below(2) == 0,
        at: [0.5, 0., 1., -3., 1e30, 0.01][dice.below(6)],
        first: Box::new(odd_layout(dice, depth - 1)),
        second: Box::new(odd_layout(dice, depth - 1)),
    }
}

#[gpui::test]
fn any_saved_layout_can_be_shown_and_used(cx: &mut TestAppContext) {
    let held: std::rc::Rc<std::cell::Cell<Option<Dock>>> = Default::default();
    let give = held.clone();
    let cx = mount(cx, move || {
        component(move || {
            let panels = Dock::new(signal(DockLayout::tabs(["a"])));
            give.set(Some(panels));
            move |_, _| {
                div().w(px(600.)).h(px(400.)).child(
                    dock("d", panels, |name| {
                        div().id(SharedString::from(format!("in-{name}"))).child(name.to_string())
                    })
                    .closable(),
                )
            }
        })
    });
    let panels = held.get().unwrap();
    for seed in 1..150 {
        let mut dice = Dice::new(seed);
        let layout = odd_layout(&mut dice, 3);
        println!("{seed} {layout:?}");
        panels.layout().set(layout.clone());
        settle(cx);
        ripplet::testing::screen_reader(cx);
        for key in ["tab", "right", "left", "end", "home", "delete", "tab", "enter"] {
            press(cx, key);
        }
        for panel in PANELS {
            panels.show(panel);
            settle(cx);
            assert!(panels.layout().get_untracked().is_front(panel), "{seed} {panel}: {layout:?}");
            ripplet::testing::screen_reader(cx);
        }
        for panel in PANELS {
            panels.close(panel);
            settle(cx);
            assert!(!panels.layout().get_untracked().contains(panel), "{seed} {panel}");
        }
    }
    assert_eq!(ripplet::testing::warnings(), Vec::<String>::new());
}

/// The model of an undo history: every state there was.
#[gpui::test]
fn undo_goes_back_through_every_state(cx: &mut TestAppContext) {
    mount(cx, || {
        component(|| {
            for seed in 1..300 {
                let mut dice = Dice::new(seed);
                let history = UndoHistory::new();
                let values: Vec<Signal<i64>> = (0..3).map(|_| history.track(signal(0))).collect();
                let now = || values.iter().map(|v| v.get_untracked()).collect::<Vec<_>>();
                let (mut past, mut future) = (Vec::<Vec<i64>>::new(), Vec::<Vec<i64>>::new());
                // The key of the run that the last step can still take changes of.
                let mut run: Option<usize> = None;
                for step in 0..150 {
                    let context = format!("{seed}.{step}");
                    let before = now();
                    let which = values[dice.below(3)];
                    let to = dice.below(4) as i64;
                    match dice.below(10) {
                        0..=2 => {
                            history.transact("set", || which.set(to));
                            if now() != before {
                                past.push(before);
                                future.clear();
                                run = None;
                            } else {
                                // It changed nothing, but still ends a run.
                                run = None;
                            }
                        }
                        3..=5 => {
                            let key = dice.below(2);
                            history.transact_merging(format!("k{key}"), "drag", || which.set(to));
                            if run == Some(key) {
                                // Part of the step before.
                            } else if now() != before {
                                past.push(before);
                                future.clear();
                                run = Some(key);
                            } else {
                                run = None;
                            }
                        }
                        6 | 7 => {
                            let could = history.undo();
                            assert_eq!(could, !past.is_empty(), "{context} undo");
                            if let Some(state) = past.pop() {
                                future.push(before);
                                assert_eq!(now(), state, "{context} undo");
                                run = None;
                            }
                        }
                        8 => {
                            let could = history.redo();
                            assert_eq!(could, !future.is_empty(), "{context} redo");
                            if let Some(state) = future.pop() {
                                past.push(before);
                                assert_eq!(now(), state, "{context} redo");
                                run = None;
                            }
                        }
                        _ => {
                            history.seal();
                            run = None;
                        }
                    }
                    assert_eq!(history.can_undo(), !past.is_empty(), "{context}");
                    assert_eq!(history.can_redo(), !future.is_empty(), "{context}");
                    assert_eq!(history.steps().len(), past.len(), "{context}");
                }
            }
            |_, _| div()
        })
    });
}

/// Cut short, overwritten or edited by hand: the app starts, with what can be
/// read or its defaults, and what it then saves can be read again.
#[gpui::test]
fn damaged_state_files_do_no_harm(cx: &mut TestAppContext) {
    mount(cx, || {
        component(|| {
            let dir = std::env::temp_dir().join(format!("ripplet-damaged-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let layout = DockLayout::columns(0.4, DockLayout::tabs(["a", "b"]), DockLayout::tabs(["c"]));
            let good = serde_json::to_vec(&serde_json::json!({
                "layout": layout, "name": "Anna é漢", "size": 12.5, "list": [1, 2, 3], "other": { "x": null },
            }))
            .unwrap();
            for seed in 1..400 {
                let mut dice = Dice::new(seed);
                let mut bytes = good.clone();
                for _ in 0..1 + dice.below(4) {
                    let at = dice.below(bytes.len().max(1));
                    match dice.below(5) {
                        0 => bytes.truncate(at),
                        1 if !bytes.is_empty() => bytes[at] = dice.below(256) as u8,
                        2 if !bytes.is_empty() => bytes[at] = b"0123456789[]{}\",:-e."[dice.below(20)],
                        3 => bytes.insert(at.min(bytes.len()), b"[{\"9"[dice.below(4)]),
                        _ if !bytes.is_empty() => drop(bytes.remove(at)),
                        _ => {}
                    }
                }
                let path = dir.join(format!("{seed}.json"));
                std::fs::write(&path, &bytes).unwrap();
                ripplet::persist::set_location(&path);
                let (root, _) = ripplet::reactive::Root::new(|| {
                    let layout = persisted("layout", DockLayout::tabs(["a"]));
                    let name = persisted("name", String::new());
                    let _ = (persisted("size", 1f32), persisted("list", Vec::<u8>::new()));
                    layout.update(|l| l.show("b"));
                    name.set(format!("seed {seed}"));
                });
                ripplet::persist::flush();
                let back: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap())
                    .unwrap_or_else(|e| panic!("{seed}: {e}"));
                assert_eq!(back["name"], format!("seed {seed}"));
                drop(root);
            }
            ripplet::persist::set_location(dir.join("none.json"));
            let _ = std::fs::remove_dir_all(&dir);
            |_, _| div()
        })
    });
}

/// Rows come, go and are sorted while a cell is edited: what is typed goes to
/// the row it was typed in, or nowhere if that is gone.
#[gpui::test]
fn a_grid_edit_reaches_its_own_row(cx: &mut TestAppContext) {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    type Row = (u32, String);
    type Held = (Signal<Vec<Row>>, DataGrid<Row>);
    let held: Rc<RefCell<Option<Held>>> = Default::default();
    // The row an edit reached, and its text.
    let set: Rc<RefCell<Vec<(u32, String)>>> = Default::default();
    let (give, log) = (held.clone(), set.clone());
    let cx = mount(cx, move || {
        component(move || {
            let rows = signal(Vec::<Row>::new());
            let log = log.clone();
            let grid = DataGrid::new(
                rows,
                [
                    Column::new("Number", |r: &Row| r.0.to_string()).sort_by(|a: &Row, b| a.0.cmp(&b.0)),
                    Column::new("Name", |r: &Row| r.1.clone()).sortable().editable(move |row, text| {
                        log.borrow_mut().push((rows.with_untracked(|r| r[row].0), text.clone()));
                        rows.update(|r| r[row].1 = text);
                    }),
                ],
            );
            *give.borrow_mut() = Some((rows, grid.clone()));
            move |_, _| div().w(px(500.)).h(px(300.)).child(grid.view("g"))
        })
    });
    cx.update(|window, _| window.activate_window());
    settle(cx);
    let (rows, grid) = held.borrow().clone().unwrap();
    let reached = Cell::new(0);
    for seed in 1..120 {
        let mut dice = Dice::new(seed);
        let mut next = 5u32;
        rows.set((0..5).map(|i| (i, ["x", "y", "z"][dice.below(3)].to_string())).collect());
        settle(cx);
        ripplet::testing::click(cx, "g-head-1");
        for step in 0..12 {
            let context = format!("{seed}.{step}");
            let count = rows.with_untracked(Vec::len);
            if count == 0 {
                break;
            }
            let row = dice.below(count);
            let id = rows.with_untracked(|r| r[row].0);
            grid.select(row, 1);
            settle(cx);
            press(cx, "down");
            let Some((at, 1)) = grid.selected().get_untracked() else { panic!("{context}: no cell") };
            let id = if at == row { id } else { rows.with_untracked(|r| r[at].0) };
            set.borrow_mut().clear();
            press(cx, "f2");
            ripplet::testing::type_text(cx, "new");
            for _ in 0..dice.below(4) {
                rows.update(|r| match dice.below(5) {
                    0 | 1 => {
                        let to = dice.below(r.len() + 1);
                        r.insert(to, (next, "y".into()));
                        next += 1;
                    }
                    2 if !r.is_empty() => drop(r.remove(dice.below(r.len()))),
                    3 => r.reverse(),
                    _ => grid.sort().set(Some(ripplet::grid::GridSort {
                        column: dice.below(2),
                        descending: dice.below(2) == 0,
                    })),
                });
                settle(cx);
            }
            let there = rows.with_untracked(|r| r.iter().any(|r| r.0 == id));
            press(cx, "enter");
            settle(cx);
            match &set.borrow()[..] {
                [] => assert!(!there, "{context}: row {id} is there, but the text was lost"),
                [(to, text)] => {
                    // Only one that took its very place, with the same text, can't be told from it.
                    let replaced = !there && rows.with_untracked(Vec::len) == count;
                    assert!(*to == id || replaced, "{context}: {to} instead of {id} was changed to {text}");
                    reached.set(reached.get() + 1);
                }
                more => panic!("{context}: saved more than once: {more:?}"),
            }
            press(cx, "escape");
            ripplet::testing::screen_reader(cx);
        }
    }
    assert!(reached.get() > 300, "only {} edits were saved", reached.get());
}

/// The row being read stays where it is, whatever changes around it.
#[gpui::test]
fn a_feed_keeps_the_place_being_read(cx: &mut TestAppContext) {
    type Row = (u32, u32); // its key, and its height in lines
    let given = std::rc::Rc::new(std::cell::Cell::new(None::<(Signal<Vec<Row>>, Feed<Row, u32>)>));
    let give = given.clone();
    let cx = mount(cx, move || {
        component(move || {
            let rows = signal((0..60).map(|i| (i, 1 + i % 4)).collect::<Vec<Row>>());
            let log = feed(
                move || rows.get(),
                |r| r.0,
                |&(key, lines)| div().h(px(20. * lines as f32)).debug_selector(move || format!("m{key}")),
            );
            give.set(Some((rows, log.clone())));
            move |_, _| div().size(px(400.)).child(log.render().size_full())
        })
    });
    let (rows, log) = given.take().unwrap();
    let mut dice = Dice::new(9);
    let mut next = 60;
    for step in 0..300 {
        let before = rows.get_untracked();
        // With enough after it that it can be at the top.
        let read = before[dice.below(before.len() - 40)].0;
        cx.update(|_, _| log.scroll_to_key(&read));
        settle(cx);
        let selector: &'static str = format!("m{read}").leak();
        let place = cx.debug_bounds(selector).expect("scrolled to").top();
        let mut done = Vec::new();
        cx.update(|_, _| {
            rows.update(|rows| {
                for _ in 0..1 + dice.below(4) {
                    let at = dice.below(rows.len());
                    let what = dice.below(5);
                    match what {
                        0 => rows[at].1 = 1 + rows[at].1 % 4,
                        1 | 2 => {
                            rows.insert(at, (next, 2));
                            next += 1;
                        }
                        3 => {
                            rows.push((next, 1));
                            next += 1;
                        }
                        _ if rows[at].0 != read && rows.len() > 55 => drop(rows.remove(at)),
                        _ => {}
                    }
                    done.push((what, at));
                }
            })
        });
        cx.run_until_parked();
        let now = cx.debug_bounds(selector).map(|b| b.top());
        assert_eq!(now, Some(place), "step {step}: row {read} moved after {done:?}");
    }
}

/// Whatever is done to a viewport, some of its content is in it.
#[gpui::test]
fn a_viewport_never_loses_its_content(cx: &mut TestAppContext) {
    let given = std::rc::Rc::new(std::cell::Cell::new(None::<Viewport>));
    let give = given.clone();
    let cx = mount(cx, move || {
        component(move || {
            let view = Viewport::new(2000., 1000.);
            give.set(Some(view));
            move |_, _| div().size_full().child(viewport("v", view, |_| div()))
        })
    });
    let view = given.get().unwrap();
    let mut dice = Dice::new(4);
    let mut content = (2000., 1000.);
    for step in 0..1500 {
        let mut any = |n: usize| dice.below(n) as f32;
        let what = any(7) as usize;
        match what {
            0 => view.pan(any(6000) - 3000., any(6000) - 3000.),
            1 => view.set_zoom(any(400) / 100.),
            2 => view.zoom_around(any(800) / 100., gpui::point(px(any(900)), px(any(700)))),
            3 => view.center_on(any(4000) - 1000., any(2000) - 500.),
            4 => view.reveal(any(2000), any(1000), any(500), any(500)),
            5 => {
                content = (1. + any(3000), 1. + any(3000));
                cx.update(|_, _| view.set_content_size(content.0, content.1));
            }
            _ => cx.simulate_resize(gpui::size(px(100. + any(1200)), px(100. + any(900)))),
        }
        settle(cx);
        let (x, y, w, h) = view.map().visible();
        let inside = x < content.0 && y < content.1 && x + w > 0. && y + h > 0.;
        assert!(inside, "step {step}, {what}: {:?} of {content:?}", (x, y, w, h));
    }
}
