//! `testing::trace`: what each step of a headless test makes the app do.

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{click, mount, trace};

fn label(n: Memo<i32>) -> Component {
    component(move || move |_, _| div().child(n.get().to_string()))
}

/// `inc` changes the parity each time; `same` writes an equal value.
fn counter() -> Component {
    component(|| {
        let count = signal(1);
        let half = derived_with_previous(move |_| count.get() / 2);
        effect(move || {
            count.get();
        });
        move |_, _| {
            div()
                .child(
                    div()
                        .id("inc")
                        .debug_selector(|| "inc".into())
                        .size_8()
                        .on_click(move |_, _, _| count.update(|n| *n += 1)),
                )
                .child(
                    div()
                        .id("same")
                        .debug_selector(|| "same".into())
                        .size_8()
                        .on_click(move |_, _, _| count.set(count.get_untracked())),
                )
                .child(label(half))
        }
    })
}

#[gpui::test]
fn each_step_has_the_work_it_caused(cx: &mut TestAppContext) {
    let trace = trace();
    let cx = mount(cx, counter);
    let opened = trace.work();
    assert_eq!((opened.mounts, opened.renders, opened.effects, opened.writes), (2, 2, 1, 0));

    click(cx, "inc"); // 1 → 2: the half changes
    let changed = trace.work() - opened;
    assert_eq!((changed.writes, changed.memos, changed.effects, changed.needed_renders()), (1, 1, 1, 1));

    let before = trace.work();
    click(cx, "inc"); // 2 → 3: it doesn't
    let unchanged = trace.work() - before;
    assert_eq!(
        (unchanged.writes, unchanged.memos, unchanged.effects, unchanged.needed_renders()),
        (1, 1, 1, 0)
    );

    let before = trace.work();
    click(cx, "same");
    let same = trace.work() - before;
    assert_eq!((same.writes, same.memos, same.effects, same.needed_renders()), (0, 0, 0, 0));

    let steps = trace.steps();
    let names: Vec<_> = steps.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["mount", "click(inc)", "click(inc)", "click(same)"]);
    assert_eq!(steps[1].work, changed);
    let text = trace.to_string();
    println!("{text}");
    assert!(steps[2].to_string().contains("(unchanged)"), "{text}");
    assert!(text.contains("── click(inc): 1 write, 1 memo, 1 effect, "), "{text}");
    assert!(text.contains("write   i32 "), "{text}");
    assert!(steps[3].to_string().contains(" (wasted)"), "{text}");
}

#[gpui::test]
fn work_nests_under_what_caused_it_and_folds_when_alike(cx: &mut TestAppContext) {
    let trace = trace();
    let cx = mount(cx, || {
        component(|| {
            let (from, to) = (signal(0), signal(0));
            effect(move || to.set(from.get()));
            for _ in 0..3 {
                effect(move || {
                    from.get();
                });
            }
            command::register(Command::new("bump", "Bump").run(move || from.set(1)));
            move |_, _| div().child(to.get().to_string())
        })
    });
    let before = trace.work();
    cx.update(|_, _| command::run("bump", Args::new())).unwrap();
    ripplet::testing::settle(cx);
    let work = trace.work() - before;
    assert_eq!((work.commands, work.writes, work.effects, work.needed_renders()), (1, 2, 4, 1));
    let steps = trace.steps();
    assert_eq!(steps[1].name, "(outside a step)");
    let text = steps[1].to_string();
    println!("{text}");
    let lines: Vec<_> = text.lines().collect();
    assert!(lines[1].starts_with("   command bump"), "{text}");
    assert!(lines[2].starts_with("     write"), "{text}");
    assert!(lines[3].starts_with("     effect"), "{text}");
    assert!(lines[4].starts_with("       write"), "{text}");
    assert!(lines[5].starts_with("     effect") && lines[5].contains(" ×3"), "{text}");
}

#[gpui::test]
fn recording_stops_with_the_trace(cx: &mut TestAppContext) {
    let first = trace();
    let cx = mount(cx, counter);
    drop(first);
    click(cx, "inc");
    let second = trace();
    assert_eq!(second.work(), Default::default());
    assert!(second.steps().is_empty());
}

/// The line number of the only line here that contains `text` (and isn't the
/// one asking).
fn line(text: &str) -> String {
    let mut lines = include_str!("trace.rs")
        .lines()
        .enumerate()
        .filter(|(_, l)| l.contains(text) && !l.contains("line("));
    let (n, _) = lines.next().expect("no such line");
    assert!(lines.next().is_none(), "several lines contain {text}");
    format!("{}:{}", file!(), n + 1)
}

/// From a click through a command, an effect and a memo to one component.
#[gpui::test]
fn why_follows_a_render_back_to_the_click_and_the_line(cx: &mut TestAppContext) {
    fn total(sum: Memo<i32>) -> Component {
        component(move || move |_, _| div().child(sum.get().to_string())) // the total
    }
    let trace = trace();
    let cx = mount(cx, || {
        component(|| {
            let quantity = signal(1); // the quantity
            let copy = signal(1); // the copy
            let sum = derived_with_previous(move |_| copy.get() * 20); // the sum
            effect(move || copy.set(quantity.get())); // the effect
            command::register(Command::new("cart.add", "Add").run(move || {
                quantity.update(|q| *q += 1); // the write
            }));
            move |_, _| {
                div()
                    .child(
                        div()
                            .id("add")
                            .debug_selector(|| "add".into())
                            .size_8()
                            .on_click(|_, _, _| command::trigger("cart.add", Args::new())),
                    )
                    .child(total(sum))
            }
        })
    });
    let total = line("// the total");
    assert!(trace.why(&total).ends_with("in mount\n"), "a first render: {}", trace.why(&total));
    click(cx, "add");
    let expected = format!(
        "render {total}\n  because memo i32 {} changed\n  because signal i32 {} was set at {}\n  \
         written by effect {}\n  because signal i32 {} was set at {}\n  written by command cart.add\n  in click(add)\n",
        line("// the sum"),
        line("// the copy"),
        line("// the effect"),
        line("// the effect"),
        line("// the quantity"),
        line("// the write"),
    );
    assert_eq!(trace.why(&total), expected);
    assert_eq!(trace.why("no such thing"), "nothing matching `no such thing` ran\n");
}

/// Of several changes, the one that made it run is named, and a redraw that
/// nothing asked for says so.
#[gpui::test]
fn why_names_the_right_change(cx: &mut TestAppContext) {
    let trace = trace();
    let signals = std::rc::Rc::new(std::cell::Cell::new(None));
    let out = signals.clone();
    let cx = mount(cx, move || {
        component(move || {
            let (a, b) = (signal(1u8), signal(1u16));
            let odd = derived_with_previous(move |_| a.get() % 2 == 1);
            effect(move || {
                odd.get();
                b.get();
            });
            out.set(Some((a, b)));
            move |_, _| div()
        })
    });
    let (a, b) = signals.get().unwrap();
    // `a` changes but `odd` doesn't, so `b` is why the effect ran.
    batch(|| {
        a.set(3);
        b.set(2);
    });
    let why = trace.why("effect");
    assert!(why.contains("because signal u16"), "{why}");
    b.set(3);
    a.set(4);
    let why = trace.why("effect");
    assert!(why.contains("because memo bool"), "{why}");
    assert!(why.contains("because signal u8"), "{why}");
    ripplet::testing::settle(cx);
    cx.simulate_resize(gpui::size(px(300.), px(300.)));
    let render = trace.why("render");
    assert!(!render.contains("because"), "nothing it reads ever changed: {render}");
}
