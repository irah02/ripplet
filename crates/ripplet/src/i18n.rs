//! Other languages: translated texts, plurals, numbers, and languages written
//! from right to left.
//!
//! ```
//! use ripplet::i18n::{self, tr, tr_count, tr_with};
//!
//! // In the root component's setup. Texts usually come from files:
//! // `i18n::add("de", include_str!("../lang/de.json"))`.
//! i18n::add(
//!     "de",
//!     r#"{
//!         "Save": "Speichern",
//!         "Hello {name}": "Hallo {name}",
//!         "{n} files": { "one": "{n} Datei", "other": "{n} Dateien" }
//!     }"#,
//! )
//! .unwrap();
//! i18n::set_language("de-AT");
//!
//! assert_eq!(tr("Save"), "Speichern");
//! assert_eq!(tr_with("Hello {name}", &[("name", "Ada")]), "Hallo Ada");
//! assert_eq!(tr_count("{n} files", 1), "1 Datei");
//! assert_eq!(tr("Not translated yet"), "Not translated yet");
//! ```
//!
//! The text in the app's own language is the key, so an app reads as before
//! and a missing translation shows the original. All of it is reactive: what
//! is drawn with these functions is drawn again when the language changes.
//!
//! Labels and categories of [`Command`](crate::Command)s are looked up by
//! themselves, in menus and the palette. So are the few texts Ripplet shows:
//! [`library_texts`] lists them for your translators.
//!
//! **From right to left.** In Arabic, Hebrew and the like ([`is_rtl`]),
//! [`ui::row`](crate::ui::row) runs from the right and
//! [`ui::page`](crate::ui::page) puts text there. GPUI has no mirrored layout,
//! so what you place by hand (`flex_row`, `left_2`, `pl_4`) has to ask.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};

use gpui::SharedString;
use ripplet_reactive::{Root, Signal, signal};
use serde::Deserialize;

/// A translation: one text, or one per plural form.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
enum Entry {
    Text(SharedString),
    Plural(BTreeMap<String, SharedString>),
}

#[derive(Clone, Copy)]
struct State {
    language: Signal<SharedString>,
    /// Bumped when texts are added.
    texts: Signal<u64>,
}

thread_local! {
    static STATE: Cell<Option<State>> = const { Cell::new(None) };
    /// By language, in lower case: `de`, `pt-br`.
    static TEXTS: RefCell<HashMap<String, HashMap<String, Entry>>> = RefCell::default();
}

fn state() -> State {
    match STATE.get().filter(|s| s.language.is_alive()) {
        Some(state) => state,
        None => {
            let (root, state) = Root::new(|| State { language: signal("en".into()), texts: signal(0) });
            std::mem::forget(root); // app-lifetime
            STATE.set(Some(state));
            state
        }
    }
}

/// `de_DE.UTF-8` and `de-DE` as `de-de`.
fn normal(tag: &str) -> String {
    tag.split(['.', '@']).next().unwrap_or_default().trim().replace('_', "-").to_lowercase()
}

/// `pt-br`, then `pt`.
fn and_shorter(tag: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(tag), |t| t.rsplit_once('-').map(|(shorter, _)| shorter))
}

/// Adds texts of a language (`"de"`, `"pt-BR"`), from a JSON object of the
/// originals and their translations. A text that is there already is replaced.
///
/// One that depends on a number has an object of plural forms instead, named
/// as [Unicode does](https://www.unicode.org/cldr/charts/latest/supplemental/language_plural_rules.html):
/// `one`, `two`, `few`, `many`, `other`. See [`tr_count`].
pub fn add(language: &str, json: &str) -> Result<(), String> {
    const FORMS: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];
    let texts: HashMap<String, Entry> =
        serde_json::from_str(json).map_err(|e| format!("texts of `{language}`: {e}"))?;
    for (text, entry) in &texts {
        let Entry::Plural(forms) = entry else { continue };
        if let Some(form) = forms.keys().find(|f| !FORMS.contains(&f.as_str())) {
            return Err(format!("texts of `{language}`: `{text}` has an unknown plural form `{form}`"));
        }
        if !forms.contains_key("other") {
            return Err(format!("texts of `{language}`: `{text}` has no form `other`"));
        }
    }
    TEXTS.with(|t| t.borrow_mut().entry(normal(language)).or_default().extend(texts));
    state().texts.update(|n| *n += 1);
    Ok(())
}

