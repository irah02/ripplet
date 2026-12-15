//! Notes and the operations on them. Plain data and functions: no UI.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: u64,
    pub title: String,
    pub body: String,
    /// Edit order: higher was edited more recently. A counter, not a clock,
    /// so ordering is exact and tests are deterministic.
    pub revision: u64,
}

impl Note {
    pub fn display_title(&self) -> &str {
        match self.title.trim() {
            "" => "Untitled",
            title => title,
        }
    }

    /// The first non-empty line of the body, shortened for the sidebar.
    pub fn snippet(&self) -> String {
        const MAX: usize = 60;
        let line = self.body.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
        match line.char_indices().nth(MAX) {
            Some((cut, _)) => format!("{}…", &line[..cut]),
            None => line.to_owned(),
        }
    }

    /// Case-insensitive match on title or body. An empty query matches all.
    pub fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        query.is_empty()
            || self.title.to_lowercase().contains(&query)
            || self.body.to_lowercase().contains(&query)
    }

    pub fn word_count(&self) -> usize {
        self.title.split_whitespace().count() + self.body.split_whitespace().count()
    }
}

/// One sidebar entry: only what the list shows, so editing a note's body
/// past its first line doesn't re-render the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: u64,
    pub title: String,
    pub snippet: String,
}

/// The notes matching `query`, most recently edited first.
pub fn rows(notes: &[Note], query: &str) -> Vec<Row> {
    let mut matching: Vec<&Note> = notes.iter().filter(|n| n.matches(query)).collect();
    matching.sort_by(|a, b| b.revision.cmp(&a.revision).then(b.id.cmp(&a.id)));
    matching
        .into_iter()
        .map(|n| Row { id: n.id, title: n.display_title().to_owned(), snippet: n.snippet() })
        .collect()
}

fn next_revision(notes: &[Note]) -> u64 {
    notes.iter().map(|n| n.revision).max().unwrap_or(0) + 1
}

/// Adds an empty note and returns its id.
pub fn create(notes: &mut Vec<Note>) -> u64 {
    let id = notes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
    let revision = next_revision(notes);
    notes.push(Note { id, revision, ..Note::default() });
    id
}

/// Sets a note's text. Returns whether anything changed; only a real change
/// moves the note to the top.
pub fn edit(notes: &mut [Note], id: u64, title: &str, body: &str) -> bool {
    let revision = next_revision(notes);
    let Some(note) = notes.iter_mut().find(|n| n.id == id) else { return false };
    if note.title == title && note.body == body {
        return false;
    }
    note.title = title.to_owned();
    note.body = body.to_owned();
    note.revision = revision;
    true
}

/// Removes a note. Returns the note to select next (the one below it in the
/// sidebar, else the one above), if any is left.
pub fn delete(notes: &mut Vec<Note>, id: u64) -> Option<u64> {
    let order = rows(notes, "");
    let at = order.iter().position(|r| r.id == id)?;
    notes.retain(|n| n.id != id);
    order.get(at + 1).or(at.checked_sub(1).and_then(|i| order.get(i))).map(|r| r.id)
}

/// What a first launch shows.
pub fn welcome() -> Vec<Note> {
    vec![Note {
        id: 1,
        title: "Welcome to Notes".into(),
        body: "Notes are saved as you type.\n\n\
               • Ctrl/⌘+N makes a new note\n\
               • Search filters by title and text\n\
               • Right-click a note in the sidebar to delete it"
            .into(),
        revision: 1,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: u64, title: &str, body: &str, revision: u64) -> Note {
        Note { id, title: title.into(), body: body.into(), revision }
    }

    #[test]
    fn rows_filter_and_sort_by_recent_edit() {
        let notes =
            vec![note(1, "Groceries", "milk", 1), note(2, "Ideas", "a MILK bar", 3), note(3, "Todo", "", 2)];
        let ids = |q| rows(&notes, q).iter().map(|r| r.id).collect::<Vec<_>>();
        assert_eq!(ids(""), [2, 3, 1]);
        assert_eq!(ids("milk"), [2, 1]);
        assert_eq!(ids("  TODO "), [3]);
        assert!(ids("nothing").is_empty());
    }

    #[test]
    fn titles_and_snippets() {
        assert_eq!(note(1, "  ", "", 1).display_title(), "Untitled");
        assert_eq!(note(1, "", "\n  \n second line \nthird", 1).snippet(), "second line");
        let long = "é".repeat(100);
        assert_eq!(note(1, "", &long, 1).snippet().chars().count(), 61);
        assert_eq!(note(1, "two words", "and three more", 1).word_count(), 5);
    }

    #[test]
    fn create_edit_and_delete() {
        let mut notes = welcome();
        let a = create(&mut notes);
        let b = create(&mut notes);
        assert_eq!((a, b), (2, 3));
        assert_eq!(rows(&notes, "")[0].id, b, "new notes go on top");

        assert!(edit(&mut notes, a, "A", "text"));
        assert!(!edit(&mut notes, a, "A", "text"), "unchanged text is not an edit");
        assert_eq!(rows(&notes, "")[0].id, a, "edited note moves to the top");

        // Sidebar order is now a, b, 1.
        assert_eq!(delete(&mut notes, b), Some(1), "selects the next one down");
        assert_eq!(delete(&mut notes, 1), Some(a), "or the one above at the end");
        assert_eq!(delete(&mut notes, a), None);
        assert_eq!(delete(&mut notes, 42), None, "unknown id");
    }
}
