//! `text_area` and the shared editor: newlines, submit modes, vertical
//! movement, auto-grow, undo/redo and word motions.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{TestAppContext, VisualTestContext};
use ripplet::prelude::*;
use ripplet::testing::{mount, press, settle, type_text};

const MOD: &str = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
const WORD: &str = if cfg!(target_os = "macos") { "alt" } else { "ctrl" };

struct Field {
    value: Signal<String>,
    submitted: Rc<RefCell<Vec<String>>>,
}

fn mount_area(
    cx: &mut TestAppContext,
    configure: impl Fn(TextArea) -> TextArea + 'static,
) -> (&mut VisualTestContext, Field) {
    let slot: Rc<Cell<Option<Signal<String>>>> = Rc::default();
    let submitted: Rc<RefCell<Vec<String>>> = Rc::default();
    let (s, sub) = (slot.clone(), submitted.clone());
    let cx = mount(cx, move || {
        component(move || {
            let value = signal(String::new());
            s.set(Some(value));
            let sub = sub.clone();
            let configure = Rc::new(configure);
            move |_, _| {
                let sub = sub.clone();
                div().w(px(300.)).child(div().debug_selector(|| "area".into()).child(
                    configure(text_area(value).autofocus()).on_submit(move |t| sub.borrow_mut().push(t)),
                ))
            }
        })
    });
    (cx, Field { value: slot.get().unwrap(), submitted })
}

fn height(cx: &mut VisualTestContext) -> f32 {
    settle(cx);
    f32::from(cx.debug_bounds("area").expect("area painted").size.height)
}

#[gpui::test]
fn enter_inserts_newlines_and_mod_enter_submits(cx: &mut TestAppContext) {
    let (cx, f) = mount_area(cx, |a| a);
    type_text(cx, "hello");
    press(cx, "enter");
    type_text(cx, "world");
    assert_eq!(f.value.get_untracked(), "hello\nworld");
    press(cx, &format!("{MOD}-enter"));
    assert_eq!(*f.submitted.borrow(), vec!["hello\nworld".to_string()]);
}

#[gpui::test]
fn submit_on_enter_sends_and_shift_enter_breaks_the_line(cx: &mut TestAppContext) {
    let (cx, f) = mount_area(cx, |a| a.submit_on_enter());
    type_text(cx, "line one");
    press(cx, "shift-enter");
    type_text(cx, "line two");
    press(cx, "enter");
    assert_eq!(*f.submitted.borrow(), vec!["line one\nline two".to_string()]);
}

#[gpui::test]
fn grows_with_content_between_min_and_max_rows(cx: &mut TestAppContext) {
    let (cx, f) = mount_area(cx, |a| a.rows(1, 3));
    let one = height(cx);
    f.value.set("a\nb".into());
    let two = height(cx);
    assert!(two > one, "two rows ({two}) taller than one ({one})");
    f.value.set("a\nb\nc\nd\ne\nf".into());
    let capped = height(cx);
    f.value.set("a\nb\nc".into());
    assert_eq!(capped, height(cx), "stops growing at max rows");
}

#[gpui::test]
fn up_and_down_move_between_lines(cx: &mut TestAppContext) {
    let (cx, f) = mount_area(cx, |a| a);
    type_text(cx, "first");
    press(cx, "enter");
    type_text(cx, "second");
    press(cx, "up");
    type_text(cx, "X");
    let v = f.value.get_untracked();
    let (top, bottom) = v.split_once('\n').unwrap();
    assert!(top.contains('X'), "typed on the first line: {v:?}");
    assert_eq!(bottom, "second");
    press(cx, "down");
    press(cx, "end");
    type_text(cx, "!");
    assert!(f.value.get_untracked().ends_with("second!"));
}

#[gpui::test]
fn undo_and_redo_whole_words(cx: &mut TestAppContext) {
    let (cx, f) = mount_area(cx, |a| a);
    type_text(cx, "hello");
    type_text(cx, " ");
    type_text(cx, "world");
    press(cx, &format!("{MOD}-z"));
    assert_eq!(f.value.get_untracked(), "hello ");
    press(cx, &format!("{MOD}-z"));
    assert_eq!(f.value.get_untracked(), "hello");
    press(cx, &format!("{MOD}-shift-z"));
    assert_eq!(f.value.get_untracked(), "hello ");
    // A new edit drops the redo branch.
    type_text(cx, "there");
    press(cx, &format!("{MOD}-shift-z"));
    assert_eq!(f.value.get_untracked(), "hello there");
}

