//! Changing the language of a running app.

use gpui::TestAppContext;
use ripplet::i18n::{self, tr, tr_count};
use ripplet::prelude::*;
use ripplet::testing::{mount_app, press, screen_reader, settle, type_text};

const MOD: &str = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };

#[gpui::test]
fn everything_shown_follows_the_language(cx: &mut TestAppContext) {
    let german = r#"{
        "Save": "Speichern", "File": "Datei", "Commands": "Befehle",
        "{item}, {at} of {of}": "{item}, {at} von {of}",
        "{n} files": { "one": "{n} Datei", "other": "{n} Dateien" }
    }"#;
    i18n::add("de", german).unwrap();
    let ran = signal(0);
    let cx = mount_app(cx, move || {
        component(move || {
            let save = Command::new("save", "Save").category("File").run(move || ran.update(|n| *n += 1));
            command::register(save);
            move |_, _| {
                ui::page()
                    .child(gpui::text!(tr("Save")))
                    .child(gpui::text!(tr_count("{n} files", 1)))
                    .child(command_palette())
            }
        })
    });
    let says = |cx: &mut gpui::VisualTestContext, what: &str| {
        screen_reader(cx).iter().any(|s| s.value == what || s.name == what)
    };
    assert!(says(cx, "Save") && !says(cx, "Speichern"));
    i18n::set_language("de");
    settle(cx);
    assert!(says(cx, "Speichern") && says(cx, "1 Datei") && !says(cx, "Save"));

    // The palette finds and shows commands by their translated names.
    press(cx, &format!("{MOD}-shift-p"));
    assert!(says(cx, "Befehle"));
    type_text(cx, "speich");
    assert!(says(cx, "Datei: Speichern"));
    press(cx, "enter");
    assert_eq!(ran.get_untracked(), 1);
    assert!(command::commands().iter().any(|c| c.label == "Speichern" && c.id == "save"));
    i18n::set_language("en");
}

#[gpui::test]
fn rows_run_from_the_right_in_arabic(cx: &mut TestAppContext) {
    let cx = mount_app(cx, || {
        component(|| {
            |_, _| {
                let part = |name: &'static str| div().debug_selector(move || name.into()).size(px(20.));
                ui::page().child(ui::row().child(part("first")).child(part("second")))
            }
        })
    });
    let (first, second) = (cx.debug_bounds("first").unwrap(), cx.debug_bounds("second").unwrap());
    assert!(first.left() < second.left());
    i18n::set_language("ar");
    settle(cx);
    let (first, second) = (cx.debug_bounds("first").unwrap(), cx.debug_bounds("second").unwrap());
    assert!(first.left() > second.left());
    i18n::set_language("en");
}
