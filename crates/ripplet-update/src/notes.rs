//! Drawing release notes.

use ripplet::gpui::FontWeight;
use ripplet::prelude::*;

/// Splits `**bold**` parts from the rest; every second piece is bold.
fn pieces(text: &str) -> Vec<(String, bool)> {
    let parts = text.replace('`', "");
    let parts = parts.split("**").enumerate();
    parts.filter(|(_, p)| !p.is_empty()).map(|(i, p)| (p.to_string(), i % 2 == 1)).collect()
}

/// `## Fixed`, but not `#42 is fixed`.
fn is_heading(line: &str) -> bool {
    line.starts_with('#') && line.trim_start_matches('#').starts_with(' ')
}

/// Release notes: headings, paragraphs and lists, as in CHANGELOG.md.
pub(crate) fn notes(text: &str) -> impl IntoElement {
    let t = use_theme();
    // Lines that continue an item or paragraph belong to it.
    let mut blocks: Vec<String> = Vec::new();
    let mut open = false;
    for line in text.lines() {
        let trimmed = line.trim();
        let starts = trimmed.starts_with("- ") || is_heading(trimmed);
        match blocks.last_mut().filter(|_| open && !starts && !trimmed.is_empty()) {
            Some(last) => {
                last.push(' ');
                last.push_str(trimmed);
            }
            None if !trimmed.is_empty() => blocks.push(trimmed.to_string()),
            None => {}
        }
        open = !trimmed.is_empty() && !is_heading(trimmed);
    }
    let line = |text: &str| {
        let mut plain = String::new();
        let mut bold = Vec::new();
        for (piece, strong) in pieces(text) {
            let from = plain.len();
            plain.push_str(&piece);
            if strong {
                bold.push((from..plain.len(), ripplet::gpui::HighlightStyle::from(FontWeight::SEMIBOLD)));
            }
        }
        ripplet::gpui::StyledText::new(plain).with_highlights(bold)
    };
    let block = move |text: &String| {
        if is_heading(text) {
            let heading = text.trim_start_matches('#').trim();
            return div().pt_1().font_weight(FontWeight::SEMIBOLD).child(line(heading));
        }
        match text.strip_prefix("- ") {
            Some(item) => div()
                .flex()
                .gap_2()
                .child(div().flex_none().text_color(t.muted).child("•"))
                .child(div().flex_1().min_w_0().child(line(item))),
            None => div().child(line(text)),
        }
    };
    div()
        .id("update-notes")
        .debug_selector(|| "update-notes".into())
        .max_h(px(360.))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_2()
        .text_size(t.scaled(13.))
        .line_height(t.scaled(19.))
        .children(blocks.iter().map(block))
}
