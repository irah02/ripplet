//! Notes: a small, complete note-taking app built on Ripplet.
//!
//! Shows persisted state, a filtered virtual list, keyed editors, text
//! inputs, context menus, a confirmation dialog, toasts, shortcuts and
//! application menus.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod model;

use model::{Note, Row};
use ripplet::gpui::FontWeight;
use ripplet::prelude::*;

fn main() {
    App::new("Notes").app_id("dev.ripplet.Notes").size(960., 640.).run(|| {
        component(|| {
            // Saved to the app's data folder on every change.
            let notes = Notes::new(persisted("notes", model::welcome()));
            move |_, _| app(notes)
        })
    });
}

/// The app's state. `Copy`: a bundle of signals, handed to every view.
#[derive(Clone, Copy)]
struct Notes {
    all: Signal<Vec<Note>>,
    selected: Signal<Option<u64>>,
    query: Signal<String>,
    /// The note the delete dialog asks about.
    pending_delete: Signal<Option<u64>>,
    delete_open: Signal<bool>,
}

impl Notes {
    fn new(all: Signal<Vec<Note>>) -> Self {
        let first = all.with_untracked(|n| model::rows(n, "").first().map(|r| r.id));
        Notes {
            all,
            selected: signal(first),
            query: signal(String::new()),
            pending_delete: signal(None),
            delete_open: signal(false),
        }
    }

    fn create(&self) {
        let mut id = 0;
        self.all.update(|n| id = model::create(n));
        batch(|| {
            // Clear the search so the new note is visible.
            self.query.set(String::new());
            self.selected.set(Some(id));
        });
    }

    fn ask_delete(&self, id: u64) {
        batch(|| {
            self.pending_delete.set(Some(id));
            self.delete_open.set(true);
        });
    }

    fn confirm_delete(&self) {
        let Some(id) = self.pending_delete.get_untracked() else { return };
        let mut next = None;
        self.all.update(|n| next = model::delete(n, id));
        batch(|| {
            if self.selected.get_untracked() == Some(id) {
                self.selected.set(next);
            }
            self.pending_delete.set(None);
            self.delete_open.set(false);
        });
        toast::info("Note deleted");
    }
}

fn app(notes: Notes) -> Component {
    component_with(move |_, cx| {
        set_app_menus(
            cx,
            vec![
                AppMenu::new(
                    "File",
                    vec![
                        MenuItem::new("New note", move || notes.create()).hint("Ctrl+N"),
                        MenuItem::separator(),
                        MenuItem::with_app("Quit", |_, cx| cx.quit()).hint("Ctrl+Q"),
                    ],
                ),
                AppMenu::new(
                    "Edit",
                    vec![
                        MenuItem::new("Delete note", move || {
                            if let Some(id) = notes.selected.get_untracked() {
                                notes.ask_delete(id);
                            }
                        })
                        .danger(),
                    ],
                ),
            ],
        );
        shortcut("mod-n", move |_, _| notes.create());
        shortcut("mod-q", |_, cx| cx.quit());
        move |_, _| {
            let t = use_theme();
            div()
                .size_full()
                .flex()
                .flex_col()
                .bg(t.background)
                .text_color(t.text)
                .child(menu_bar())
                .child(div().flex_1().min_h_0().flex().child(sidebar(notes)).child(editor_pane(notes)))
                .child(delete_dialog(notes))
        }
    })
}

fn sidebar(notes: Notes) -> Component {
    component(move || {
        // Recomputed when notes or the query change; the list only re-renders
        // when the rows themselves differ.
        let rows = derived(move || notes.all.with(|n| model::rows(n, &notes.query.get())));
        move |_, _| {
            let t = use_theme();
            let list = if rows.with(Vec::is_empty) {
                div().p_4().child(ui::muted("No notes match.")).into_any_element()
            } else {
                virtual_list("notes", rows, move |_, row: &Row| note_row(notes, row))
                    .flex_1()
                    .into_any_element()
            };
            div()
                .w(px(280.))
                .h_full()
                .flex()
                .flex_col()
                .border_r_1()
                .border_color(t.border)
                .bg(t.surface)
                .child(
                    ui::row()
                        .p_3()
                        .child(div().flex_1().child(text_input(notes.query).placeholder("Search notes")))
                        .child(
                            ui::button("new-note", "New", Variant::Primary)
                                .on_click(move |_, _, _| notes.create()),
                        ),
                )
                .child(list)
        }
    })
}

fn note_row(notes: Notes, row: &Row) -> ContextMenu {
    let t = use_theme();
    let id = row.id;
    let selected = notes.selected.get() == Some(id);
    let item = div()
        .id(("note", id))
        .debug_selector(move || format!("note-{id}"))
        .h(px(60.))
        .px_4()
        .flex()
        .flex_col()
        .justify_center()
        .gap_0p5()
        .cursor_pointer()
        .when(selected, |d| d.bg(t.accent.opacity(0.16)))
        .hover(move |s| s.bg(t.border.opacity(0.5)))
        .on_click(move |_, _, _| notes.selected.set(Some(id)))
        .child(div().text_sm().font_weight(FontWeight::MEDIUM).truncate().child(row.title.clone()))
        .child(div().text_xs().text_color(t.muted).truncate().child(row.snippet.clone()));
    context_menu(("note-menu", id), item, move || {
        vec![
            MenuItem::new("Open", move || notes.selected.set(Some(id))),
            MenuItem::separator(),
            MenuItem::new("Delete", move || notes.ask_delete(id)).danger(),
        ]
    })
    .key(("note-menu", id))
}

