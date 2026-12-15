//! Commands and undo history.

use gpui::TestAppContext;
use ripplet::command::{self, Value};
use ripplet::prelude::*;
use ripplet::testing::{click, mount, press, settle, type_text};

const MOD: &str = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };

#[gpui::test]
fn one_definition_gives_shortcut_menu_item_and_automation(cx: &mut TestAppContext) {
    let count = signal(0);
    let allowed = signal(true);
    let show = signal(true);
    let cx = mount(cx, move || {
        component(move || {
            move |_, _| {
                div().children(show.get().then(|| {
                    component(move || {
                        command::register(
                            Command::new("count.add", "Add")
                                .keys("mod-k")
                                .enabled_when(move || allowed.get())
                                .param(Param::integer("by", "How much").optional())
                                .run_with(move |args| {
                                    let by: i64 = args.opt("by")?.unwrap_or(1);
                                    count.update(|c| *c += by);
                                    Ok(Value::from(count.get_untracked()))
                                }),
                        );
                        move |_, _| div()
                    })
                }))
            }
        })
    });

    press(cx, &format!("{MOD}-k"));
    assert_eq!(count.get_untracked(), 1, "shortcut runs it");
    assert_eq!(command::run("count.add", Args::new().with("by", 10)), Ok(Value::from(11)));
    assert!(command::run("count.add", Args::new().with("by", "x")).unwrap_err().contains("by"));
    assert!(command::run("nope", Args::new()).is_err());

    let info = command::commands().into_iter().find(|c| c.id == "count.add").unwrap();
    assert!(info.enabled && info.in_palette && info.keys.is_some());

    allowed.set(false);
    assert!(command::run("count.add", Args::new()).is_err(), "disabled");
    press(cx, &format!("{MOD}-k"));
    assert_eq!(count.get_untracked(), 11, "disabled shortcut passes through");

    show.set(false);
    settle(cx);
    assert!(!command::is_registered("count.add"), "unregistered with its component");
}

#[gpui::test]
fn newest_registration_of_an_id_wins(cx: &mut TestAppContext) {
    let log = signal(Vec::<&str>::new());
    let inner = signal(true);
    let cx = mount(cx, move || {
        component(move || {
            command::register(Command::new("edit.copy", "Copy").run(move || log.update(|l| l.push("app"))));
            move |_, _| {
                div().children(inner.get().then(|| {
                    component(move || {
                        command::register(
                            Command::new("edit.copy", "Copy text")
                                .run(move || log.update(|l| l.push("editor"))),
                        );
                        move |_, _| div()
                    })
                }))
            }
        })
    });
    command::run("edit.copy", Args::new()).unwrap();
    inner.set(false);
    settle(cx);
    command::run("edit.copy", Args::new()).unwrap();
    assert_eq!(log.get_untracked(), ["editor", "app"]);
    assert_eq!(command::commands().iter().filter(|c| c.id == "edit.copy").count(), 1);
}

#[gpui::test]
fn undo_redo_transactions(cx: &mut TestAppContext) {
    let _cx = mount(cx, || component(|| move |_, _| div()));
    let h = UndoHistory::new();
    let a = h.track(signal(0));
    let b = h.track(signal(String::new()));

    h.transact("Set a", || a.set(1));
    h.transact("Set both", || {
        a.set(2);
        h.transact("nested folds in", || b.set("x".into()));
    });
    h.transact("No change", || a.set(2));
    assert_eq!(h.steps(), ["Set a", "Set both"]);
    assert_eq!(h.undo_label().as_deref(), Some("Set both"));

    assert!(h.undo());
    assert_eq!((a.get_untracked(), b.get_untracked().as_str()), (1, ""));
    assert!(h.redo());
    assert_eq!((a.get_untracked(), b.get_untracked().as_str()), (2, "x"));
    h.undo();
    h.undo();
    assert_eq!(a.get_untracked(), 0);
    assert!(!h.undo(), "nothing left");

    h.transact("New", || a.set(5));
    assert!(!h.can_redo(), "a new step drops the redo stack");
}