#[gpui::test]
fn word_motions_and_word_delete(cx: &mut TestAppContext) {
    let (cx, f) = mount_area(cx, |a| a);
    type_text(cx, "alpha beta, gamma");
    press(cx, &format!("{WORD}-backspace"));
    assert_eq!(f.value.get_untracked(), "alpha beta, ");
    press(cx, &format!("{WORD}-left"));
    type_text(cx, "_");
    assert_eq!(f.value.get_untracked(), "alpha _beta, ");
}

#[gpui::test]
fn text_input_stays_single_line_and_undoes(cx: &mut TestAppContext) {
    let slot: Rc<Cell<Option<Signal<String>>>> = Rc::default();
    let s = slot.clone();
    let cx = mount(cx, move || {
        component(move || {
            let value = signal(String::new());
            s.set(Some(value));
            move |_, _| div().w(px(200.)).child(text_input(value).autofocus())
        })
    });
    let value = slot.get().unwrap();
    type_text(cx, "a long line that is wider than the field itself");
    press(cx, "shift-enter");
    assert!(!value.get_untracked().contains('\n'));
    press(cx, &format!("{MOD}-z"));
    assert_ne!(value.get_untracked(), "a long line that is wider than the field itself");
}

#[gpui::test]
fn selectable_text_selects_and_copies_but_never_edits(cx: &mut TestAppContext) {
    let slot: Rc<Cell<Option<Signal<String>>>> = Rc::default();
    let s = slot.clone();
    let cx = mount(cx, move || {
        component(move || {
            let body = signal("hello world".to_string());
            s.set(Some(body));
            move |_, _| {
                div()
                    .w(px(300.))
                    .child(div().debug_selector(|| "body".into()).child(selectable_text(body.get())))
            }
        })
    });
    // Focus it by clicking, then select all and copy.
    ripplet::testing::click(cx, "body");
    press(cx, &format!("{MOD}-a {MOD}-c"));
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied.as_deref(), Some("hello world"));

    // Typing and pasting do nothing.
    type_text(cx, "zzz");
    press(cx, &format!("{MOD}-v backspace"));
    press(cx, &format!("{MOD}-a {MOD}-c"));
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("hello world"));

    // It follows its prop.
    slot.get().unwrap().set("updated".into());
    settle(cx);
    press(cx, &format!("{MOD}-a {MOD}-c"));
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("updated"));
}

#[gpui::test]
fn selectable_text_wraps_inside_a_narrow_parent(cx: &mut TestAppContext) {
    let long = "word ".repeat(80);
    let cx = mount(cx, move || {
        let long = long.clone();
        component(move || {
            let long = long.clone();
            move |_, _| {
                div().w(px(600.)).child(
                    div().flex().flex_col().child(
                        div()
                            .max_w(px(200.))
                            .debug_selector(|| "bubble".into())
                            .child(selectable_text(long.clone())),
                    ),
                )
            }
        })
    });
    settle(cx);
    let bubble = cx.debug_bounds("bubble").expect("bubble painted");
    assert!(f32::from(bubble.size.width) <= 200.5, "stays within max width: {:?}", bubble.size);
    assert!(f32::from(bubble.size.height) > 40., "wrapped onto several lines: {:?}", bubble.size);
}

#[gpui::test]
fn text_size_grows_the_field_and_the_default_is_unchanged(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        component(|| {
            let (a, b) = (signal(String::from("Small")), signal(String::from("Big title")));
            move |_, _| {
                div()
                    .w(px(300.))
                    .child(div().debug_selector(|| "default".into()).child(text_input(a)))
                    .child(div().debug_selector(|| "large".into()).child(text_input(b).text_size(px(28.))))
            }
        })
    });
    settle(cx);
    let h = |cx: &mut VisualTestContext, s| f32::from(cx.debug_bounds(s).expect("painted").size.height);
    assert_eq!(h(cx, "default"), 36.0, "default height unchanged");
    assert!(h(cx, "large") > 40.0, "large text makes a taller field: {}", h(cx, "large"));
}

/// The height is measured with the line height the text is drawn with, so
/// nothing scrolls out of view in a field that has room to grow.
#[gpui::test]
fn is_as_tall_as_its_lines_in_a_line_height_of_its_own(cx: &mut TestAppContext) {
    let slot: Rc<Cell<Option<Signal<String>>>> = Rc::default();
    let s = slot.clone();
    let cx = mount(cx, move || {
        component(move || {
            let value = signal("a".to_string());
            s.set(Some(value));
            move |_, _| {
                let area = div().debug_selector(|| "area".into()).child(text_area(value).rows(1, 9));
                div().w(px(300.)).line_height(px(50.)).child(area)
            }
        })
    });
    let one = height(cx);
    slot.get().unwrap().set("a\nb\nc".into());
    assert_eq!(height(cx) - one, 100.);
}
