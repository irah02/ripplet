//! gpui-component widgets bound to Ripplet signals, both ways.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::reactive::Root;
use ripplet::testing::{click, drag, mount, settle, type_text};
use ripplet_gpui_component as gc;

#[derive(Clone, Copy)]
struct State {
    name: Signal<String>,
    volume: Signal<f32>,
    on: Signal<bool>,
    agree: Signal<bool>,
    size: Signal<u32>,
}

fn setup(cx: &mut TestAppContext) -> (&mut gpui::VisualTestContext, State) {
    cx.update(|cx| {
        ripplet::init(cx);
        gc::gpui_component::init(cx);
        gc::sync_theme(&ripplet::ui::Theme::dark(), cx);
    });
    let slot = Rc::new(RefCell::new(None));
    let s = slot.clone();
    let cx = mount(cx, move || {
        component(move || {
            let st = State {
                name: signal("Ada".to_string()),
                volume: signal(0.25f32),
                on: signal(false),
                agree: signal(false),
                size: signal(2u32),
            };
            *s.borrow_mut() = Some(st);
            move |_, _| {
                div()
                    .w(px(400.))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().debug_selector(|| "name".into()).child(gc::input(st.name)))
                    .child(div().debug_selector(|| "volume".into()).child(gc::slider(st.volume, 0.0..=1.0)))
                    .child(div().debug_selector(|| "on".into()).child(gc::switch("on", st.on)))
                    .child(div().debug_selector(|| "agree".into()).child(gc::checkbox("agree", st.agree)))
                    .child(gc::select(
                        st.size,
                        vec![(1, "Small".into()), (2, "Medium".into()), (3, "Large".into())],
                    ))
            }
        })
    });
    let st = slot.borrow().unwrap();
    (cx, st)
}

#[gpui::test]
fn input_writes_and_follows_its_signal(cx: &mut TestAppContext) {
    let (cx, st) = setup(cx);
    click(cx, "name");
    type_text(cx, "!");
    settle(cx);
    assert!(
        st.name.get_untracked().ends_with('!'),
        "typed text reaches the signal: {:?}",
        st.name.get_untracked()
    );

    // Setting the signal replaces the field's text; typing continues from it.
    st.name.set("Grace".into());
    settle(cx);
    click(cx, "name");
    type_text(cx, "?");
    settle(cx);
    let name = st.name.get_untracked();
    assert!(name.starts_with("Grace") || name.ends_with("Grace?") || name.contains("Grace"), "{name:?}");
    assert!(name.contains('?'), "{name:?}");
}

#[gpui::test]
fn switch_checkbox_and_slider_write_their_signals(cx: &mut TestAppContext) {
    let (cx, st) = setup(cx);
    click(cx, "on");
    assert!(st.on.get_untracked());
    click(cx, "agree");
    assert!(st.agree.get_untracked());
    // Set from outside: the widgets show it, and a click flips it back.
    st.on.set(false);
    settle(cx);
    click(cx, "on");
    assert!(st.on.get_untracked());

    drag(cx, "volume", (0.1, 0.5), (0.9, 0.5), 6);
    assert!(st.volume.get_untracked() > 0.6, "dragged right: {}", st.volume.get_untracked());
    st.volume.set(0.1);
    settle(cx);
    assert_eq!(st.volume.get_untracked(), 0.1, "the slider does not overwrite a value set from outside");
}

/// The menu opens at what the signal says, so one step down is the one after.
#[gpui::test]
fn select_follows_its_signal(cx: &mut TestAppContext) {
    let (_root, value) = Root::new(|| signal(3u32));
    let cx = show(cx, move || {
        gc::select(value, vec![(1, "One".into()), (2, "Two".into()), (3, "Three".into()), (4, "Four".into())])
    });
    value.set(2);
    settle(cx);
    assert_eq!(value.get_untracked(), 2, "showing it doesn't write another value back");
    click(cx, "it");
    settle(cx);
    for key in ["down", "enter"] {
        cx.simulate_keystrokes(key);
        settle(cx);
    }
    assert_eq!(value.get_untracked(), 3);
}

