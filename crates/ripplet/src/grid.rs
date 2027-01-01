//! A data grid: columns that sort and resize, a cell cursor moved with the
//! keyboard, and cells that can be edited. Only the rows in view are built,
//! so it handles hundreds of thousands of them.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # #[derive(Clone)]
//! # struct Person { name: String, score: u32 }
//! # fn main() {
//! component(|| {
//!     let people = signal(vec![Person { name: "Ada".into(), score: 12 }]);
//!     let grid = DataGrid::new(people, [
//!         Column::new("Name", |p: &Person| p.name.clone())
//!             .width(220.)
//!             .sortable()
//!             .editable(move |row, text| people.update(|all| all[row].name = text)),
//!         Column::new("Score", |p: &Person| p.score.to_string())
//!             .align_right()
//!             .sort_by(|a, b| a.score.cmp(&b.score)),
//!     ]);
//!     move |_, _| div().h_full().child(grid.view("people"))
//! })
//! # ;
//! # }
//! ```
//!
//! Click a heading to sort by it, again to reverse, and again for the
//! original order. Arrows, Page Up and Down, Home and End move the cell
//! cursor; Enter, F2 or a double click edits the cell, Escape gives up;
//! Ctrl or ⌘ C copies it. Tab reaches the headings: Enter sorts, Alt with
//! the arrows changes the column's width.
//!
//! Rows are numbered as in what the grid was given, whatever the order shown.
//! To filter, give the grid a memo of the rows to show; the numbers are then
//! those in the memo, so find the record to change by something of its own.

use std::cell::{OnceCell, RefCell};
use std::cmp::Ordering;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, CursorStyle, ElementId, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Role, ScrollHandle, ScrollStrategy, SharedString,
    StatefulInteractiveElement, Styled, UniformListScrollHandle, Window, div, px, uniform_list,
};
use ripplet_reactive::{Memo, Signal, current_owner, derived, signal, untrack, with_owner};

use crate::focus::focus_ring;
use crate::input::text_input;
use crate::list::ListSource;
use crate::pointer::{DragPhase, drag_area};
use crate::scheduler::with_app_later;
use crate::scrollbar::{scrollbar, scrollbar_x};
use crate::ui::use_theme;

type CellText<T> = Rc<dyn Fn(&T) -> SharedString>;
type CellView<T> = Rc<dyn Fn(&T) -> AnyElement>;
type Compare<T> = Rc<dyn Fn(&T, &T) -> Ordering>;
type Edit = Rc<dyn Fn(usize, String)>;

/// A column of a [`DataGrid`].
pub struct Column<T> {
    title: SharedString,
    text: CellText<T>,
    view: Option<CellView<T>>,
    width: f32,
    right: bool,
    compare: Option<Compare<T>>,
    edit: Option<Edit>,
}

impl<T: 'static> Column<T> {
    /// A column headed `title`, showing `text` of each row.
    pub fn new<S: Into<SharedString>>(
        title: impl Into<SharedString>,
        text: impl Fn(&T) -> S + 'static,
    ) -> Column<T> {
        Column {
            title: title.into(),
            text: Rc::new(move |row| text(row).into()),
            view: None,
            width: 140.,
            right: false,
            compare: None,
            edit: None,
        }
    }
    /// The width to begin with, in pixels (140 if not set). People can drag
    /// the heading's edge.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
    /// Aligns the column right, for numbers.
    pub fn align_right(mut self) -> Self {
        self.right = true;
        self
    }
    /// Draws cells with `view` instead of showing their text, which is still
    /// what is copied, edited and sorted by.
    pub fn view<E: IntoElement>(mut self, view: impl Fn(&T) -> E + 'static) -> Self {
        self.view = Some(Rc::new(move |row| view(row).into_any_element()));
        self
    }
    /// Lets people sort by the column's text.
    pub fn sortable(self) -> Self {
        let text = self.text.clone();
        self.sort_by(move |a, b| text(a).cmp(&text(b)))
    }
    /// Lets people sort by the column, comparing rows with `compare`.
    pub fn sort_by(mut self, compare: impl Fn(&T, &T) -> Ordering + 'static) -> Self {
        self.compare = Some(Rc::new(compare));
        self
    }
    /// Lets people edit cells. `set` gets the row's number in what the grid
    /// was given (the filtered rows, if those are) and the new text; to
    /// refuse it, change nothing. If rows were added or removed during the
    /// edit, the number is where the edited row is now; if it is gone, `set`
    /// isn't called.
    pub fn editable(mut self, set: impl Fn(usize, String) + 'static) -> Self {
        self.edit = Some(Rc::new(set));
        self
    }
}

