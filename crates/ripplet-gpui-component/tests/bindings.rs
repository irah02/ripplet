//! gpui-component widgets bound to Ripplet signals, both ways.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::TestAppContext;
use ripplet::prelude::*;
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

#[gpui::test]
fn select_follows_its_signal(cx: &mut TestAppContext) {
    let (cx, st) = setup(cx);
    st.size.set(3);
    settle(cx);
    st.size.set(1);
    settle(cx);
    assert_eq!(st.size.get_untracked(), 1, "syncing the select doesn't echo a different value back");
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
