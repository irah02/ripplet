//! The data grid.

use std::cell::Cell;
use std::rc::Rc;

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{click, drag, exists, mount, press, settle, type_text};

fn sized(child: impl IntoElement) -> Div {
    div().w(px(600.)).h(px(400.)).child(child)
}

fn people() -> Vec<(String, u32)> {
    vec![("Cy".into(), 20), ("Ada".into(), 9), ("Bo".into(), 100)]
}

fn people_grid(rows: Signal<Vec<(String, u32)>>) -> DataGrid<(String, u32)> {
    DataGrid::new(
        rows,
        [
            Column::new("Name", |p: &(String, u32)| p.0.clone())
                .sortable()
                .editable(move |row, text| rows.update(|all| all[row].0 = text)),
            Column::new("Score", |p: &(String, u32)| p.1.to_string())
                .align_right()
                .sort_by(|a, b| a.1.cmp(&b.1)),
        ],
    )
}

#[gpui::test]
fn a_grid_sorts_moves_and_edits(cx: &mut TestAppContext) {
    let rows = signal(people());
    let selected = Rc::new(Cell::new(None));
    let out = selected.clone();
    let cx = mount(cx, move || {
        component(move || {
            let grid = people_grid(rows);
            out.set(Some(grid.selected()));
            move |_, _| sized(grid.view("people"))
        })
    });
    cx.update(|window, _| window.activate_window());
    settle(cx);
    let selected = selected.get().unwrap();
    click(cx, "people-head-0");
    click(cx, "people-cell-0-0");
    assert_eq!(selected.get_untracked(), Some((1, 0)), "Ada is first, and row 1 of the data");
    press(cx, "down down down");
    assert_eq!(selected.get_untracked(), Some((0, 0)), "stops at the last row");

    // Renaming re-sorts; the cursor stays with the row.
    press(cx, "enter");
    press(cx, "secondary-a");
    type_text(cx, "Aa");
    press(cx, "enter");
    assert_eq!(rows.with_untracked(|r| r[0].0.clone()), "Aa");
    assert_eq!(selected.get_untracked(), Some((0, 0)));
    // The keyboard is back with the grid.
    press(cx, "down");
    assert_eq!(selected.get_untracked(), Some((1, 0)));

    press(cx, "f2");
    type_text(cx, "zzz");
    press(cx, "escape");
    assert_eq!(rows.with_untracked(|r| r[1].0.clone()), "Ada", "Escape gives up");
    press(cx, "right");
    press(cx, "enter");
    assert!(selected.get_untracked() == Some((1, 1)), "a column that can't be edited");

    // Numbers sort as numbers; the third click brings the data's order back.
    click(cx, "people-head-1");
    click(cx, "people-head-1");
    click(cx, "people-cell-0-1");
    assert_eq!(selected.get_untracked(), Some((2, 1)));
    click(cx, "people-head-1");
    click(cx, "people-cell-0-1");
    assert_eq!(selected.get_untracked(), Some((0, 1)));
    press(cx, "secondary-c");
    settle(cx);
    let copied = cx.update(|_, cx| cx.read_from_clipboard()).and_then(|c| c.text());
    assert_eq!(copied.as_deref(), Some("20"));
}

#[gpui::test]
fn grid_columns_resize_without_sorting(cx: &mut TestAppContext) {
    let rows = signal(people());
    let cx = mount(cx, move || {
        component(move || {
            let grid = people_grid(rows);
            move |_, _| {
                let widths = grid.widths().get();
                let sorted = grid.sort().get().is_some();
                let mark = if sorted { "sorted" } else { "unsorted" };
                sized(grid.view("people"))
                    .child(div().debug_selector(move || mark.into()).child(format!("{widths:?}")))
            }
        })
    });
    settle(cx);
    drag(cx, "people-resize-0", (0.5, 0.5), (10.5, 0.5), 5); // 6 px wide: 60 px
    let width = cx.debug_bounds("people-head-0").unwrap().size.width;
    assert!((f32::from(width) - 200.).abs() < 1.5, "{width:?}");
    assert!(exists(cx, "unsorted"));
    click(cx, "people-resize-0");
    assert!(exists(cx, "unsorted"), "a press on the edge is not a click on the heading");
}

#[gpui::test]
fn an_edit_goes_on_while_rows_come_and_go(cx: &mut TestAppContext) {
    let rows = signal(people());
    let cx = mount(cx, move || {
        component(move || {
            let grid = people_grid(rows);
            move |_, _| sized(grid.view("people"))
        })
    });
    cx.update(|window, _| window.activate_window());
    settle(cx);
    let names = || rows.with_untracked(|r| r.iter().map(|r| r.0.clone()).collect::<Vec<_>>());
    click(cx, "people-cell-1-0");
    press(cx, "f2");
    type_text(cx, "le");
    rows.update(|r| r.insert(0, ("Di".into(), 1)));
    settle(cx);
    assert_eq!(names(), ["Di", "Cy", "Ada", "Bo"], "nothing is saved yet");
    type_text(cx, "na");
    // Out of sight, as when it is left: saved.
    rows.update(|r| r.splice(0..0, (0..50).map(|i| (format!("New {i}"), i))).for_each(drop));
    settle(cx);
    assert_eq!(names()[50..], ["Di", "Cy", "Adalena", "Bo"]);
    // And the keyboard is back with the grid.
    press(cx, "home");
    press(cx, "f2");
    type_text(cx, "!");
    press(cx, "enter");
    assert_eq!(names()[0], "New 0!");

    // The cursor stays with its row too.
    press(cx, "f2");
    type_text(cx, "!");
    rows.update(|r| r.insert(0, ("Ed".into(), 2)));
    settle(cx);
    press(cx, "enter");
    press(cx, "f2");
    type_text(cx, "!");
    press(cx, "enter");
    assert_eq!(names()[..3], ["Ed", "New 0!!!", "New 1"]);
}

#[gpui::test]
fn the_first_row_scrolled_away_while_edited_gives_the_keyboard_back(cx: &mut TestAppContext) {
    let rows = signal((0..100).map(|i| (format!("P{i}"), i)).collect::<Vec<_>>());
    let cx = mount(cx, move || {
        component(move || {
            let grid = people_grid(rows);
            move |_, _| sized(grid.view("people"))
        })
    });
    cx.update(|window, _| window.activate_window());
    settle(cx);
    let name = |i: usize| rows.with_untracked(|r| r[i].0.clone());
    click(cx, "people-cell-0-0");
    press(cx, "f2");
    type_text(cx, "!");
    let middle = cx.debug_bounds("people").unwrap().center();
    cx.simulate_event(gpui::ScrollEvent {
        position: middle,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-900.))),
        ..Default::default()
    });
    settle(cx);
    assert!(!exists(cx, "people-row-0"));
    assert_eq!(name(0), "P0!", "saved, as when it is left");
    // Editing it again shows it again.
    press(cx, "enter");
    settle(cx);
    assert!(exists(cx, "people-row-0"));
    type_text(cx, "?");
    press(cx, "enter");
    assert_eq!(name(0), "P0!?");
    press(cx, "down");
    press(cx, "f2");
    type_text(cx, "!");
    press(cx, "enter");
    assert_eq!(name(1), "P1!");
}