/// The languages texts were added for, sorted. Reactive.
pub fn languages() -> Vec<SharedString> {
    state().texts.get();
    let mut all: Vec<SharedString> = TEXTS.with(|t| t.borrow().keys().map(SharedString::from).collect());
    all.sort();
    all
}

/// The language in use, in lower case: `en` until one is set. Reactive.
pub fn language() -> SharedString {
    state().language.get()
}

/// Shows the app in this language from now on. To remember the choice, keep
/// it in a [`persisted`](crate::persisted) signal.
pub fn set_language(language: &str) {
    let (state, language) = (state(), normal(language));
    if state.language.with_untracked(|l| *l != language) {
        state.language.set(language.into());
    }
}

/// The first language the user's system asks for that `offered` has, by its
/// main part if need be (`de` for `de-AT`).
///
/// ```no_run
/// # use ripplet::i18n;
/// i18n::set_language(&i18n::system_language(&["en", "de", "ar"]).unwrap_or("en".into()));
/// ```
pub fn system_language(offered: &[&str]) -> Option<SharedString> {
    best(sys_locale::get_locales(), offered)
}

fn best(wanted: impl IntoIterator<Item = String>, offered: &[&str]) -> Option<SharedString> {
    wanted.into_iter().find_map(|wanted| {
        let wanted = normal(&wanted);
        and_shorter(&wanted)
            .find_map(|w| offered.iter().find(|o| normal(o) == w))
            .map(|o| SharedString::from(o.to_string()))
    })
}

fn find(text: &str) -> Option<Entry> {
    let state = state();
    state.texts.get();
    state.language.with(|language| {
        TEXTS.with(|t| {
            let t = t.borrow();
            and_shorter(language).find_map(|l| t.get(l)?.get(text).cloned())
        })
    })
}

/// `text` in the language in use, or `text` itself. Reactive.
pub fn tr(text: impl Into<SharedString>) -> SharedString {
    let text = text.into();
    match find(&text) {
        Some(Entry::Text(translated)) => translated,
        Some(Entry::Plural(forms)) => forms.get("other").cloned().unwrap_or(text),
        None => text,
    }
}

/// Like [`tr`], with each `{name}` in the translation replaced by its value.
pub fn tr_with(text: &str, values: &[(&str, &str)]) -> SharedString {
    fill(&tr(SharedString::from(text.to_string())), values).into()
}

/// Like [`tr`], in the plural form for `n`, with `{n}` replaced by it as the
/// language writes numbers. Without a translation the original is used, so
/// add one for the app's own language too: `1 file`, `2 files`.
pub fn tr_count(text: &str, n: i64) -> SharedString {
    let language = language();
    let chosen = match find(text) {
        Some(Entry::Text(translated)) => translated,
        Some(Entry::Plural(forms)) => forms
            .get(plural_form(&language, n.unsigned_abs()))
            .or_else(|| forms.get("other"))
            .cloned()
            .unwrap_or_else(|| text.to_string().into()),
        None => text.to_string().into(),
    };
    fill(&chosen, &[("n", &number(n as f64, 0))]).into()
}

