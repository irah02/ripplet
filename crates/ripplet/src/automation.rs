//! Drive a Ripplet app from scripts and AI agents through its
//! [commands](crate::command): every registered command (unless marked
//! [`no_automation`](crate::Command::no_automation)) is available.
//!
//! Turn it on with [`RippletApp::automation`](crate::RippletApp::automation), then start
//! the app with one of these flags:
//!
//! * `--mcp`: an [MCP](https://modelcontextprotocol.io) server on stdin and
//!   stdout. Each command is a tool, with its parameters as the input schema.
//!   Point an MCP client (Claude Desktop, Claude Code, an IDE) at the app's
//!   binary with `--mcp` as its argument.
//! * `--json`: one JSON request per line on stdin, one response per line on
//!   stdout: `{"id": 1, "command": "layer.add", "args": {}}` gives
//!   `{"id": 1, "ok": null}` or `{"id": 1, "error": "…"}`;
//!   `{"list": true}` lists the commands.
//! * `--run <id> [<json args>]`, repeatable: runs commands once the window is
//!   up, in order; `--then-quit` quits afterwards. For batch jobs and tests.
//!
//! Closing stdin quits an app started with `--mcp` or `--json`. Everything
//! else on the command line is left for the app.

use std::io::{BufRead, Write};

use futures::StreamExt;
use serde_json::{Value, json};

use crate::command::{self, Args, CommandInfo};

/// The MCP protocol revision this server implements.
pub const MCP_PROTOCOL_VERSION: &str = "2025-06-18";
/// Older revisions a client may ask for: what we answer is the same in them.
const OLDER_PROTOCOLS: [&str; 2] = ["2025-03-26", "2024-11-05"];

/// How the app is driven, parsed from its command line by [`Options::from_args`].
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Options {
    /// Serve a protocol on stdin/stdout.
    pub serve: Option<Protocol>,
    /// Commands to run at startup, in order.
    pub run: Vec<(String, Value)>,
    /// Quit after running [`run`](Self::run).
    pub then_quit: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
/// How an automation client talks to the app.
pub enum Protocol {
    /// The Model Context Protocol (`--mcp`): commands become MCP tools.
    Mcp,
    /// One JSON request per line on stdin, one JSON reply per line on stdout (`--json`).
    JsonLines,
}

impl Options {
    /// Picks out the automation flags; other arguments are ignored.
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
        let mut options = Options::default();
        let mut args = args.into_iter().peekable();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--mcp" => options.serve = Some(Protocol::Mcp),
                "--json" => options.serve = Some(Protocol::JsonLines),
                "--then-quit" => options.then_quit = true,
                "--run" => {
                    let id = args.next().ok_or("--run needs a command id")?;
                    let json_next = args.peek().is_some_and(|a| a.trim_start().starts_with('{'));
                    let params = match json_next {
                        true => {
                            let raw = args.next().expect("peeked");
                            serde_json::from_str(&raw).map_err(|e| format!("--run {id}: arguments: {e}"))?
                        }
                        false => Value::Null,
                    };
                    options.run.push((id, params));
                }
                _ => {}
            }
        }
        Ok(options)
    }

    fn is_empty(&self) -> bool {
        self.serve.is_none() && self.run.is_empty()
    }
}

/// Starts automation in the running app.
pub(crate) fn start(cx: &mut gpui::App, options: Options) {
    if options.is_empty() {
        return;
    }
    cx.spawn(async move |cx| {
        // Wait until the first window has rendered and its commands have
        // settled (registered by components as they mount), so clients see
        // the full list from their first request. Gives up waiting after 10s.
        let tick = std::time::Duration::from_millis(10);
        let mut waited = 0;
        let mut quiet = 0;
        let mut last = None;
        while waited < 1000 && quiet < 5 {
            cx.background_executor().timer(tick).await;
            waited += 1;
            let ids: Vec<_> = command::commands().into_iter().map(|c| c.id).collect();
            quiet = if crate::app::has_rendered() && last.as_ref() == Some(&ids) { quiet + 1 } else { 0 };
            last = Some(ids);
        }
        let mut failed = false;
        for (id, params) in &options.run {
            let result = Args::from_value(params.clone()).and_then(|args| command::run_automated(id, args));
            match result {
                Ok(Value::Null) => {}
                Ok(value) => write_line(&value),
                Err(e) => {
                    failed = true;
                    eprintln!("{id}: {e}");
                }
            }
        }
        if options.then_quit && options.serve.is_none() {
            if failed {
                // A script must not go on as if it had worked. What the app
                // does at its end comes first, as when it quits.
                crate::exit::quit();
                std::process::exit(1);
            }
            cx.update(|cx| cx.quit());
            return;
        }
        let Some(protocol) = options.serve else { return };
        if protocol == Protocol::Mcp {
            watch_tool_list();
        }
        let (tx, mut lines) = futures::channel::mpsc::unbounded::<String>();
        std::thread::Builder::new()
            .name("ripplet-automation".into())
            .spawn(move || {
                for line in std::io::stdin().lock().lines() {
                    let Ok(line) = line else { break };
                    if tx.unbounded_send(line).is_err() {
                        break;
                    }
                }
            })
            .expect("spawn stdin reader");
        while let Some(line) = lines.next().await {
            if line.trim().is_empty() {
                continue;
            }
            let reply = match serde_json::from_str::<Value>(&line) {
                Ok(message) => match protocol {
                    Protocol::Mcp => handle_mcp(&message),
                    Protocol::JsonLines => Some(handle_json(&message)),
                },
                Err(e) => Some(match protocol {
                    Protocol::Mcp => rpc_error(Value::Null, -32700, &format!("parse error: {e}")),
                    Protocol::JsonLines => json!({ "error": format!("parse error: {e}") }),
                }),
            };
            if let Some(reply) = reply {
                write_line(&reply);
            }
        }
        // The client closed stdin: shut down.
        cx.update(|cx| cx.quit());
    })
    .detach();
}

