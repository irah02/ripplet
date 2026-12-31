# App state: stores and reducers

A handful of signals in a context struct covers most apps. When state grows
into one larger structure, a store keeps it in one place while letting each
component subscribe to just the part it uses.

## `store` and `select`

```rust,no_run
# use ripplet::prelude::*;
# #[derive(Clone, PartialEq)]
# struct Todo { done: bool }
# #[derive(Clone, Copy, PartialEq)]
# enum Filter { All, Active }
#[derive(Clone)]
struct AppState { user: String, todos: Vec<Todo>, filter: Filter }

let state = store(AppState { user: "Ada".into(), todos: vec![], filter: Filter::All });
provide_context(state);

// in a component's setup:
let state = expect_context::<Store<AppState>>();
let remaining = state.select(|s| s.todos.iter().filter(|t| !t.done).count());
let user = state.select(|s| s.user.clone());

// anywhere:
state.update(|s| s.filter = Filter::Active);
```

A selector is a memo: it re-runs when the store changes, but its readers are
notified only when the *selected value* changed. Changing `filter` above does
not re-render components that only show `user`.

## Two-way fields

`field` gives a `Signal` for one field, synced both ways, ideal for controls:

```rust,no_run
# use ripplet::prelude::*;
# #[derive(Clone)]
# struct AppState { user: String }
# let state = store(AppState { user: String::new() });
let name = state.field(|s| &mut s.user);
text_input(name)
# ;
```

## Reducers

When you want every change to go through one function (Elm, Redux):

```rust,no_run
# use ripplet::prelude::*;
# #[derive(Clone)]
# struct Todo { done: bool }
# #[derive(Clone, Default)]
# struct Todos { items: Vec<Todo> }
# impl Todos { fn add(&mut self, _: String) {} fn toggle(&mut self, _: u64) {} }
enum Action { Add(String), Toggle(u64), ClearDone }

let (todos, dispatch) = reducer(Todos::default(), |s, action| match action {
    Action::Add(title) => s.add(title),
    Action::Toggle(id) => s.toggle(id),
    Action::ClearDone => s.items.retain(|t| !t.done),
});

ui::button("clear", "Clear done", Variant::Ghost)
    .on_click(move |_, _, _| dispatch.send(Action::ClearDone))
# ;
```

`Dispatch` is `Copy`, so it drops into any handler.

## Collections keyed by id: `signal_map`

A `Signal<HashMap<K, V>>` notifies every reader when any value changes. For
state keyed by id (messages per chat, documents by path, users by id), use a
`SignalMap`: each key is its own signal.

```rust,no_run
# use ripplet::prelude::*;
# use ripplet::signal_map;
# type ChatId = u64;
# let (chat, other) = (1, 2);
let unread = signal_map::<ChatId, u32>();

unread.insert(chat, 0);
unread.update(&chat, |n| *n += 1);   // re-renders only readers of `chat`
unread.upsert(other, || 0, |n| *n += 1);
unread.remove(&chat);                 // frees the entry's signal

// In render:
let n = unread.get(&chat);            // tracks `chat` only
let ids = unread.keys();              // tracks inserts and removals only
```

Pass `unread.signal(&chat)` to a row component and the row reads and writes
its own entry directly. Keys keep insertion order.

## Field-level stores: `#[derive(FieldStore)]`

A `Store<T>` is a single signal, so everything that reads it re-runs when
any part of `T` changes. For a document with many independent parts,
derive a **field-level store** instead: one signal per field.

```rust,no_run
# use ripplet::prelude::*;
# #[derive(FieldStore, Clone, Default, PartialEq)]
# struct Brush { size: f32 }
# let history = UndoHistory::new();
# let loaded = Doc::default();
#[derive(FieldStore, Clone, Default, PartialEq)]
struct Doc {
    title: String,
    zoom: f32,
    #[store(nested)] // Brush derives FieldStore too
    brush: Brush,
}

let doc = field_store(Doc::default()); // a `DocStore`, `Copy`
doc.zoom.set(2.0);                     // only readers of `zoom` re-run
doc.brush.size.update(|s| *s += 1.0);  // nested fields are signals too
let snapshot: Doc = doc.get();         // the whole value
doc.set(loaded);                       // writes only the fields that differ
doc.track(&history);                   // every field in undo snapshots
```

* The store is named `<Type>Store`, with the struct's visibility; each
  field keeps its own. Plain fields need `Clone + PartialEq`. The struct may
  be generic.
* `get`, `get_untracked`, `set` and `track` come from the `FieldStoreOps`
  trait (in the prelude).
* Views still re-render with their parent unless they're `.cached(...)`
  (see [Performance](performance.md)): field stores decide *which* cached
  views need to update.
