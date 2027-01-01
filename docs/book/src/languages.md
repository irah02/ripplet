# Other languages

```rust
# use ripplet::i18n::{self, tr, tr_count, tr_with};
i18n::add("de", r#"{
    "Save": "Speichern",
    "Hello {name}": "Hallo {name}",
    "{n} files": { "one": "{n} Datei", "other": "{n} Dateien" }
}"#).unwrap();
i18n::set_language("de");

assert_eq!(tr("Save"), "Speichern");
assert_eq!(tr_with("Hello {name}", &[("name", "Ada")]), "Hallo Ada");
assert_eq!(tr_count("{n} files", 2), "2 Dateien");
assert_eq!(i18n::number(1234.5, 1), "1.234,5");
```

The text in the app's own language is the key. A translation that is missing
shows the original, so you can add languages bit by bit. Keep the texts in
files and `include_str!` them. What is drawn with `tr` is drawn again when the
language changes; no restart is needed.

Labels and categories of [commands](commands.md) are translated by themselves,
and `i18n::library_texts()` lists the few texts Ripplet shows itself.

**Plurals.** Languages have up to six forms. `tr_count` chooses among `zero`,
`one`, `two`, `few`, `many` and `other` as Unicode's rules say; `other` is
required. Do this for your own language too: without an entry, 1 is "1 files".

**Which language?** `i18n::system_language(&["en", "de", "ar"])` gives the
first one the user's system asks for that you have. Keep the user's own choice
in a [persisted](persistence.md) signal.

## From right to left

For Arabic, Hebrew, Persian and others, `i18n::is_rtl()` is true. `ui::row()`
then runs from the right and `ui::page()` starts its text there. GPUI can't
mirror a whole layout, so what you place by hand (`flex_row()`, `left_2()`,
`pl_4()`) has to ask `is_rtl()`. Text fields, sliders and tabs still start at the
left. The gallery of [stories](testing.md) has a switch to look at
your components this way.

Not covered: dates, sorting, and digits other than 0 to 9.
