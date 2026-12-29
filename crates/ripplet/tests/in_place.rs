//! Text fields that sit on a canvas: live look, alignment, no frame.

use gpui::{Hsla, TestAppContext, TextAlign, VisualTestContext};
use ripplet::prelude::*;
use ripplet::reactive::Root;
use ripplet::testing::{click, mount, press, settle, type_text};

fn bounds(cx: &mut VisualTestContext) -> gpui::Bounds<gpui::Pixels> {
    cx.debug_bounds("it").unwrap()
}

#[gpui::test]
fn it_is_exactly_as_tall_as_its_lines_at_every_zoom(cx: &mut TestAppContext) {
    let (_root, (text, zoom)) = Root::new(|| (signal("one\ntwo".to_string()), signal(1f32)));
    let cx = mount(cx, move || {
        component(move || {
            move |_, _| {
                let field = text_area(text)
                    .in_place()
                    .text_size(px(10. * zoom.get()))
                    .line_height(px(14. * zoom.get()))
                    .text_color(Hsla::default());
                div().child(div().debug_selector(|| "it".into()).w(px(200.)).child(field))
            }
        })
    });
    assert_eq!(bounds(cx).size.height, px(28.));
    zoom.set(3.);
    settle(cx);
    assert_eq!(bounds(cx).size.height, px(84.), "the look follows the zoom");
    click(cx, "it");
    press(cx, if cfg!(target_os = "macos") { "cmd-down" } else { "ctrl-end" });
    type_text(cx, "!");
    press(cx, "enter");
    settle(cx);
    assert_eq!((text.get_untracked().as_str(), bounds(cx).size.height), ("one\ntwo!\n", px(126.)));
}

#[gpui::test]
fn a_single_line_has_no_least_height(cx: &mut TestAppContext) {
    let (_root, text) = Root::new(|| signal("one".to_string()));
    let cx = mount(cx, move || {
        component(move || {
            move |_, _| {
                let field = text_input(text).in_place().text_size(px(10.)).line_height(px(12.));
                div().child(div().debug_selector(|| "it".into()).w(px(200.)).child(field))
            }
        })
    });
    assert_eq!(bounds(cx).size.height, px(12.));
}

/// Clicks at `x` (a part of the width) in the row `row` and types there.
fn type_at(cx: &mut VisualTestContext, x: f32, row: usize, text: &str) {
    let b = bounds(cx);
    let at = b.origin + gpui::point(b.size.width * x, px(20. * row as f32 + 10.));
    cx.simulate_click(at, gpui::Modifiers::default());
    settle(cx);
    type_text(cx, text);
    settle(cx);
}

#[gpui::test]
fn clicks_and_arrows_find_aligned_text(cx: &mut TestAppContext) {
    let start = "ab\nabcdefgh\nab";
    let (_root, (text, align)) = Root::new(|| (signal(String::new()), signal(TextAlign::Left)));
    let cx = mount(cx, move || {
        component(move || {
            move |_, _| {
                let area = text_area(text).in_place().text_align(align.get());
                let area = area.text_size(px(16.)).line_height(px(20.));
                div().child(div().debug_selector(|| "it".into()).w(px(400.)).child(area))
            }
        })
    });
    for (side, near, far) in
        [(TextAlign::Left, 0.01, 0.9), (TextAlign::Center, 0.4, 0.6), (TextAlign::Right, 0.1, 0.999)]
    {
        align.set(side);
        for (x, wanted) in [(near, "|ab\nabcdefgh\nab"), (far, "ab|\nabcdefgh\nab")] {
            text.set(start.into());
            settle(cx);
            type_at(cx, x, 0, "|");
            assert_eq!(text.get_untracked(), wanted, "{side:?} at {x}");
        }
        // The middle of the text, wherever that is.
        text.set("abcd".into());
        settle(cx);
        if side == TextAlign::Center {
            type_at(cx, 0.5, 0, "|");
            assert_eq!(text.get_untracked(), "ab|cd");
        }
        // Straight up from the end of a long line is past a short left-aligned
        // one, and at the end of a right-aligned one.
        text.set(start.into());
        settle(cx);
        type_at(cx, far, 1, "");
        press(cx, "up");
        type_text(cx, "|");
        assert_eq!(text.get_untracked(), "ab|\nabcdefgh\nab", "{side:?}");
    }
}

#[gpui::test]
fn wrapped_rows_are_aligned_one_by_one(cx: &mut TestAppContext) {
    let words = "aaaa bbbb cccc dddd";
    let (_root, text) = Root::new(|| signal(words.to_string()));
    let cx = mount(cx, move || {
        component(move || {
            move |_, _| {
                let area = text_area(text).in_place().text_align(TextAlign::Right);
                let area = area.text_size(px(16.)).line_height(px(20.));
                div().child(div().debug_selector(|| "it".into()).w(px(120.)).child(area))
            }
        })
    });
    let rows = (f32::from(bounds(cx).size.height) / 20.) as usize;
    assert!(rows > 1);
    type_at(cx, 0.999, rows - 1, "|");
    assert_eq!(text.get_untracked(), format!("{words}|"));
    text.set(words.into());
    settle(cx);
    type_at(cx, 0.001, rows - 1, "|");
    let typed = text.get_untracked();
    let at = typed.find('|').unwrap();
    assert!(at > 0 && words[..at].ends_with(' '), "the start of the last row: {typed}");
}

#[gpui::test]
fn the_first_baseline_is_inside_the_first_line(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    cx.update(|window, _| {
        let at = |height| ripplet::first_baseline(&gpui::font("Arial"), px(20.), px(height), window);
        assert_eq!(at(40.) - at(20.), px(10.), "half of what the lines are further apart");
    });
}
