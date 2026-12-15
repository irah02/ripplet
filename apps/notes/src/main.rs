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
    App::new("Notes").app_id("dev.ripplet.Notes").size(960., 640.).automation(true).run(|| {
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
    /// Undo covers the notes themselves: creating, editing through
    /// commands, deleting.
    history: UndoHistory,
}

impl Notes {
    fn new(all: Signal<Vec<Note>>) -> Self {
        let first = all.with_untracked(|n| model::rows(n, "").first().map(|r| r.id));
        let history = UndoHistory::new();
        Notes { all: history.track(all), selected: signal(first), query: signal(String::new()), history }
    }

    fn exists(&self, id: u64) -> bool {
        self.all.with(|n| n.iter().any(|x| x.id == id))
    }

    fn create(&self, title: &str, body: &str) -> u64 {
        let mut id = 0;
        self.all.update(|n| {
            id = model::create(n);
            model::edit(n, id, title, body);
        });
        batch(|| {
            // Clear the search so the new note is visible.
            self.query.set(String::new());
            self.selected.set(Some(id));
        });
        id
    }

    fn delete(&self, id: u64) {
        let mut next = None;
        self.all.update(|n| next = model::delete(n, id));
        if self.selected.get_untracked() == Some(id) {
            self.selected.set(next);
        }
    }
}

/// Everything Notes can do, as commands: each one is a menu item, a
/// shortcut, a palette entry and an MCP tool for agents (`notes --mcp`).
fn register_commands(notes: Notes) {
    use ripplet::command::Value;
    let h = notes.history;
    let note_json = |n: &Note| command::json!({ "id": n.id, "title": n.title, "body": n.body });
    let find = move |id: u64| -> Result<Note, String> {
        notes.all.with_untracked(|n| n.iter().find(|x| x.id == id).cloned()).ok_or(format!("no note {id}"))
    };

    command::register(
        Command::new("note.new", "New note")
            .category("Note")
            .keys("mod-n")
            .description("Creates a note, optionally with a title and text, and opens it. Returns its id.")
            .param(Param::string("title", "Title").optional())
            .param(Param::string("body", "Text").optional())
            .undoable(h)
            .run_with(move |args| {
                let title: Option<String> = args.opt("title")?;
                let body: Option<String> = args.opt("body")?;
                let id = notes.create(title.as_deref().unwrap_or(""), body.as_deref().unwrap_or(""));
                Ok(command::json!({ "id": id }))
            }),
    );
    command::register(
        Command::new("note.delete", "Delete note")
            .category("Note")
            .keys("mod-shift-backspace")
            .description("Deletes a note (the open one if no id is given). Undoable.")
            .param(Param::integer("id", "Which note").optional())
            .enabled_when(move || notes.selected.get().is_some_and(|id| notes.exists(id)))
            .undoable(h)
            .run_with(move |args| {
                let id = match args.opt::<u64>("id")? {
                    Some(id) => id,
                    None => notes.selected.get_untracked().ok_or("no note is open")?,
                };
                let title = find(id)?.display_title().to_owned();
                notes.delete(id);
                toast::info(format!("Deleted “{title}”. {} to undo.", command::format_keys("mod-z")));
                Ok(Value::Null)
            }),
    );
    command::register(
        Command::new("note.list", "List notes")
            .description(
                "Lists notes (id, title, first line), most recently edited first, optionally filtered.",
            )
            .param(Param::string("query", "Search text").optional())
            .hide_from_palette()
            .run_with(move |args| {
                let query: String = args.opt("query")?.unwrap_or_default();
                let rows = notes.all.with_untracked(|n| model::rows(n, &query));
                Ok(rows
                    .iter()
                    .map(|r| command::json!({ "id": r.id, "title": r.title, "snippet": r.snippet }))
                    .collect())
            }),
    );
    command::register(
        Command::new("note.read", "Read note")
            .description("Returns a note's title and full text.")
            .param(Param::integer("id", "Which note"))
            .hide_from_palette()
            .run_with(move |args| Ok(note_json(&find(args.get("id")?)?))),
    );
    command::register(
        Command::new("note.write", "Write note")
            .description("Replaces a note's title and/or text. Undoable.")
            .param(Param::integer("id", "Which note"))
            .param(Param::string("title", "New title").optional())
            .param(Param::string("body", "New text").optional())
            .hide_from_palette()
            .undoable(h)
            .run_with(move |args| {
                let note = find(args.get("id")?)?;
                let title: String = args.opt("title")?.unwrap_or(note.title);
                let body: String = args.opt("body")?.unwrap_or(note.body);
                notes.all.update(|n| _ = model::edit(n, note.id, &title, &body));
                Ok(Value::Null)
            }),
    );
    command::register(
        Command::new("note.open", "Open note")
            .description("Shows a note in the editor.")
            .param(Param::integer("id", "Which note"))
            .hide_from_palette()
            .run_with(move |args| {
                let id = find(args.get("id")?)?.id;
                notes.selected.set(Some(id));
                Ok(Value::Null)
            }),
    );
    command::register(
        Command::new("note.search", "Search notes")
            .category("Note")
            .description("Filters the sidebar.")
            .param(Param::string("query", "Search text"))
            .run_with(move |args| {
                notes.query.set(args.get("query")?);
                Ok(Value::Null)
            }),
    );
    h.commands();
}

fn app(notes: Notes) -> Component {
    component_with(move |_, cx| {
        register_commands(notes);
        // Rebuilt when commands come and go or change state.
        app_menus(cx, move || {
            vec![
                AppMenu::new(
                    "File",
                    vec![
                        command::menu_item("note.new"),
                        MenuItem::separator(),
                        MenuItem::with_app("Quit", |_, cx| cx.quit()).hint(command::format_keys("mod-q")),
                    ],
                ),
                AppMenu::new(
                    "Edit",
                    vec![
                        command::menu_item("edit.undo"),
                        command::menu_item("edit.redo"),
                        MenuItem::separator(),
                        command::menu_item("note.delete").danger(),
                    ],
                ),
                AppMenu::new("View", vec![command::menu_item("palette.open")]),
            ]
        });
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
                .child(command_palette())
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
                                .on_click(move |_, _, _| command::trigger("note.new", Args::new())),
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
            MenuItem::new("Delete", move || command::trigger("note.delete", Args::new().with("id", id)))
                .danger(),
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
        // Write edits back into the list (and so to disk)...
        effect(move || {
            let (title, body) = (title.get(), body.get());
            untrack(|| notes.all.update(|n| _ = model::edit(n, id, &title, &body)));
        });
        // ...and show changes made elsewhere (undo, an agent's `note.write`).
        effect(move || {
            let stored =
                notes.all.with(|n| n.iter().find(|x| x.id == id).map(|x| (x.title.clone(), x.body.clone())));
            if let Some((t, b)) = stored {
                untrack(|| {
                    if title.get() != t {
                        title.set(t);
                    }
                    if body.get() != b {
                        body.set(b);
                    }
                });
            }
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
                        .child(ui::button("delete-note", "Delete", Variant::Danger).on_click(
                            move |_, _, _| command::trigger("note.delete", Args::new().with("id", id)),
                        )),
                )
        }
    })
    .key(("editor", id))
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
    fn delete_selects_the_next_note_and_undo_brings_it_back(cx: &mut gpui::TestAppContext) {
        let notes = state();
        let cx = mount_app(cx, move || app(notes));
        click(cx, "new-note");
        type_text(cx, "Doomed");

        click(cx, "delete-note");
        assert_eq!(titles(notes), ["Welcome to Notes"]);
        assert_eq!(notes.selected.get_untracked(), Some(1));
        assert!(!exists(cx, "note-2"));

        command::run("edit.undo", Args::new()).unwrap();
        assert_eq!(titles(notes), ["Doomed", "Welcome to Notes"], "the deleted note, with its text");
        assert!(exists(cx, "note-2"));
    }

    #[gpui::test]
    fn agents_can_list_read_and_write_notes(cx: &mut gpui::TestAppContext) {
        use ripplet::automation::handle_mcp;
        let notes = state();
        let cx = mount_app(cx, move || app(notes));
        let call = |name: &str, args: command::Value| {
            let reply = handle_mcp(&command::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": name, "arguments": args}}))
            .unwrap();
            assert_eq!(reply["result"]["isError"], false, "{reply}");
            reply["result"]["content"][0]["text"].as_str().unwrap().to_owned()
        };
        let made = call("note_new", command::json!({"title": "From agent", "body": "Hello"}));
        assert_eq!(made, r#"{"id":2}"#);
        assert!(call("note_list", command::json!({"query": "agent"})).contains("From agent"));

        // The open editor shows an agent's edit, and keeps it.
        call("note_write", command::json!({"id": 2, "body": "Rewritten"}));
        ripplet::testing::settle(cx);
        assert!(call("note_read", command::json!({"id": 2})).contains("Rewritten"));
        command::run("edit.undo", Args::new()).unwrap();
        assert!(
            call("note_read", command::json!({"id": 2})).contains("Hello"),
            "undo reverts the agent's write"
        );
    }

    #[gpui::test]
    fn shortcut_creates_a_note(cx: &mut gpui::TestAppContext) {
        let notes = state();
        let cx = mount_app(cx, move || app(notes));
        press(cx, if cfg!(target_os = "macos") { "cmd-n" } else { "ctrl-n" });
        assert_eq!(notes.all.with_untracked(Vec::len), 2);
    }
}
