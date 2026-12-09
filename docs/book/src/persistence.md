# Persisted state

```rust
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

`<app>` is the `App::app_id` if set, otherwise the window title. Writes are
batched (250 ms), atomic (write then rename), and flushed when the app quits.
Use `persist::set_location(path)` to choose the file yourself.

The feature is on by default; disable default features to drop the `serde`
dependency.