#[gpui::test]
fn a_slider_without_a_step_has_a_hundred(cx: &mut TestAppContext) {
    let (_root, value) = Root::new(|| signal(0f32));
    let cx = show(cx, move || gc::slider(value, 0.0..=1.0));
    drag(cx, "it", (0.1, 0.5), (0.5, 0.5), 6);
    assert!((0.3..0.7).contains(&value.get_untracked()), "{}", value.get_untracked());
}

#[gpui::test]
fn sync_theme_reaches_the_component_tokens(cx: &mut TestAppContext) {
    let (cx, _) = setup(cx);
    let accent = ripplet::ui::Theme::dark().accent;
    cx.update(|_, cx| {
        let theme = gc::gpui_component::Theme::global(cx);
        assert_eq!(theme.colors.primary, accent);
        assert_eq!(theme.tokens.primary.color, accent, "the tokens components read follow the colours");
    });
}

/// Mounts `view` after the usual start.
fn show<E: IntoElement + 'static>(
    cx: &mut TestAppContext,
    view: impl Fn() -> E + 'static,
) -> &mut gpui::VisualTestContext {
    cx.update(|cx| {
        ripplet::init(cx);
        gc::gpui_component::init(cx);
    });
    mount(cx, move || {
        component(move || {
            move |_, _| div().debug_selector(|| "it".into()).w(px(400.)).h(px(40.)).child(view())
        })
    })
}

#[gpui::test]
fn a_slider_follows_a_new_range(cx: &mut TestAppContext) {
    let (_root, (value, max)) = Root::new(|| (signal(5f32), signal(10f32)));
    let cx = show(cx, move || gc::slider(value, 0.0..=max.get()));
    drag(cx, "it", (0.1, 0.5), (0.99, 0.5), 6);
    assert!((value.get_untracked() - 9.9).abs() < 0.05, "{}", value.get_untracked());
    max.set(200.);
    settle(cx);
    drag(cx, "it", (0.1, 0.5), (0.99, 0.5), 6);
    assert!(value.get_untracked() > 150., "{}", value.get_untracked());
}

#[gpui::test]
fn a_slider_whose_value_is_no_number_still_drags(cx: &mut TestAppContext) {
    let (_root, value) = Root::new(|| signal(f32::NAN));
    let cx = show(cx, move || gc::slider(value, 0.0..=10.0));
    drag(cx, "it", (0.1, 0.5), (0.99, 0.5), 6);
    assert!((value.get_untracked() - 9.9).abs() < 0.05, "{}", value.get_untracked());
}

#[gpui::test]
fn a_select_chooses_among_its_new_options(cx: &mut TestAppContext) {
    let (_root, (value, more)) = Root::new(|| (signal(1u32), signal(false)));
    let cx = show(cx, move || {
        let few = vec![(1, "One".into()), (2, "Two".into())];
        let many = vec![(7, "Seven".into()), (8, "Eight".into()), (9, "Nine".into())];
        gc::select(value, if more.get() { many } else { few })
    });
    let choose = |cx: &mut gpui::VisualTestContext| {
        click(cx, "it");
        settle(cx);
        for key in ["down", "enter"] {
            cx.simulate_keystrokes(key);
            settle(cx);
        }
        value.get_untracked()
    };
    assert_eq!(choose(cx), 2);
    more.set(true);
    settle(cx);
    assert_eq!(value.get_untracked(), 2, "not an option any more, but not ours to change");
    assert_eq!(choose(cx), 7);
    assert_eq!(choose(cx), 8);
    value.set(7);
    settle(cx);
    assert_eq!(choose(cx), 8, "from the value set elsewhere");
}

#[gpui::test]
fn an_edit_to_a_field_that_is_going_away_is_ignored(cx: &mut TestAppContext) {
    let (root, value) = Root::new(|| signal("a".to_string()));
    let (_keep, shown) = Root::new(|| signal(true));
    let cx =
        show(
            cx,
            move || if shown.get() { gc::input(value).into_any_element() } else { div().into_any_element() },
        );
    click(cx, "it");
    type_text(cx, "b");
    assert!(value.get_untracked().contains('b'));
    cx.update(|window, cx| {
        shown.set(false);
        drop(root);
        window.dispatch_keystroke(gpui::Keystroke::parse("c").unwrap(), cx);
    });
    settle(cx);
}
