//! Shortcuts people can change.

use gpui::{TestAppContext, VisualTestContext};
use ripplet::prelude::*;
use ripplet::testing::{check_layout, click, exists, mount, press, screen_reader, settle, type_text};
use ripplet::{command, keymap};

const MOD: &str = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };

fn with_mod(keys: &str) -> String {
    format!("{MOD}-{keys}")
}

/// Save (mod-s, also f5), Bold (mod-b) and Export (no keys), and the page.
fn app<'a>(cx: &'a mut TestAppContext, log: Signal<Vec<&'static str>>) -> &'a mut VisualTestContext {
    mount(cx, move || {
        component(move || {
            let add = move |what: &'static str| move || log.update(|l| l.push(what));
            command::register(
                Command::new("save", "Save").category("File").keys("mod-s").also_keys("f5").run(add("save")),
            );
            command::register(Command::new("bold", "Bold").category("Text").keys("mod-b").run(add("bold")));
            command::register(Command::new("export", "Export").category("File").run(add("export")));
            let needs = Command::new("rename", "Rename").param(Param::string("name", "Its name"));
            command::register(needs.keys("f2").run(add("rename")));
            move |_, _| div().size_full().child(keymap::editor())
        })
    })
}

fn ran(log: Signal<Vec<&'static str>>) -> Vec<&'static str> {
    let seen = log.get_untracked();
    log.set(Vec::new());
    seen
}

fn shown(id: &str) -> Option<String> {
    command::commands().into_iter().find(|c| c.id == id).unwrap().keys.map(|k| k.to_string())
}

#[gpui::test]
fn a_changed_shortcut_works_at_once_and_the_old_one_stops(cx: &mut TestAppContext) {
    let log = signal(Vec::new());
    let cx = app(cx, log);
    keymap::set("save", &["mod-shift-k"]).unwrap();
    press(cx, &with_mod("shift-k"));
    press(cx, &with_mod("s"));
    press(cx, "f5");
    assert_eq!(ran(log), ["save"]);
    assert_eq!(shown("save"), Some(command::format_keys("mod-shift-k")));
    assert!(keymap::is_changed("save") && !keymap::is_changed("bold"));

    keymap::set("save", &[]).unwrap();
    press(cx, &with_mod("shift-k"));
    assert_eq!((ran(log), shown("save")), (vec![], None));

    keymap::reset("save");
    press(cx, &with_mod("s"));
    press(cx, "f5");
    assert_eq!(ran(log), ["save", "save"]);

    // One that had none.
    keymap::set("export", &["mod-e", "f6", "F6"]).unwrap();
    press(cx, &with_mod("e"));
    press(cx, "f6");
    assert_eq!(ran(log), ["export", "export"]);
    assert_eq!(keymap::keys("export").len(), 2);
    keymap::reset_all();
    press(cx, "f6");
    assert!(ran(log).is_empty());
}

#[gpui::test]
fn what_cannot_be_a_shortcut_is_refused_and_changes_nothing(cx: &mut TestAppContext) {
    let _cx = app(cx, signal(Vec::new()));
    for bad in ["hyper-k", "", "tab", "shift-tab", "escape", "enter", "space", "up"] {
        assert!(keymap::set("save", &[bad]).is_err(), "{bad}");
    }
    assert!(!keymap::is_changed("save"));
    // Its own keys are no change.
    keymap::set("save", &["MOD-S", "f5"]).unwrap();
    assert!(!keymap::is_changed("save"));
    let using = |keys: &str| -> Vec<String> {
        keymap::commands_using(keys).iter().map(|c| c.id.to_string()).collect()
    };
    assert_eq!((using("mod-b"), using("mod-j")), (vec!["bold".to_string()], vec![]));
}

#[gpui::test]
fn keys_are_recorded_by_pressing_them(cx: &mut TestAppContext) {
    let log = signal(Vec::new());
    let cx = app(cx, log);
    click(cx, "keymap-change-bold");
    assert!(exists(cx, "keymap-waiting-bold"));
    press(cx, &with_mod("j"));
    assert!(!exists(cx, "keymap-waiting-bold"));
    assert!(ran(log).is_empty());
    press(cx, &with_mod("j"));
    press(cx, &with_mod("b"));
    assert_eq!(ran(log), ["bold"]);

    // Escape changes nothing, and neither does a click elsewhere.
    click(cx, "keymap-change-bold");
    press(cx, "escape");
    click(cx, "keymap-change-bold");
    click(cx, "keymap-search");
    assert!(!exists(cx, "keymap-waiting-bold"));
    type_text(cx, "x");
    press(cx, "backspace");
    press(cx, &with_mod("j"));
    assert_eq!(ran(log), ["bold"]);

    // What the keyboard needs is refused, and said so.
    click(cx, "keymap-change-bold");
    press(cx, "enter");
    assert!(screen_reader(cx).iter().any(|s| s.role == "Alert" && s.name.contains("keyboard")));
    press(cx, &with_mod("j"));
    assert_eq!(ran(log), ["bold"]);
    // The other keys of Save stay.
    click(cx, "keymap-change-save");
    press(cx, "f7");
    assert_eq!(keymap::keys("save"), ["f7", "f5"]);
    keymap::reset_all();
}

#[gpui::test]
fn keys_of_another_command_are_only_taken_when_told_to(cx: &mut TestAppContext) {
    let log = signal(Vec::new());
    let cx = app(cx, log);
    let try_bolds = |cx: &mut VisualTestContext| {
        click(cx, "keymap-change-export");
        press(cx, &with_mod("b"));
        assert!(exists(cx, "keymap-take-export"));
        assert!(!keymap::is_changed("export") && !keymap::is_changed("bold"));
    };
    try_bolds(cx);
    click(cx, "keymap-cancel-export");
    press(cx, &with_mod("b"));
    assert_eq!(ran(log), ["bold"]);

    try_bolds(cx);
    click(cx, "keymap-take-export");
    press(cx, &with_mod("b"));
    assert_eq!((ran(log), keymap::keys("bold").len()), (vec!["export"], 0));
    // Both at once.
    click(cx, "keymap-undo");
    press(cx, &with_mod("b"));
    assert_eq!(ran(log), ["bold"]);
    assert!(!keymap::is_changed("export") && !exists(cx, "keymap-undo"));

    try_bolds(cx);
    click(cx, "keymap-both-export");
    assert_eq!(keymap::commands_using("mod-b").len(), 2);
    click(cx, "keymap-reset-all");
    assert_eq!(keymap::commands_using("mod-b").len(), 1);
    click(cx, "keymap-undo");
    assert_eq!(keymap::commands_using("mod-b").len(), 2);
    keymap::reset_all();
}

#[gpui::test]
fn the_page_finds_commands_and_fits(cx: &mut TestAppContext) {
    let cx = app(cx, signal(Vec::new()));
    assert!(!exists(cx, "keymap-change-rename"), "it needs an argument");
    click(cx, "keymap-search");
    type_text(cx, "text bo");
    assert!(exists(cx, "keymap-change-bold") && !exists(cx, "keymap-change-save"));
    press(cx, &with_mod("a"));
    press(cx, "backspace");
    let problems = check_layout(cx, &[(900., 600.), (420., 500.)], &["keymap-search", "keymap-change-bold"]);
    assert!(problems.is_empty(), "{problems:#?}");
    // Gone while it waits for keys: they go to the app again.
    click(cx, "keymap-remove-bold");
    assert!(keymap::is_changed("bold"));
    click(cx, "keymap-reset-bold");
    assert!(!keymap::is_changed("bold"));
}

#[gpui::test]
fn a_page_that_closes_while_it_waits_lets_go_of_the_keyboard(cx: &mut TestAppContext) {
    let (open, log) = (signal(true), signal(0));
    let cx = mount(cx, move || {
        component(move || {
            command::register(Command::new("go", "Go").keys("mod-g").run(move || log.update(|n| *n += 1)));
            move |_, _| div().size_full().children(open.get().then(keymap::editor))
        })
    });
    click(cx, "keymap-change-go");
    open.set(false);
    settle(cx);
    press(cx, &with_mod("g"));
    assert_eq!(log.get_untracked(), 1);
}

#[gpui::test]
fn changes_are_remembered(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("ripplet-keymap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("state.json");
    // Of a command, and keys, that a newer version has.
    std::fs::write(&file, r#"{"ripplet.keymap": {"bold": ["hyper-x", "f9"], "later": ["f1"]}}"#).unwrap();
    ripplet::persist::set_location(&file);
    let log = signal(Vec::new());
    let cx = app(cx, log);
    cx.update(|_, _| keymap::remember());
    press(cx, "f9");
    assert_eq!(ran(log), ["bold"]);
    keymap::set("save", &["f8"]).unwrap();
    settle(cx);
    ripplet::persist::flush();
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(saved.contains("f8") && saved.contains("later") && saved.contains("hyper-x"), "{saved}");
    keymap::reset_all();
    settle(cx);
    ripplet::persist::flush();
    assert!(!std::fs::read_to_string(&file).unwrap().contains("f8"));
    let _ = std::fs::remove_dir_all(&dir);
}