#[gpui::test]
fn merging_steps_and_limits(cx: &mut TestAppContext) {
    let _cx = mount(cx, || component(|| move |_, _| div()));
    let h = UndoHistory::new().with_limit(3);
    let v = h.track(signal(0));
    let w = h.track(signal(0));
    for i in 1..=5 {
        h.transact_merging("drag", "Drag", || v.set(i));
    }
    h.transact_merging("drag", "Drag", || w.set(9)); // a different signal in the same run
    assert_eq!(h.steps().len(), 1);
    h.undo();
    assert_eq!((v.get_untracked(), w.get_untracked()), (0, 0));
    h.redo();
    assert_eq!((v.get_untracked(), w.get_untracked()), (5, 9));

    h.seal();
    h.transact_merging("drag", "Drag", || v.set(6));
    assert_eq!(h.steps().len(), 2, "sealed: a new step");
    for i in 0..5 {
        h.transact("Step", || v.set(100 + i));
    }
    assert_eq!(h.steps().len(), 3, "oldest dropped at the limit");

    let undone = signal(false);
    h.push("Manual", move || undone.set(true), move || undone.set(false));
    h.undo();
    assert!(undone.get_untracked());
}

#[gpui::test]
fn undoable_commands_and_undo_keys_yield_to_text_fields(cx: &mut TestAppContext) {
    let slot = std::rc::Rc::new(std::cell::Cell::new(None));
    let s = slot.clone();
    let cx = mount(cx, move || {
        component(move || {
            let h = UndoHistory::new();
            let n = h.track(signal(0));
            let text = signal(String::new());
            s.set(Some((h, n, text)));
            h.commands();
            command::register(
                Command::new("n.inc", "Increment").undoable(h).run(move || n.update(|n| *n += 1)),
            );
            move |_, _| {
                div()
                    .child(div().id("plain").debug_selector(|| "plain".into()).size(px(20.)).focusable())
                    .child(div().debug_selector(|| "field".into()).w(px(200.)).child(text_input(text)))
            }
        })
    });
    let (h, n, text) = slot.get().unwrap();
    command::run("n.inc", Args::new()).unwrap();
    command::run("n.inc", Args::new()).unwrap();
    assert_eq!(h.steps(), ["Increment", "Increment"]);

    press(cx, &format!("{MOD}-z"));
    assert_eq!(n.get_untracked(), 1, "mod-z undoes the app");
    press(cx, &format!("{MOD}-shift-z"));
    assert_eq!(n.get_untracked(), 2);

    click(cx, "field");
    type_text(cx, "hi");
    press(cx, &format!("{MOD}-z"));
    assert_eq!(n.get_untracked(), 2, "not the app's undo");
    assert_eq!(text.get_untracked(), "", "the field's own undo");
}

fn mount_palette(cx: &mut TestAppContext) -> (&mut gpui::VisualTestContext, Signal<Vec<&'static str>>) {
    let log = signal(Vec::new());
    let cx = mount(cx, move || {
        component(move || {
            for (id, label) in [("file.save", "Save"), ("file.save-as", "Save as"), ("view.zoom", "Zoom in")]
            {
                command::register(
                    Command::new(id, label).category("File").run(move || log.update(|l| l.push(id))),
                );
            }
            command::register(
                Command::new("needs.args", "Needs args")
                    .param(Param::string("x", "x"))
                    .run_with(|_| Ok(Value::Null)),
            );
            command::register(Command::new("off", "Disabled").enabled_when(|| false).run(|| {}));
            move |_, _| div().size_full().child(command_palette())
        })
    });
    (cx, log)
}

#[gpui::test]
fn palette_filters_navigates_and_runs(cx: &mut TestAppContext) {
    let (cx, log) = mount_palette(cx);
    assert!(!ripplet::testing::exists(cx, "command-palette"));
    press(cx, &format!("{MOD}-shift-p"));
    assert!(ripplet::testing::exists(cx, "command-palette"));
    assert!(ripplet::testing::exists(cx, "palette-item-file.save"));
    assert!(!ripplet::testing::exists(cx, "palette-item-needs.args"), "commands needing args are left out");
    assert!(!ripplet::testing::exists(cx, "palette-item-palette.open"), "hidden from palette");

    type_text(cx, "sav as");
    assert!(ripplet::testing::exists(cx, "palette-item-file.save-as"));
    assert!(!ripplet::testing::exists(cx, "palette-item-view.zoom"));
    press(cx, "enter");
    assert_eq!(log.get_untracked(), ["file.save-as"]);
    assert!(!ripplet::testing::exists(cx, "command-palette"), "closes after running");

    // Reopened: empty query, the recently run command first; arrows move.
    press(cx, &format!("{MOD}-shift-p"));
    press(cx, "down enter");
    assert_eq!(log.get_untracked().len(), 2);
    assert_ne!(log.get_untracked()[1], "file.save-as", "down moved past the first (recent) entry");

    press(cx, &format!("{MOD}-shift-p"));
    click(cx, "palette-item-view.zoom");
    assert_eq!(log.get_untracked().last(), Some(&"view.zoom"));

    press(cx, &format!("{MOD}-shift-p"));
    press(cx, "escape");
    assert!(!ripplet::testing::exists(cx, "command-palette"));
}

