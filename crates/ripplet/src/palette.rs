//! The command palette: type to find any registered [`Command`] and run it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, FocusHandle, InteractiveElement, IntoElement, MouseButton, ParentElement, Role, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Window, anchored, deferred, div, point, px,
};
use ripplet_reactive::{signal, untrack};

use crate::command::{self, Args, Command, CommandInfo};
use crate::component::{Component, component_with};
use crate::i18n::{tr, tr_with};
use crate::input::text_input;
use crate::shortcut::{self, Chord, Handler, TextPolicy};
use crate::ui::use_theme;

/// How many recently run commands the palette remembers.
const RECENT: usize = 20;
const NONE: &str = "No matching commands";

thread_local! {
    static RECENTLY_RUN: RefCell<Vec<SharedString>> = const { RefCell::new(Vec::new()) };
}

/// The command palette, opened with Ctrl+Shift+P (⇧⌘P on macOS) or by
/// running the `palette.open` command. Put one in your root component:
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # fn app_body() -> Div {
/// #     div()
/// # }
/// # fn main() {
/// div().size_full().child(app_body()).child(command_palette());
/// # }
/// ```
///
/// It lists the registered commands that need no arguments, best matches
/// first (recently run ones lead when nothing is typed). ↑/↓ move, Enter
/// runs, Escape or a click outside closes.
#[track_caller]
pub fn command_palette() -> Component {
    component_with(move |_, cx| {
        let open = signal(false);
        let query = signal(String::new());
        let highlight = signal(0usize);
        let scroll = ScrollHandle::new();
        let card_focus = cx.focus_handle();
        let restore: Rc<RefCell<Option<FocusHandle>>> = Rc::default();
        let was_open = Rc::new(Cell::new(false));

        let matches = ripplet_reactive::derived(move || ranked(&command::commands(), &query.get()));
        let close = move || open.set(false);
        let choose = move |id: SharedString| {
            close();
            remember(&id);
            command::report(command::run(&id, Args::new()));
        };

        command::register(
            Command::new("palette.open", "Show all commands")
                .category("View")
                .keys("mod-shift-p")
                .hide_from_palette()
                .no_automation()
                .run(move || {
                    ripplet_reactive::batch(|| {
                        query.set(String::new());
                        highlight.set(0);
                        open.set(true);
                    })
                }),
        );
        let while_open = move || open.get();
        let key = |keys: &str, handler: Handler| {
            let chord = Chord::parse(keys).expect("valid");
            shortcut::register_entry(
                chord,
                Some(Rc::new(while_open)),
                TextPolicy::Override,
                crate::here::of_scope(),
                handler,
            );
        };
        let step = move |delta: isize| {
            let len = matches.with(Vec::len);
            if len > 0 {
                let next = (highlight.get_untracked() as isize + delta).rem_euclid(len as isize) as usize;
                highlight.set(next);
                // The keyboard stays in the field, so nothing else says it.
                matches.with(|m| crate::announce(place(&m[next], next, len)));
            }
        };
        {
            let scroll = scroll.clone();
            key(
                "down",
                Rc::new(move |_, _| {
                    step(1);
                    scroll.scroll_to_item(highlight.get_untracked());
                }),
            );
        }
        {
            let scroll = scroll.clone();
            key(
                "up",
                Rc::new(move |_, _| {
                    step(-1);
                    scroll.scroll_to_item(highlight.get_untracked());
                }),
            );
        }
        key("escape", Rc::new(move |_, _| close()));
        key(
            "enter",
            Rc::new(move |_, _| {
                let id = matches.with(|m| m.get(highlight.get_untracked()).map(|c| c.id.clone()));
                if let Some(id) = id {
                    choose(id);
                }
            }),
        );
        // A new query starts at the best match.
        ripplet_reactive::effect(move || {
            let typed = query.with(|q| !q.is_empty());
            untrack(|| {
                highlight.set(0);
                if typed && open.get() {
                    matches.with(|m| match m.first() {
                        Some(best) => crate::announce(place(best, 0, m.len())),
                        None => crate::announce(tr(NONE).to_string()),
                    });
                }
            });
        });

        move |window: &mut Window, cx: &mut App| {
            let is_open = open.get();
            if is_open != was_open.replace(is_open) {
                if is_open {
                    *restore.borrow_mut() = window.focused(cx);
                } else if let Some(previous) = restore.borrow_mut().take() {
                    crate::focus::hand_back(&card_focus, previous, window, cx);
                }
            }
            if !is_open {
                return div().into_any_element();
            }
            let t = use_theme();
            let current = highlight.get();
            let items = matches.with(|m| {
                let len = m.len();
                m.iter()
                    .enumerate()
                    .map(|(i, c)| {
                        let id = c.id.clone();
                        let selector = format!("palette-item-{}", c.id);
                        let enabled = c.enabled;
                        div()
                            .id(("palette-item", i))
                            .debug_selector(move || selector.clone())
                            .role(Role::ListBoxOption)
                            .aria_label(spoken(c))
                            .aria_selected(i == current)
                            .aria_position_in_set(i + 1)
                            .aria_size_of_set(len)
                            .when_some(c.keys.clone(), |d, keys| d.aria_keyshortcuts(keys))
                            .px_3()
                            .py_1p5()
                            .rounded(t.corner(6.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_sm()
                            .when(i == current, |d| d.bg(t.accent.opacity(0.18)))
                            .when(!enabled, |d| d.opacity(0.45))
                            .cursor_pointer()
                            .on_mouse_move(move |_, _, _| {
                                if highlight.get_untracked() != i {
                                    highlight.set(i)
                                }
                            })
                            .on_click(move |_, _, _| choose(id.clone()))
                            .when_some(c.category.clone(), |d, cat| {
                                d.child(div().text_color(t.muted).child(format!("{cat}:")))
                            })
                            .child(div().flex_1().child(c.label.clone()))
                            .when_some(c.keys.clone(), |d, keys| {
                                d.child(div().text_xs().text_color(t.muted).child(keys))
                            })
                    })
                    .collect::<Vec<_>>()
            });
            let empty = items.is_empty();
            let viewport = window.viewport_size();
            let card = div()
                .id("ripplet-palette")
                .occlude()
                .debug_selector(|| "command-palette".into())
                .role(Role::Dialog)
                .aria_label(tr("Commands"))
                .track_focus(&card_focus)
                .w(px(560.))
                .max_w(viewport.width - px(32.))
                .mt(px(80.))
                .p_2()
                .flex()
                .flex_col()
                .gap_1()
                .rounded(t.corner(12.))
                .bg(t.surface)
                .border_1()
                .border_color(t.border)
                .shadow_lg()
                .text_color(t.text)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(text_input(query).placeholder(tr("Type a command…")).autofocus())
                .child(
                    div()
                        .id("ripplet-palette-list")
                        .role(Role::ListBox)
                        .aria_label(tr("Commands"))
                        .max_h(px(360.))
                        .overflow_y_scroll()
                        .track_scroll(&scroll)
                        .children(items)
                        .when(empty, |d| d.child(div().p_3().text_sm().text_color(t.muted).child(tr(NONE)))),
                );
            deferred(
                anchored().position(point(px(0.), px(0.))).child(
                    div()
                        .id("ripplet-palette-backdrop")
                        .occlude()
                        .w(viewport.width)
                        .h(viewport.height)
                        .flex()
                        .justify_center()
                        .items_start()
                        .bg(gpui::hsla(0., 0., 0., 0.35))
                        .on_mouse_down(MouseButton::Left, move |_, _, _| close())
                        .child(card),
                ),
            )
            .with_priority(2)
            .into_any_element()
        }
    })
    // Driven only by its own signals, and drawn over the window when open:
    // skip it when an ancestor re-renders.
    .cached(crate::overlay::closed_overlay())
}

/// The command at `i` of `len`, as a screen reader says it.
fn place(c: &CommandInfo, i: usize, len: usize) -> String {
    let (at, of) = ((i + 1).to_string(), len.to_string());
    tr_with("{item}, {at} of {of}", &[("item", &spoken(c)), ("at", &at), ("of", &of)]).to_string()
}

/// A command as a screen reader says it.
fn spoken(c: &CommandInfo) -> String {
    let unavailable = if c.enabled { String::new() } else { format!(", {}", tr("unavailable")) };
    match &c.category {
        Some(category) => format!("{category}: {}{unavailable}", c.label),
        None => format!("{}{unavailable}", c.label),
    }
}

fn remember(id: &SharedString) {
    RECENTLY_RUN.with(|r| {
        let mut r = r.borrow_mut();
        r.retain(|x| x != id);
        r.insert(0, id.clone());
        r.truncate(RECENT);
    });
}

/// Commands the palette can run, best first.
fn ranked(all: &[CommandInfo], query: &str) -> Vec<CommandInfo> {
    let recent = RECENTLY_RUN.with(|r| r.borrow().clone());
    let recency = |id: &SharedString| recent.iter().position(|r| r == id).map_or(0, |i| (RECENT - i) as i32);
    let mut scored: Vec<(i32, &CommandInfo)> = all
        .iter()
        .filter(|c| c.in_palette)
        .filter_map(|c| {
            let text = match &c.category {
                Some(cat) => format!("{cat}: {}", c.label),
                None => c.label.to_string(),
            };
            // By another name too, a little after a label that fits as well.
            let others = crate::command::other_names(&c.id);
            let other = others.iter().filter_map(|name| fuzzy_score(query, name)).max().map(|s| s - 4);
            let score = fuzzy_score(query, &text).max(other)?;
            // Enabled commands first; recent ones get a small boost.
            Some((score + recency(&c.id) * 2 + if c.enabled { 1000 } else { 0 }, c))
        })
        .collect();
    scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    scored.into_iter().map(|(_, c)| c.clone()).collect()
}

/// Whether `query`'s characters appear in order in `text` (ignoring case),
/// and how well: matches at word starts and runs of consecutive
/// characters score higher. `None` if they don't all appear.
pub(crate) fn fuzzy_score(query: &str, text: &str) -> Option<i32> {
    let query: Vec<char> =
        query.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect();
    if query.is_empty() {
        return Some(0);
    }
    let text: Vec<char> = text.chars().collect();
    let mut score = 0;
    let mut qi = 0;
    let mut previous_match: Option<usize> = None;
    for (i, ch) in text.iter().enumerate() {
        if qi == query.len() {
            break;
        }
        if ch.to_lowercase().eq(std::iter::once(query[qi])) {
            let word_start =
                i == 0 || !text[i - 1].is_alphanumeric() || (ch.is_uppercase() && text[i - 1].is_lowercase());
            score += 1;
            if word_start {
                score += 8;
            }
            if previous_match == Some(i.wrapping_sub(1)) {
                // A run of typed characters beats scattered word starts.
                score += 10;
            }
            previous_match = Some(i);
            qi += 1;
        }
    }
    (qi == query.len()).then_some(score - text.len() as i32 / 8)
}

#[cfg(test)]
mod tests {
    use super::fuzzy_score;

    #[test]
    fn commands_are_found_by_their_other_names() {
        let info = |id: &'static str, label: &'static str| crate::command::CommandInfo {
            id: id.into(),
            label: label.into(),
            category: Some("Document".into()),
            description: None,
            keys: None,
            params: Vec::new(),
            enabled: true,
            in_palette: true,
            automatable: true,
        };
        crate::command::also_called("test.optimize", "Compress");
        let all = [info("test.close", "Close"), info("test.optimize", "Reduce Size")];
        let found = |q: &str| super::ranked(&all, q).iter().map(|c| c.id.to_string()).collect::<Vec<_>>();
        assert_eq!(found("compress"), ["test.optimize"]);
        assert_eq!(found("reduce"), ["test.optimize"]);
        assert!(found("zzz").is_empty());
    }

    #[test]
    fn fuzzy_matching_prefers_word_starts_and_runs() {
        assert!(fuzzy_score("xyz", "Save as").is_none());
        assert_eq!(fuzzy_score("", "anything"), Some(0));
        let sa = |t| fuzzy_score("sa", t).unwrap();
        assert!(sa("File: Save as") > sa("File: Close all"), "word start beats mid-word");
        assert!(
            fuzzy_score("save", "File: Save").unwrap()
                > fuzzy_score("save", "Sort Ascending Very Early").unwrap()
        );
        assert!(fuzzy_score("ADDL", "Layer: Add layer").is_some(), "case-insensitive subsequence");
    }
}
