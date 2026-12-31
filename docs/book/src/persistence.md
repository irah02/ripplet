# Persisted state

```rust,no_run
# use ripplet::prelude::*;
# type Todo = String;
# let todo = Todo::new();
let todos = persisted("todos", Vec::<Todo>::new());  // loads the saved value
todos.update(|t| t.push(todo));                      // saved automatically
```

A persisted signal is an ordinary signal that loads its initial value from
disk and saves every change. Values are stored as JSON (`serde`) in one file
per app:

| Platform | File |
|---|---|
| Linux | `$XDG_DATA_HOME/<app>/state.json` (`~/.local/share/…`) |
| macOS | `~/Library/Application Support/<app>/state.json` |
| Windows | `%APPDATA%\<app>\state.json` |

`<app>` is the `RippletApp::app_id` if set, otherwise the window title. Writes are
batched (250 ms), atomic (write then rename), and flushed when the app quits.
Several running copies of an app can share the file: each writes only the
values it changed. If two change the same one, the later write counts, and a
copy sees another's changes when it next starts.
Use `persist::set_location(path)` to choose the file yourself.

The feature is on by default; disable default features to drop the `serde`
dependency.

## Persisted maps

`persisted_map(key)` is a [`SignalMap`](stores.md#collections-keyed-by-id-signal_map)
that is loaded from and saved to the same state file:

```rust,no_run
# use ripplet::prelude::*;
# type ChatId = u64;
# let chat = 1;
let drafts = persisted_map::<ChatId, String>("drafts");
drafts.insert(chat, "half-written reply".into());   // saved (batched)
let draft = drafts.get(&chat);                       // tracks `chat` only
```

Keys don't have to be strings: the map is stored as a list of
`[key, value]` pairs. Reads stay fine-grained; saving serializes the whole
map, batched with other writes.
