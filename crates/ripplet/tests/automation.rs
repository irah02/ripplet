//! Driving an app from outside: MCP and JSON-lines requests, and the native
//! file dialogs commands open.

use std::path::PathBuf;

use gpui::TestAppContext;
use ripplet::automation::{handle_json, handle_mcp};
use ripplet::dialogs::{self, OpenDialog};
use ripplet::prelude::*;
use ripplet::testing::{mount, settle};
use serde_json::{Value, json};

/// An app with a value to set, a few other commands, and one that is off.
fn app(size: Signal<i64>) -> Component {
    component(move || {
        command::register(
            Command::new("shape.resize", "Resize")
                .category("Shape")
                .description("Set the size")
                .param(Param::integer("size", "The new size"))
                .run_with(move |args| {
                    let to: i64 = args.get("size")?;
                    if to < 0 {
                        return Err("size can't be negative".into());
                    }
                    size.set(to);
                    Ok(json!({ "size": to, "automated": command::from_automation() }))
                }),
        );
        command::register(Command::new("shape.name", "Name").run_with(|_| Ok(json!("circle"))));
        command::register(Command::new("shape.touch", "Touch").run(|| {}));
        command::register(Command::new("shape.ask", "Ask").no_automation().run(|| panic!("for people only")));
        command::register(Command::new("shape.undo", "Undo").enabled_when(|| false).run(|| {}));
        move |_, _| div()
    })
}

fn mcp(method: &str, params: Value) -> Value {
    handle_mcp(&json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params })).expect("a reply")
}

#[gpui::test]
fn an_mcp_client_can_list_and_call_commands(cx: &mut TestAppContext) {
    let size = signal(1);
    mount(cx, move || app(size));

    let hello = mcp("initialize", json!({ "protocolVersion": "2025-06-18" }));
    assert_eq!((&hello["id"], &hello["result"]["protocolVersion"]), (&json!(7), &json!("2025-06-18")));
    for (asked, answer) in [("2024-11-05", "2024-11-05"), ("1999-01-01", "2025-06-18")] {
        let hello = mcp("initialize", json!({ "protocolVersion": asked }));
        assert_eq!(hello["result"]["protocolVersion"], answer);
    }
    assert_eq!(mcp("ping", json!({}))["result"], json!({}));
    assert!(handle_mcp(&json!({ "method": "notifications/initialized" })).is_none(), "no reply to these");

    let list = mcp("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap();
    let tool = |name: &str| tools.iter().find(|t| t["name"] == name).unwrap_or_else(|| panic!("{name}"));
    assert_eq!(tool("shape_resize")["description"], "[Shape] Set the size");
    assert_eq!(tool("shape_resize")["inputSchema"]["required"], json!(["size"]));
    assert!(tool("shape_undo")["description"].as_str().unwrap().contains("unavailable"));

    let call = |name: &str, args: Value| {
        let result = mcp("tools/call", json!({ "name": name, "arguments": args }))["result"].clone();
        (result["content"][0]["text"].as_str().unwrap().to_string(), result["isError"].as_bool().unwrap())
    };
    let (text, failed) = call("shape_resize", json!({ "size": 5 }));
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), json!({ "size": 5, "automated": true }));
    assert!(!failed && size.get_untracked() == 5);
    assert_eq!(call("shape_resize", json!({ "size": -1 })), ("size can't be negative".into(), true));
    assert!(call("shape_resize", json!({})).1, "a missing argument");
    assert!(call("shape_resize", json!([1])).1, "arguments that aren't an object");
    assert!(call("shape_undo", json!({})).1, "a command that is off");
    assert_eq!(call("shape_name", json!({})), ("circle".into(), false));
    assert_eq!(call("shape_touch", json!({})), ("Touch done.".into(), false));
    assert_eq!(size.get_untracked(), 5);
    assert!(!command::from_automation(), "only while one runs");

    assert_eq!(mcp("tools/call", json!({ "name": "nope" }))["error"]["code"], -32602);
    assert_eq!(mcp("resources/list", json!({}))["error"]["code"], -32601);
}