/// One pass, so that a value with braces in it stays as it is.
fn fill(text: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let value = rest.find('}').and_then(|end| {
            let (_, value) = values.iter().find(|(name, _)| *name == &rest[1..end])?;
            Some((end, value))
        });
        match value {
            Some((end, value)) => {
                out.push_str(value);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

/// The plural form whole numbers take, after Unicode's CLDR.
fn plural_form(language: &str, n: u64) -> &'static str {
    let (tens, hundreds) = (n % 10, n % 100);
    let main = language.split('-').next().unwrap_or_default();
    match main {
        "ja" | "zh" | "ko" | "vi" | "th" | "id" | "ms" | "lo" | "my" | "km" | "yue" => "other",
        "fr" | "hy" | "hi" | "bn" | "fa" | "gu" | "kn" | "am" | "zu" | "as" if n <= 1 => "one",
        "pt" if n <= 1 && language != "pt-pt" => "one",
        "ak" | "ln" | "mg" | "pa" | "ti" | "wa" if n <= 1 => "one",
        "si" | "fil" | "tl" if n <= 1 => "one",
        "fil" | "tl" if ![4, 6, 9].contains(&tens) => "one",
        "fr" | "es" | "it" | "pt" | "ca" if n != 0 && n.is_multiple_of(1_000_000) => "many",
        "ru" | "uk" | "be" => match (tens, hundreds) {
            (1, h) if h != 11 => "one",
            (2..=4, h) if !(12..=14).contains(&h) => "few",
            _ => "many",
        },
        "sr" | "hr" | "bs" => match (tens, hundreds) {
            (1, h) if h != 11 => "one",
            (2..=4, h) if !(12..=14).contains(&h) => "few",
            _ => "other",
        },
        "pl" => match (n, tens, hundreds) {
            (1, ..) => "one",
            (_, 2..=4, h) if !(12..=14).contains(&h) => "few",
            _ => "many",
        },
        "cs" | "sk" => match n {
            1 => "one",
            2..=4 => "few",
            _ => "other",
        },
        "sl" => match hundreds {
            1 => "one",
            2 => "two",
            3 | 4 => "few",
            _ => "other",
        },
        "lt" => match (tens, hundreds) {
            (1, h) if !(11..=19).contains(&h) => "one",
            (2..=9, h) if !(11..=19).contains(&h) => "few",
            _ => "other",
        },
        "lv" => match (tens, hundreds) {
            (0, _) | (_, 11..=19) => "zero",
            (1, _) => "one",
            _ => "other",
        },
        "ro" | "mo" => match (n, hundreds) {
            (1, _) => "one",
            (0, _) | (_, 1..=19) => "few",
            _ => "other",
        },
        "is" | "mk" if tens == 1 && hundreds != 11 => "one",
        "is" | "mk" => "other",
        "he" | "iw" => match n {
            1 => "one",
            2 => "two",
            _ => "other",
        },
        "ga" => match n {
            1 => "one",
            2 => "two",
            3..=6 => "few",
            7..=10 => "many",
            _ => "other",
        },
        "cy" => match n {
            0 => "zero",
            1 => "one",
            2 => "two",
            3 => "few",
            6 => "many",
            _ => "other",
        },
        "ar" => match (n, hundreds) {
            (0, _) => "zero",
            (1, _) => "one",
            (2, _) => "two",
            (_, 3..=10) => "few",
            (_, 11..) => "many",
            _ => "other",
        },
        _ if n == 1 => "one",
        _ => "other",
    }
}

/// `value` as the language in use writes numbers, with `decimals` places:
/// `1,234.5` in English, `1.234,5` in German. Always with the digits 0 to 9.
/// Reactive.
pub fn number(value: f64, decimals: usize) -> String {
    format_number(&language(), value, decimals)
}

fn format_number(language: &str, value: f64, decimals: usize) -> String {
    if !value.is_finite() {
        return if value.is_nan() {
            "NaN"
        } else if value > 0. {
            "∞"
        } else {
            "-∞"
        }
        .into();
    }
    // Neither breaks over two lines.
    const SPACE: &str = "\u{a0}";
    const NARROW: &str = "\u{202f}";
    let main = language.split('-').next().unwrap_or_default();
    // Between groups of digits, before the decimals, and how many digits
    // there must be before the first group.
    let (group, point, least) = match (main, language) {
        (_, "de-ch" | "de-li" | "it-ch") => ("’", ".", 1),
        (_, "de-at") => (SPACE, ",", 1),
        (_, "pt-pt") => (SPACE, ",", 2),
        (_, "fr-ch") => (NARROW, ",", 1),
        (_, "es-mx" | "es-us" | "es-pr" | "es-419" | "es-gt" | "es-pe") => (",", ".", 1),
        ("fr", _) => (NARROW, ",", 1),
        ("es" | "ca", _) => (".", ",", 2),
        (
            "de" | "it" | "nl" | "pt" | "id" | "tr" | "da" | "el" | "vi" | "ro" | "hr" | "sr" | "bs" | "sl"
            | "mk" | "is" | "gl",
            _,
        ) => (".", ",", 1),
        ("pl" | "bg", _) => (SPACE, ",", 2),
        (
            "ru" | "uk" | "be" | "cs" | "sk" | "sv" | "nb" | "no" | "nn" | "fi" | "hu" | "lt" | "lv" | "et"
            | "kk" | "hy" | "ka",
            _,
        ) => (SPACE, ",", 1),
        _ => (",", ".", 1),
    };
    let text = format!("{:.decimals$}", value.abs());
    let (whole, rest) = text.split_once('.').unwrap_or((&text, ""));
    let mut grouped = String::new();
    // In India, after the first three: 12,34,567.
    let by_twos =
        ["hi", "bn", "mr", "ta", "te", "gu", "kn", "ml", "pa"].contains(&main) || language == "en-in";
    for (i, digit) in whole.chars().enumerate() {
        let left = whole.len() - i;
        let edge = if by_twos && left > 3 { (left - 3).is_multiple_of(2) } else { left.is_multiple_of(3) };
        if i > 0 && edge && whole.len() >= 3 + least {
            grouped.push_str(group);
        }
        grouped.push(digit);
    }
    // No "-0".
    let sign = if value < 0. && text.chars().any(|c| ('1'..='9').contains(&c)) { "-" } else { "" };
    let point = if rest.is_empty() { "" } else { point };
    format!("{sign}{grouped}{point}{rest}")
}

/// Whether the language in use is written from right to left. Reactive.
pub fn is_rtl() -> bool {
    state().language.with(|l| rtl(l))
}

fn rtl(language: &str) -> bool {
    const SCRIPTS: [&str; 6] = ["arab", "hebr", "syrc", "thaa", "nkoo", "adlm"];
    const LANGUAGES: [&str; 12] = ["ar", "he", "iw", "fa", "ur", "yi", "ps", "sd", "ckb", "ug", "dv", "syr"];
    let mut parts = language.split('-');
    let main = parts.next().unwrap_or_default();
    // A script says more than the language: `uz-Arab`, `ku-Latn`.
    match parts.find(|p| p.len() == 4 && p.chars().all(char::is_alphabetic)) {
        Some(script) => SCRIPTS.contains(&script),
        None => LANGUAGES.contains(&main),
    }
}

/// The texts Ripplet itself shows or has a screen reader say, for translating
/// with [`add`]. What is in braces is filled in and has to stay.
pub fn library_texts() -> &'static [&'static str] {
    &LIBRARY
}

const LIBRARY: [&str; 36] = [
    "Curve",
    "Gradient",
    "Add",
    "Cancel",
    "Change",
    "Close {name}",
    "Commands",
    "Edit",
    "Edit clip",
    "Enter a valid email address",
    "Find a command or its keys",
    "Hex colour",
    "Hide",
    "Hide Others",
    "No matching commands",
    "Press the new keys…",
    "Quit",
    "Redo",
    "Redo {step}",
    "Remove",
    "Reset",
    "Reset all",
    "Show All",
    "Show all commands",
    "The system may keep these keys for itself.",
    "Timeline",
    "Type a command…",
    "Undo",
    "Undo {step}",
    "Use it for both",
    "Use it here instead",
    "View",
    "unavailable",
    "{item}, {at} of {of}",
    "{keys} already runs {command}.",
    "{keys} is needed to use the app with the keyboard.",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plural_forms_follow_the_language() {
        let forms = |language: &str, numbers: &[u64]| -> Vec<&str> {
            numbers.iter().map(|n| plural_form(language, *n)).collect()
        };
        assert_eq!(forms("en", &[0, 1, 2, 11]), ["other", "one", "other", "other"]);
        assert_eq!(forms("fr", &[0, 1, 2, 1_000_000]), ["one", "one", "other", "many"]);
        assert_eq!((plural_form("pt-br", 0), plural_form("pt-pt", 0)), ("one", "other"));
        assert_eq!(forms("ja", &[0, 1, 2]), ["other"; 3]);
        let russian = ["one", "few", "many", "many", "many", "one", "few", "many"];
        assert_eq!(forms("ru", &[1, 2, 5, 11, 12, 21, 22, 111]), russian);
        assert_eq!(forms("pl", &[1, 2, 5, 12, 21, 22]), ["one", "few", "many", "many", "many", "few"]);
        assert_eq!(forms("cs", &[1, 3, 5]), ["one", "few", "other"]);
        assert_eq!(forms("lt", &[1, 2, 10, 11, 21]), ["one", "few", "other", "other", "one"]);
        assert_eq!(forms("ro", &[1, 0, 19, 20, 101]), ["one", "few", "few", "other", "few"]);
        let arabic = ["zero", "one", "two", "few", "many", "other", "few"];
        assert_eq!(forms("ar", &[0, 1, 2, 3, 11, 100, 103]), arabic);
        assert_eq!(forms("he", &[1, 2, 3]), ["one", "two", "other"]);
    }

    #[test]
    fn numbers_look_as_they_do_in_the_language() {
        let n = |language: &str, value: f64, decimals| {
            format_number(language, value, decimals).replace(['\u{a0}', '\u{202f}'], "_")
        };
        assert_eq!(n("en", 1234567.891, 2), "1,234,567.89");
        assert_eq!(n("de", -1234.5, 1), "-1.234,5");
        assert_eq!(n("fr-ca", 1234567., 0), "1_234_567");
        assert_eq!([n("es", 1234., 0), n("es", 12345., 0)], ["1234", "12.345"]);
        assert_eq!(n("hi", 1234567., 0), "12,34,567");
        assert_eq!(n("de-ch", 1000., 2), "1’000.00");
        assert_eq!([n("en", 999., 0), n("en", 0., 0), n("en", -0.001, 2)], ["999", "0", "0.00"]);
        assert_eq!([n("en", f64::NAN, 0), n("en", f64::NEG_INFINITY, 2)], ["NaN", "-∞"]);
    }

    #[test]
    fn the_nearest_language_is_used_and_missing_texts_stay() {
        add("pt", r#"{"Save": "Guardar", "Open": "Abrir"}"#).unwrap();
        add("pt-BR", r#"{"Save": "Salvar"}"#).unwrap();
        set_language("pt_BR.UTF-8");
        assert_eq!([tr("Save"), tr("Open"), tr("Close")], ["Salvar", "Abrir", "Close"]);
        assert_eq!(languages(), ["pt", "pt-br"]);
        assert!(add("de", r#"{"a": {"one": "x"}}"#).unwrap_err().contains("other"));
        assert!(add("de", r#"{"a": {"some": "x", "other": "y"}}"#).unwrap_err().contains("some"));
        assert!(add("de", "nope").is_err() && !languages().contains(&"de".into()));
        let wanted = |tags: &[&str]| best(tags.iter().map(ToString::to_string), &["en", "de", "pt-BR"]);
        assert_eq!(wanted(&["ja-JP", "de-AT", "en"]), Some("de".into()));
        assert_eq!((wanted(&["pt_BR"]), wanted(&["pt"]), wanted(&[])), (Some("pt-BR".into()), None, None));
    }

    #[test]
    fn values_are_filled_in_once_and_odd_braces_stay() {
        assert_eq!(fill("{a} {b} {c} {", &[("a", "{b}"), ("b", "2")]), "{b} 2 {c} {");
        assert_eq!(fill("ü{a}ü}", &[("a", "ß")]), "üßü}");
        assert_eq!(fill("{{a}}", &[("a", "1")]), "{1}");
        assert_eq!(tr_count("{n} files", 1200), "1,200 files");
    }

    #[test]
    fn scripts_say_which_way_a_language_runs() {
        assert!(["ar", "he-il", "fa", "uz-arab", "ur-pk"].into_iter().all(rtl));
        assert!(!["en", "ku-latn", "ar-latn", "", "arn"].into_iter().any(rtl));
    }

    /// So that none is shown that translators weren't told of.
    #[test]
    fn every_text_of_the_library_is_listed() {
        let mut found = 0;
        for file in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_none_or(|e| e != "rs") || path.ends_with("i18n.rs") {
                continue;
            }
            let code = std::fs::read_to_string(&path).unwrap();
            for start in ["tr(\"", "tr_with(\""] {
                for (at, _) in code.match_indices(start) {
                    if code[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                        continue; // another function
                    }
                    let text = code[at + start.len()..].split('"').next().unwrap();
                    assert!(LIBRARY.contains(&text), "{}: {text:?}", path.display());
                    found += 1;
                }
            }
        }
        assert!(found > 15, "{found}");
    }
}
