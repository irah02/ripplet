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