fn write_line(message: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{message}");
    let _ = out.flush();
}

/// Tells the MCP client when the set of commands changes.
fn watch_tool_list() {
    let (root, ()) = ripplet_reactive::Root::new(|| {
        let mut last: Option<Vec<String>> = None;
        let pending = std::rc::Rc::new(std::cell::Cell::new(false));
        ripplet_reactive::effect(move || {
            let names: Vec<String> = tools().iter().map(|c| tool_name(&c.id)).collect();
            if last.as_ref().is_some_and(|l| *l != names) && !pending.replace(true) {
                // One notification for a burst of changes (a view mounting
                // registers several commands).
                let pending = pending.clone();
                crate::spawn_ui(async move {
                    crate::sleep(std::time::Duration::from_millis(50)).await;
                    pending.set(false);
                    write_line(&json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" }));
                })
                .detach();
            }
            last = Some(names);
        });
    });
    std::mem::forget(root); // app-lifetime
}

fn tools() -> Vec<CommandInfo> {
    command::commands().into_iter().filter(|c| c.automatable).collect()
}

/// MCP tool names allow `[A-Za-z0-9_-]`: `layer.add` becomes `layer_add`.
pub fn tool_name(command_id: &str) -> String {
    command_id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
}

fn describe(c: &CommandInfo) -> Value {
    json!({
        "id": c.id.as_ref(),
        "label": c.label.as_ref(),
        "category": c.category.as_deref(),
        "description": c.description.as_deref(),
        "keys": c.keys.as_deref(),
        "enabled": c.enabled,
        "input_schema": c.input_schema(),
    })
}

/// Answers one JSON-lines request (see the [module docs](self)).
pub fn handle_json(message: &Value) -> Value {
    let id = message.get("id").cloned().unwrap_or(Value::Null);
    if message.get("list").and_then(Value::as_bool) == Some(true) {
        return json!({ "id": id, "ok": tools().iter().map(describe).collect::<Vec<_>>() });
    }
    let Some(name) = message.get("command").and_then(Value::as_str) else {
        return json!({ "id": id, "error": "expected {\"command\": \"<id>\", \"args\": {…}} or {\"list\": true}" });
    };
    let result = Args::from_value(message.get("args").cloned().unwrap_or(Value::Null))
        .and_then(|args| command::run_automated(name, args));
    match result {
        Ok(value) => json!({ "id": id, "ok": value }),
        Err(error) => json!({ "id": id, "error": error }),
    }
}

/// Answers one MCP (JSON-RPC 2.0) message; `None` for notifications.
pub fn handle_mcp(message: &Value) -> Option<Value> {
    let id = message.get("id").cloned()?; // no id: a notification
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => {
            // One we don't know is answered with ours; the client decides.
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let version = asked.filter(|v| OLDER_PROTOCOLS.contains(v)).unwrap_or(MCP_PROTOCOL_VERSION);
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": true } },
                "serverInfo": {
                    "name": crate::app::app_name().unwrap_or_else(|| "ripplet-app".into()),
                    "version": crate::app::app_version().unwrap_or_default(),
                },
                "instructions": "Each tool runs one of the app's commands, as if the user chose it. \
                                 Tools that are not available right now return an error.",
            })
        }
        "ping" => json!({}),
        "tools/list" => {
            let tools: Vec<Value> = tools()
                .iter()
                .map(|c| {
                    let mut description = c.description.as_deref().unwrap_or(c.label.as_ref()).to_owned();
                    if let Some(category) = &c.category {
                        description = format!("[{category}] {description}");
                    }
                    if !c.enabled {
                        description.push_str(" (currently unavailable)");
                    }
                    json!({
                        "name": tool_name(&c.id),
                        "title": c.label.as_ref(),
                        "description": description,
                        "inputSchema": c.input_schema(),
                    })
                })
                .collect();
            json!({ "tools": tools })
        }
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let Some(command) = tools().into_iter().find(|c| tool_name(&c.id) == name) else {
                return Some(rpc_error(id, -32602, &format!("unknown tool `{name}`")));
            };
            let outcome = Args::from_value(params.get("arguments").cloned().unwrap_or(Value::Null))
                .and_then(|args| command::run_automated(&command.id, args));
            let (text, is_error) = match outcome {
                Ok(Value::Null) => (format!("{} done.", command.label), false),
                Ok(Value::String(s)) => (s, false),
                Ok(value) => (value.to_string(), false),
                Err(e) => (e, true),
            };
            json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
        }
        other => return Some(rpc_error(id, -32601, &format!("method not found: {other}"))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_flags_and_ignores_the_apps_own() {
        let o = Options::from_args(args(&[
            "--mcp",
            "file.png",
            "--run",
            "a.b",
            r#"{"x": 1}"#,
            "--run",
            "c",
            "--then-quit",
            "--verbose",
        ]))
        .unwrap();
        assert_eq!(o.serve, Some(Protocol::Mcp));
        assert_eq!(o.run, vec![("a.b".to_string(), json!({"x": 1})), ("c".to_string(), Value::Null)]);
        assert!(o.then_quit);
        assert!(Options::from_args(args(&["--run"])).is_err());
        assert!(Options::from_args(args(&["--run", "a", "{bad"])).is_err());
        assert!(Options::from_args(args(&["plain"])).unwrap().is_empty());
    }

    #[test]
    fn tool_names_are_mcp_safe() {
        assert_eq!(tool_name("layer.add"), "layer_add");
        assert_eq!(tool_name("file.save-as"), "file_save-as");
    }
}