#[gpui::test]
fn json_lines_requests_get_a_result_or_an_error(cx: &mut TestAppContext) {
    let size = signal(1);
    mount(cx, move || app(size));
    let ok = handle_json(&json!({ "id": 1, "command": "shape.resize", "args": { "size": 3 } }));
    assert_eq!(ok, json!({ "id": 1, "ok": { "size": 3, "automated": true } }));
    let list = handle_json(&json!({ "list": true }));
    let resize = list["ok"].as_array().unwrap().iter().find(|c| c["id"] == "shape.resize").unwrap();
    assert_eq!((&resize["enabled"], &resize["category"]), (&json!(true), &json!("Shape")));
    for bad in [
        json!({ "command": "shape.resize", "args": { "size": "x" } }),
        json!({ "command": "shape.undo" }),
        json!({ "command": "nope" }),
        json!({}),
        json!("text"),
    ] {
        assert!(handle_json(&bad)["error"].is_string(), "{bad}");
    }
    assert_eq!(size.get_untracked(), 3);
}

#[gpui::test]
fn file_dialogs_return_the_choice_or_nothing(cx: &mut TestAppContext) {
    let opened = signal(None::<Option<Vec<PathBuf>>>);
    let saved = signal(None::<Option<PathBuf>>);
    let cx = mount(cx, || component(|| |_, _| div()));
    for choice in [Some(vec![PathBuf::from("/a"), PathBuf::from("/b")]), Some(Vec::new()), None] {
        let ask = OpenDialog::files().multiple().prompt("Import");
        spawn_local(async move { opened.set(Some(dialogs::open(ask).await)) }).detach();
        settle(cx);
        let answer = choice.clone();
        cx.simulate_path_prompt_response(move |options| {
            assert!(options.files && options.multiple && !options.directories);
            assert_eq!(options.prompt.as_deref(), Some("Import"));
            answer
        });
        settle(cx);
        assert_eq!(opened.get_untracked(), Some(choice.filter(|c| !c.is_empty())));
        opened.set(None);
    }
    spawn_local(async move { drop(dialogs::open(OpenDialog::directories()).await) }).detach();
    settle(cx);
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files && !options.multiple);
        None
    });
    for choice in [Some(PathBuf::from("/folder/new.txt")), None] {
        spawn_local(async move { saved.set(Some(dialogs::save("/folder", Some("new.txt")).await)) }).detach();
        settle(cx);
        let answer = choice.clone();
        cx.simulate_new_path_selection(move |folder| {
            assert_eq!(folder, std::path::Path::new("/folder"));
            answer
        });
        settle(cx);
        assert_eq!(saved.get_untracked(), Some(choice));
    }
}

#[gpui::test]
fn a_picker_whose_document_closed_changes_nothing(cx: &mut TestAppContext) {
    let shown = signal(1);
    let cx = mount(cx, move || app(shown));
    for closes in [false, true] {
        let (document, files) = ripplet::reactive::Root::new(|| signal(Vec::new()));
        let went_on = std::rc::Rc::new(std::cell::Cell::new(false));
        let told = went_on.clone();
        spawn_for(files, async move {
            let paths = dialogs::open(OpenDialog::files()).await;
            told.set(true);
            files.set(paths.unwrap_or_default());
        })
        .detach();
        settle(cx);
        let document = (!closes).then_some(document);
        cx.simulate_path_prompt_response(|_| Some(vec!["/a.pdf".into()]));
        settle(cx);
        assert_eq!(went_on.get(), !closes);
        if document.is_some() {
            assert_eq!(files.get_untracked(), [PathBuf::from("/a.pdf")]);
        }
    }
}

#[gpui::test]
fn commands_for_people_only_do_not_run(cx: &mut TestAppContext) {
    let size = signal(1);
    mount(cx, move || app(size));
    assert_eq!(handle_json(&json!({ "command": "shape.ask" }))["error"], "no command `shape.ask`");
    let list = handle_json(&json!({ "list": true }));
    assert!(!list.to_string().contains("shape.ask") && list.to_string().contains("shape.name"));
}