fn editor_pane(notes: Notes) -> Component {
    component(move || {
        move |_, _| {
            let open = notes.selected.get().filter(|id| notes.all.with(|n| n.iter().any(|x| x.id == *id)));
            let pane = div().flex_1().min_w_0().h_full();
            match open {
                Some(id) => pane.child(editor(notes, id)),
                None => pane
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ui::muted("Select a note, or press Ctrl+N.")),
            }
        }
    })
}

/// Editing one note. Keyed by the note's id, so switching notes builds a
/// fresh editor with that note's text.
fn editor(notes: Notes, id: u64) -> Component {
    component(move || {
        let note = notes.all.with_untracked(|n| n.iter().find(|x| x.id == id).cloned()).unwrap_or_default();
        let is_new = note.title.is_empty() && note.body.is_empty();
        let title = signal(note.title);
        let body = signal(note.body);
        // Write edits back into the list (and so to disk).
        effect(move || {
            let (title, body) = (title.get(), body.get());
            untrack(|| notes.all.update(|n| _ = model::edit(n, id, &title, &body)));
        });
        let words =
            derived(move || Note { title: title.get(), body: body.get(), ..Note::default() }.word_count());
        move |_, _| {
            let title_input = text_input(title).placeholder("Title").text_size(px(22.));
            let title_input = if is_new { title_input.autofocus() } else { title_input };
            div()
                .size_full()
                .flex()
                .flex_col()
                .gap_3()
                .p_6()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title_input))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(text_area(body).rows(12, 40).placeholder("Write something…")),
                )
                .child(
                    ui::row()
                        .justify_between()
                        .child(ui::muted(match words.get() {
                            1 => "1 word".to_owned(),
                            n => format!("{n} words"),
                        }))
                        .child(
                            ui::button("delete-note", "Delete", Variant::Danger)
                                .on_click(move |_, _, _| notes.ask_delete(id)),
                        ),
                )
        }
    })
    .key(("editor", id))
}

fn delete_dialog(notes: Notes) -> Component {
    modal(notes.delete_open, "Delete this note?", move || {
        let name = notes
            .pending_delete
            .get()
            .and_then(|id| {
                notes.all.with(|n| n.iter().find(|x| x.id == id).map(|x| x.display_title().to_owned()))
            })
            .unwrap_or_default();
        ui::column()
            .gap_4()
            .child(ui::muted(format!("“{name}” will be deleted. This can't be undone.")))
            .child(
                ui::row()
                    .justify_end()
                    .child(
                        ui::button("cancel-delete", "Cancel", Variant::Ghost)
                            .on_click(move |_, _, _| notes.delete_open.set(false)),
                    )
                    .child(
                        ui::button("confirm-delete", "Delete", Variant::Danger)
                            .on_click(move |_, _, _| notes.confirm_delete()),
                    ),
            )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripplet::testing::{click, exists, mount_app, press, type_text};

    fn state() -> Notes {
        Notes::new(signal(model::welcome()))
    }

    fn titles(notes: Notes) -> Vec<String> {
        notes.all.with_untracked(|n| model::rows(n, "").into_iter().map(|r| r.title).collect())
    }

    #[gpui::test]
    fn new_note_is_selected_and_edits_save(cx: &mut gpui::TestAppContext) {
        let notes = state();
        let cx = mount_app(cx, move || app(notes));
        assert!(exists(cx, "note-1"));

        click(cx, "new-note");
        assert_eq!(notes.selected.get_untracked(), Some(2));
        // The new note's title field has focus.
        type_text(cx, "Shopping");
        assert_eq!(titles(notes), ["Shopping", "Welcome to Notes"]);
        assert!(exists(cx, "note-2"));
    }

    #[gpui::test]
    fn search_filters_the_sidebar(cx: &mut gpui::TestAppContext) {
        let notes = state();
        let cx = mount_app(cx, move || app(notes));
        click(cx, "new-note");
        type_text(cx, "Shopping");

        notes.query.set("welcome".into());
        assert!(exists(cx, "note-1"));
        assert!(!exists(cx, "note-2"));
        notes.query.set("zzz".into());
        assert!(!exists(cx, "note-1"));
    }

    #[gpui::test]
    fn delete_asks_first_then_selects_the_next_note(cx: &mut gpui::TestAppContext) {
        let notes = state();
        let cx = mount_app(cx, move || app(notes));
        click(cx, "new-note");
        type_text(cx, "Doomed");

        click(cx, "delete-note");
        click(cx, "cancel-delete");
        assert_eq!(notes.all.with_untracked(Vec::len), 2, "cancel keeps it");

        click(cx, "delete-note");
        click(cx, "confirm-delete");
        assert_eq!(titles(notes), ["Welcome to Notes"]);
        assert_eq!(notes.selected.get_untracked(), Some(1));
        assert!(!exists(cx, "note-2"));
    }

    #[gpui::test]
    fn shortcut_creates_a_note(cx: &mut gpui::TestAppContext) {
        let notes = state();
        let cx = mount_app(cx, move || app(notes));
        press(cx, if cfg!(target_os = "macos") { "cmd-n" } else { "ctrl-n" });
        assert_eq!(notes.all.with_untracked(Vec::len), 2);
    }
}