/// How a grid is sorted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridSort {
    /// The column's number.
    pub column: usize,
    /// Largest first.
    pub descending: bool,
}

/// Runs its argument with all rows, without subscribing.
type WithRows<T> = Rc<dyn Fn(&mut dyn FnMut(&[T]))>;

/// A grid's columns and state. Create it in setup and call
/// [`view`](Self::view) in render. Clones share the same state.
pub struct DataGrid<T> {
    rows: WithRows<T>,
    columns: Rc<Vec<Column<T>>>,
    /// Row numbers in the order shown.
    order: Memo<Vec<usize>>,
    widths: Signal<Vec<f32>>,
    sort: Signal<Option<GridSort>>,
    selected: Signal<Option<(usize, usize)>>,
    editing: Signal<Option<(usize, usize)>>,
    draft: Signal<String>,
    /// The texts of the row being edited and how many rows there were, from
    /// when that began.
    was: Signal<(Vec<SharedString>, usize)>,
    /// Counts the edits, to give each a field of its own.
    edits: Signal<u64>,
    scroll: UniformListScrollHandle,
    /// Sideways, when the columns are wider than the grid.
    aside: ScrollHandle,
    /// Where focus returns to after editing.
    focus: Rc<RefCell<Option<FocusHandle>>>,
    /// The grid's own focus, which its headings don't have.
    own: Rc<OnceCell<FocusHandle>>,
    changed: Rc<dyn Fn()>,
}

impl<T> Clone for DataGrid<T> {
    fn clone(&self) -> Self {
        DataGrid {
            rows: self.rows.clone(),
            columns: self.columns.clone(),
            scroll: self.scroll.clone(),
            aside: self.aside.clone(),
            focus: self.focus.clone(),
            own: self.own.clone(),
            changed: self.changed.clone(),
            ..*self
        }
    }
}

