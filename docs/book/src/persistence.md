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

`<app>` is the `App::app_id` if set, otherwise the window title. Writes are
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

## When the file breaks

Before an app's first change in a run, `state.json` is copied to
`state.json.backup`. If `state.json` can't be read one day, it is moved aside
(never deleted) and the app goes on with the backup. A single value that no
longer fits its type starts from its default, and stays in the file as
`<key>~unreadable`.

## Changing what you store

When a new version renames a key or stores it differently, say how the old
values become new ones, before the first `persisted`:

```rust,no_run
# use ripplet::persist;
# fn setup() -> Result<(), String> {
persist::migrate(1, |step, values| {
    // Step 0 leads from the first version to the second.
    if step == 0 && let Some(size) = values.remove("fontsize") {
        values.insert("text-size".into(), size);
    }
    Ok(())
})?;
# Ok(())
# }
```

Each step runs once per file. If one fails, none of them count. The file as it
was is kept as `state.json.version-0`.

## Profiles

`persist::save_profile("Drawing", &["theme", "panels"])` keeps what those
persisted signals hold now, and `use_profile("Drawing")` gives it back to them,
all at once. `profiles()` lists the names, for a menu. Signals made with
`persisted_with` can't be part of one.