mod automation {
    use super::*;
    use ripplet::automation::{handle_json, handle_mcp};
    use serde_json::json;

    fn mount_doc(
        cx: &mut TestAppContext,
    ) -> (&mut gpui::VisualTestContext, Signal<Vec<String>>, Signal<bool>) {
        let layers = signal(Vec::<String>::new());
        let unlocked = signal(true);
        let cx = mount(cx, move || {
            component(move || {
                command::register(
                    Command::new("layer.add", "Add layer")
                        .category("Layer")
                        .description("Adds a named layer.")
                        .param(Param::string("name", "Layer name"))
                        .enabled_when(move || unlocked.get())
                        .run_with(move |args| {
                            let name: String = args.get("name")?;
                            layers.update(|l| l.push(name));
                            Ok(json!({ "count": layers.with_untracked(Vec::len) }))
                        }),
                );
                command::register(Command::new("secret", "Secret").no_automation().run(|| {}));
                move |_, _| div()
            })
        });
        (cx, layers, unlocked)
    }

    #[gpui::test]
    fn mcp_lists_and_calls_commands_as_tools(cx: &mut TestAppContext) {
        let (_cx, layers, unlocked) = mount_doc(cx);
        let init = handle_mcp(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}}))
        .unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(init["result"]["capabilities"]["tools"]["listChanged"], true);
        assert!(handle_mcp(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).is_none());

        let list = handle_mcp(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).unwrap();
        let tools = list["result"]["tools"].as_array().unwrap();
        let add = tools.iter().find(|t| t["name"] == "layer_add").expect("listed");
        assert_eq!(add["inputSchema"]["required"], json!(["name"]));
        assert_eq!(add["description"], "[Layer] Adds a named layer.");
        assert!(tools.iter().all(|t| t["name"] != "secret"), "no_automation is hidden");

        let call = |args: Value| {
            handle_mcp(&json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
                "params": {"name": "layer_add", "arguments": args}}))
            .unwrap()
        };
        let ok = call(json!({"name": "Background"}));
        assert_eq!(ok["result"]["isError"], false);
        assert_eq!(ok["result"]["content"][0]["text"], r#"{"count":1}"#);
        assert_eq!(layers.get_untracked(), ["Background"]);
        assert_eq!(call(json!({}))["result"]["isError"], true, "missing argument is a tool error");
        unlocked.set(false);
        assert_eq!(call(json!({"name": "x"}))["result"]["isError"], true, "disabled");

        let unknown = handle_mcp(&json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": {"name": "secret"}}))
        .unwrap();
        assert_eq!(unknown["error"]["code"], -32602);
        assert_eq!(
            handle_mcp(&json!({"jsonrpc": "2.0", "id": 5, "method": "nope"})).unwrap()["error"]["code"],
            -32601
        );
        assert_eq!(
            handle_mcp(&json!({"jsonrpc": "2.0", "id": 6, "method": "ping"})).unwrap()["result"],
            json!({})
        );
    }

    #[gpui::test]
    fn json_lines_run_and_list(cx: &mut TestAppContext) {
        let (_cx, layers, _) = mount_doc(cx);
        let reply = handle_json(&json!({"id": 7, "command": "layer.add", "args": {"name": "Ink"}}));
        assert_eq!(reply, json!({"id": 7, "ok": {"count": 1}}));
        assert_eq!(layers.get_untracked(), ["Ink"]);
        assert!(handle_json(&json!({"command": "secret"}))["error"].is_string());
        assert!(handle_json(&json!({"oops": 1}))["error"].is_string());
        let list = handle_json(&json!({"list": true}));
        assert!(list["ok"].as_array().unwrap().iter().any(|c| c["id"] == "layer.add"));
    }
}