impl<T: 'static> DataGrid<T> {
    /// A grid of `rows` (a signal or memo of a `Vec`) with these columns.
    pub fn new(rows: impl ListSource<T>, columns: impl IntoIterator<Item = Column<T>>) -> DataGrid<T> {
        let columns: Rc<Vec<Column<T>>> = Rc::new(columns.into_iter().collect());
        let sort = signal(None::<GridSort>);
        let compare_columns = columns.clone();
        let order = derived(move || {
            rows.track();
            let sort = sort.get();
            rows.with_rows(|all| {
                let mut order: Vec<usize> = (0..all.len()).collect();
                let by =
                    sort.and_then(|s| Some((compare_columns.get(s.column)?.compare.clone()?, s.descending)));
                if let Some((compare, descending)) = by {
                    order.sort_by(|a, b| {
                        let ordering = compare(&all[*a], &all[*b]);
                        if descending { ordering.reverse() } else { ordering }
                    });
                }
                order
            })
        });
        DataGrid {
            rows: Rc::new(move |f| rows.with_rows(|all| f(all))),
            changed: Rc::new(move || rows.track()),
            widths: signal(columns.iter().map(|c| c.width).collect()),
            columns,
            order,
            sort,
            selected: signal(None),
            editing: signal(None),
            draft: signal(String::new()),
            was: signal((Vec::new(), 0)),
            edits: signal(0),
            scroll: UniformListScrollHandle::new(),
            aside: ScrollHandle::new(),
            focus: Rc::default(),
            own: Rc::default(),
        }
    }

    /// The cell cursor: row number in the data, and column.
    pub fn selected(&self) -> Signal<Option<(usize, usize)>> {
        self.selected
    }

    /// How the grid is sorted, to read, save or change.
    pub fn sort(&self) -> Signal<Option<GridSort>> {
        self.sort
    }

    /// The columns' widths, to read, save or change.
    pub fn widths(&self) -> Signal<Vec<f32>> {
        self.widths
    }

    /// Selects a cell and scrolls its row into view.
    pub fn select(&self, row: usize, column: usize) {
        let place = self.order.with_untracked(|o| o.iter().position(|r| *r == row));
        if let Some(place) = place {
            self.selected.set(Some((row, column)));
            self.scroll.scroll_to_item(place, ScrollStrategy::Nearest);
            self.reveal_column(column);
        }
    }

    /// Scrolls sideways as far as needed to show a column.
    fn reveal_column(&self, column: usize) {
        let (left, width) = self
            .widths
            .with_untracked(|w| (w.iter().take(column).sum::<f32>(), w.get(column).copied().unwrap_or(140.)));
        let view = f32::from(self.aside.bounds().size.width);
        let offset = self.aside.offset();
        let at = -f32::from(offset.x);
        let to = if left < at || width > view { left } else { at.max(left + width - view) };
        if view > 0. && to != at {
            self.aside.set_offset(gpui::point(px(-to), offset.y));
        }
    }

    /// All texts of a row.
    fn texts(&self, row: usize) -> Vec<SharedString> {
        let mut texts = Vec::new();
        (self.rows)(&mut |all| {
            texts =
                all.get(row).map(|r| self.columns.iter().map(|c| (c.text)(r)).collect()).unwrap_or_default();
        });
        texts
    }

    /// Where the row is now whose edit began at `row`: rows may have come and
    /// gone above it.
    fn edited_row(&self, row: usize, column: usize) -> Option<usize> {
        self.was.with_untracked(|(was, count)| {
            let now = self.texts(row);
            if now == *was {
                return Some(row);
            }
            // How many of its texts a row has, for those that have any.
            let mut alike: Vec<(usize, usize)> = Vec::new();
            let mut rows = 0;
            (self.rows)(&mut |all| {
                rows = all.len();
                let same =
                    |r: &T| self.columns.iter().zip(was).filter(|(c, text)| (c.text)(r) == **text).count();
                alike = all.iter().enumerate().map(|(i, r)| (same(r), i)).filter(|(n, _)| *n > 0).collect();
            });
            let most = alike.iter().map(|(n, _)| *n).max().unwrap_or(0);
            let mut best = alike.iter().filter(|(n, _)| *n == most).map(|(_, i)| *i);
            match (best.next(), best.next()) {
                (Some(only), None) if most == was.len() => Some(only),
                // None came or went: something else in the row changed.
                _ if rows == *count && now.get(column) == was.get(column) => Some(row),
                // It moved and changed, unless only the edited text is alike.
                (Some(only), None) if most > 1 => Some(only),
                _ => None,
            }
        })
    }

    fn text(&self, row: usize, column: usize) -> Option<SharedString> {
        let mut text = None;
        (self.rows)(&mut |all| {
            text = all.get(row).zip(self.columns.get(column)).map(|(row, column)| (column.text)(row));
        });
        text
    }

    /// Opens a cell for editing, if its column can be.
    fn edit(&self, row: usize, column: usize, window: &Window, cx: &App) {
        if self.columns.get(column).is_none_or(|c| c.edit.is_none()) {
            return;
        }
        let Some(text) = self.text(row, column) else { return };
        *self.focus.borrow_mut() = window.focused(cx);
        self.draft.set(text.to_string());
        let mut count = 0;
        (self.rows)(&mut |all| count = all.len());
        self.was.set((self.texts(row), count));
        self.edits.update(|n| *n += 1);
        let place = self.order.with_untracked(|o| o.iter().position(|r| *r == row));
        if let Some(place) = place {
            self.scroll.scroll_to_item(place, ScrollStrategy::Nearest);
        }
        self.editing.set(Some((row, column)));
    }

    /// Ends editing, once: leaving the field after Enter does nothing more.
    fn finish(&self, save: bool) {
        let Some((row, column)) = self.editing.get_untracked() else { return };
        // The cursor too stays with the row.
        if self.selected.get_untracked() == Some((row, column))
            && let Some(now) = self.edited_row(row, column).filter(|now| *now != row)
        {
            self.selected.set(Some((now, column)));
        }
        self.editing.set(None);
        let text = self.draft.get_untracked();
        let changed = self.was.with_untracked(|(was, _)| was.get(column).is_some_and(|old| **old != *text));
        if save
            && changed
            && let Some(set) = &self.columns[column].edit
            && let Some(row) = self.edited_row(row, column)
        {
            set(row, text);
        }
    }

    /// Gives the grid the keyboard again after editing.
    fn refocus(&self) {
        let Some(handle) = self.focus.borrow_mut().take() else { return };
        with_app_later(move |cx| {
            if let Some(window) = cx.active_window() {
                let _ = window.update(cx, |_, window, cx| window.focus(&handle, cx));
            }
        });
    }

    fn key(&self, e: &KeyDownEvent, window: &mut Window, cx: &mut App) {
        let key = e.keystroke.key.as_str();
        if let Some((row, column)) = self.editing.get_untracked() {
            match key {
                // The field takes Enter itself, unless its row is out of sight.
                "escape" | "enter" => {
                    self.finish(key == "enter");
                    self.refocus();
                    cx.stop_propagation();
                }
                _ => {
                    let place = self
                        .edited_row(row, column)
                        .and_then(|row| self.order.with_untracked(|o| o.iter().position(|r| *r == row)));
                    if let Some(place) = place {
                        self.scroll.scroll_to_item(place, ScrollStrategy::Nearest);
                    }
                }
            }
            return;
        }
        let count = self.order.with_untracked(Vec::len);
        if count == 0 || self.columns.is_empty() {
            return;
        }
        let at = self.selected.get_untracked();
        let place = at.and_then(|(row, _)| self.order.with_untracked(|o| o.iter().position(|r| *r == row)));
        let (last, last_column) = (count - 1, self.columns.len() - 1);
        let column = at.map_or(0, |c| c.1.min(last_column));
        let go = |place: usize, column: usize| {
            let row = self.order.with_untracked(|o| o[place.min(last)]);
            self.selected.set(Some((row, column)));
            self.scroll.scroll_to_item(place.min(last), ScrollStrategy::Nearest);
            self.reveal_column(column);
        };
        let command = e.keystroke.modifiers.secondary(cx);
        match (key, place) {
            ("c", Some(_)) if command => {
                if let Some(text) = at.and_then(|(row, column)| self.text(row, column)) {
                    crate::clipboard::write_text(text.to_string());
                }
            }
            ("up" | "down" | "left" | "right" | "pageup" | "pagedown", None) => go(0, column),
            ("up", Some(p)) => go(p.saturating_sub(1), column),
            ("down", Some(p)) => go(p + 1, column),
            ("pageup", Some(p)) => go(p.saturating_sub(20), column),
            ("pagedown", Some(p)) => go(p + 20, column),
            ("left", Some(p)) => go(p, column.saturating_sub(1)),
            ("right", Some(p)) => go(p, (column + 1).min(last_column)),
            ("home", _) => go(0, column),
            ("end", _) => go(last, column),
            ("enter" | "f2", Some(p)) => {
                let row = self.order.with_untracked(|o| o[p]);
                self.edit(row, column, window, cx);
            }
            _ => return,
        }
        // From a heading to the cells.
        if key != "c"
            && self.editing.get_untracked().is_none()
            && let Some(own) = self.own.get()
        {
            window.focus(own, cx);
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    /// The grid. Call in render; it fills its container, which needs a
    /// height.
    pub fn view(&self, id: impl Into<SharedString>) -> AnyElement {
        let id: SharedString = id.into();
        let t = use_theme();
        let widths = self.widths.get();
        let width_of = |widths: &[f32], c: usize| px(widths.get(c).copied().unwrap_or(140.));
        let total: f32 = widths.iter().sum();
        let sort = self.sort.get();
        let selected = self.selected.get();
        let count = self.order.with(Vec::len);
        (self.changed)(); // a row's text can change without the order changing
        // The field stays with its row when others come and go above it.
        let editing = self.editing.get().and_then(|(row, c)| Some((self.edited_row(row, c)?, c)));
        let height = t.scaled(28.);

        let head = self.columns.iter().enumerate().map(|(c, column)| {
            let selector = format!("{id}-head-{c}");
            let sorted = sort.filter(|s| s.column == c).map(|s| s.descending);
            let (order, widths_signal) = (self.sort, self.widths);
            div()
                .id(ElementId::Name(selector.clone().into()))
                .debug_selector(move || selector.clone())
                .role(Role::ColumnHeader)
                .aria_label(match sorted {
                    None => column.title.clone(),
                    Some(false) => format!("{}, sorted, smallest first", column.title).into(),
                    Some(true) => format!("{}, sorted, largest first", column.title).into(),
                })
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .w(width_of(&widths, c))
                .h_full()
                .px_2()
                .when(column.right, |d| d.justify_end())
                .when(column.compare.is_some(), |d| {
                    let turn = move || {
                        order.set(match sorted {
                            None => Some(GridSort { column: c, descending: false }),
                            Some(false) => Some(GridSort { column: c, descending: true }),
                            Some(true) => None,
                        })
                    };
                    d.cursor_pointer()
                        .hover(move |s| s.text_color(t.text))
                        .on_click(move |e, _, _| {
                            if !e.is_keyboard() {
                                turn();
                            }
                        })
                        .on_key_down(move |e: &KeyDownEvent, window, cx| {
                            if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                                turn();
                                window.prevent_default();
                                cx.stop_propagation();
                            }
                        })
                })
                .focusable()
                .tab_stop(true)
                .focus_visible(move |s| focus_ring(s, &t))
                .on_key_down(move |e: &KeyDownEvent, window, cx| {
                    let by = match e.keystroke.key.as_str() {
                        "left" if e.keystroke.modifiers.alt => -10.,
                        "right" if e.keystroke.modifiers.alt => 10.,
                        _ => return,
                    };
                    widths_signal.update(|w| {
                        if let Some(w) = w.get_mut(c) {
                            *w = (*w + by).max(40.);
                        }
                    });
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .child(div().truncate().child(column.title.clone()))
                .children(sorted.map(|descending| if descending { "↓" } else { "↑" }))
                .child(
                    drag_area(ElementId::Name(format!("{id}-resize-{c}").into()), move |e, _, _| {
                        if e.phase == DragPhase::Move {
                            widths_signal.update(|w| {
                                if let Some(w) = w.get_mut(c) {
                                    *w = (*w + f32::from(e.delta.x)).max(40.);
                                }
                            });
                        }
                    })
                    // A press here is not a click on the heading.
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .absolute()
                    .right_0()
                    .top_0()
                    .h_full()
                    .w(px(6.))
                    .border_r_1()
                    .border_color(t.border)
                    .hover(move |s| s.border_color(t.accent))
                    .cursor(CursorStyle::ResizeLeftRight),
                )
        });
        let head = div()
            .flex()
            .flex_none()
            .h(height)
            .border_b_1()
            .border_color(t.border)
            .bg(t.surface)
            .text_sm()
            .text_color(t.muted)
            .font_weight(FontWeight::MEDIUM)
            .children(head);

        let grid = self.clone();
        let list_id = id.clone();
        let owner = current_owner();
        let scrolled = self.scroll.0.borrow().base_handle.clone();
        let rows = uniform_list(ElementId::Name(format!("{id}-rows").into()), count, move |range, _, _| {
            // The list also builds its first row to measure it, when that is
            // out of sight too. A field there would take the keyboard, and
            // never get a key.
            let only_measured = range == (0..1) && scrolled.offset().y <= -height;
            let editing = editing.filter(|_| !only_measured);
            let build = || {
                let places: Vec<(usize, usize)> = grid.order.with_untracked(|order| {
                    let end = range.end.min(order.len());
                    (range.start.min(end)..end).map(|place| (place, order[place])).collect()
                });
                places
                    .into_iter()
                    .map(|(place, row)| {
                        let cells = grid.columns.iter().enumerate().map(|(c, column)| {
                            let here = selected == Some((row, c));
                            let selector = format!("{list_id}-cell-{place}-{c}");
                            let click = grid.clone();
                            // The field's place on the screen is part of what it
                            // is: this one's may change while someone types.
                            let edited = editing == Some((row, c));
                            let name =
                                if edited { format!("{list_id}-edited-cell") } else { selector.clone() };
                            let cell = div()
                                .id(ElementId::Name(name.into()))
                                .debug_selector(move || selector.clone())
                                .role(Role::Cell)
                                .aria_selected(here)
                                .when(here, |d| d.aria_active_descendant())
                                .flex()
                                .flex_none()
                                .items_center()
                                .w(width_of(&widths, c))
                                .h_full()
                                .px_2()
                                .overflow_hidden()
                                .border_1()
                                .border_color(if here { t.accent } else { t.accent.opacity(0.) })
                                .when(column.right, |d| d.justify_end());
                            if edited {
                                let (submit, blur) = (grid.clone(), grid.clone());
                                let input = text_input(grid.draft)
                                    .bare()
                                    .autofocus()
                                    .key(ElementId::Name(
                                        format!("{list_id}-edit-{}", grid.edits.get_untracked()).into(),
                                    ))
                                    .on_submit(move |_| {
                                        submit.finish(true);
                                        submit.refocus();
                                    })
                                    .on_blur(move |_| blur.finish(true));
                                return cell.child(input).into_any_element();
                            }
                            let mut content = None;
                            let text = grid.text(row, c).unwrap_or_default();
                            let cell = cell.aria_label(format!("{}: {text}", column.title));
                            (grid.rows)(&mut |all| {
                                content = all.get(row).map(|row| match &column.view {
                                    Some(view) => view(row),
                                    None => div().truncate().child((column.text)(row)).into_any_element(),
                                });
                            });
                            cell.on_click(move |e, window, cx| {
                                click.selected.set(Some((row, c)));
                                if e.click_count() == 2 {
                                    click.edit(row, c, window, cx);
                                }
                            })
                            .children(content)
                            .into_any_element()
                        });
                        let on = selected.is_some_and(|s| s.0 == row);
                        let selector = format!("{list_id}-row-{place}");
                        div()
                            .id(match editing {
                                Some((edited, _)) if edited == row => ElementId::from("ripplet-edited-row"),
                                _ => ("ripplet-row", place).into(),
                            })
                            .debug_selector(move || selector.clone())
                            .role(Role::Row)
                            .flex()
                            .w_full()
                            .h(height)
                            .border_b_1()
                            .border_color(t.border.opacity(0.5))
                            .when(on, |d| d.bg(t.accent.opacity(0.12)))
                            .when(!on, |d| d.hover(move |s| s.bg(t.surface)))
                            .children(cells)
                            .into_any_element()
                    })
                    .collect::<Vec<AnyElement>>()
            };
            with_owner(owner, || untrack(build))
        })
        .track_scroll(&self.scroll)
        .flex_1()
        .min_h_0()
        .w_full();

        let keys = self.clone();
        let selector = id.to_string();
        let whole = div()
            .id(ElementId::Name(id.clone()))
            .debug_selector(move || selector.clone())
            .role(Role::Grid)
            .focus_visible(move |s| focus_ring(s, &t))
            .on_key_down(move |e: &KeyDownEvent, window, cx| keys.key(e, window, cx))
            .relative()
            .size_full()
            .text_sm()
            .text_color(t.text)
            .child(
                div()
                    .id(ElementId::Name(format!("{id}-columns").into()))
                    .size_full()
                    .overflow_x_scroll()
                    .track_scroll(&self.aside)
                    .child(
                        div().flex().flex_col().h_full().min_w_full().w(px(total)).child(head).child(rows),
                    ),
            )
            // Beside the rows, not over the headings.
            .child(
                div()
                    .absolute()
                    .top(height)
                    .bottom_0()
                    .right_0()
                    .w(px(12.))
                    .child(scrollbar(format!("{id}-scrollbar"), &self.scroll)),
            )
            .child(scrollbar_x(format!("{id}-scrollbar-x"), &self.aside));
        Focused { whole, own: self.own.clone() }.into_any_element()
    }
}

/// Gives the grid its focus handle, which takes GPUI's context to make.
#[derive(gpui::IntoElement)]
struct Focused {
    whole: gpui::Stateful<gpui::Div>,
    own: Rc<OnceCell<FocusHandle>>,
}

impl gpui::RenderOnce for Focused {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        self.whole.track_focus(self.own.get_or_init(|| cx.focus_handle().tab_stop(true)))
    }
}
