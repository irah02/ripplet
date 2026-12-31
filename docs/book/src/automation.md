# Automation and AI agents

Every [command](commands.md) can also be run by scripts and AI agents. Opt
in with `RippletApp::automation(true)`; nothing changes unless the app is started
with one of the flags below.

```rust,no_run
# use ripplet::prelude::*;
# fn root() -> Component { component(|| |_, _| div()) }
RippletApp::new("Notes").automation(true).run(root);
```

## MCP: let an AI agent use your app

`notes --mcp` makes the app a [Model Context Protocol](https://modelcontextprotocol.io)
server on stdin/stdout, while its window works as usual. Each command is a
tool: its id becomes the tool name (`note.new` → `note_new`), its
description and category the tool description, and its parameters the
input schema. A disabled command returns an error when called, and is
described as "currently unavailable" in the list.

To use it from Claude Code, add the app as an MCP server:

```sh
claude mcp add notes -- /path/to/notes --mcp
```

Or in a client's JSON config:

```json
{ "mcpServers": { "notes": { "command": "/path/to/notes", "args": ["--mcp"] } } }
```

Commands that come and go (a view's commands register when it mounts)
produce `notifications/tools/list_changed`. Closing stdin quits the app.

Results: a command's `Ok(value)` is returned as the tool's text (JSON for
objects, the string itself for strings); `Err(message)` becomes a tool
error the agent can read.

## JSON lines: scripts

`notes --json` reads one request per line and answers on one line:

```text
→ {"id": 1, "command": "note.new", "args": {"title": "Hello"}}
← {"id": 1, "ok": {"id": 2}}
→ {"id": 2, "command": "note.delete", "args": {"id": 99}}
← {"id": 2, "error": "no note 99"}
→ {"list": true}
← {"ok": [{"id": "note.new", "label": "New note", "input_schema": {…}, …}]}
```

## Batch runs

`--run <command> [<json args>]` runs commands once the window is up, in
order, printing results that aren't `null`; `--then-quit` exits afterwards, with code 1 if one failed:

```sh
notes --run note.new '{"title": "From cron"}' --run note.list --then-quit
```

## Designing commands for agents

* Give commands a `description`: it's what the agent reads to choose a tool.
* Return data agents need as JSON (`command::json!`), such as the id of
  something created.
* Offer commands that only make sense for automation (`note.read`,
  `note.write`) with `.hide_from_palette()`, and keep commands that only make
  sense for people (opening a dialog) out with `.no_automation()`.
* Make changes `undoable`, so a person can take back what an agent did.
* Views that show state an agent can change should react to it (read the
  signals), not keep private copies.

The protocol handlers are plain functions, `automation::handle_mcp` and
`automation::handle_json`, so you can test an app's automation surface
headlessly.
