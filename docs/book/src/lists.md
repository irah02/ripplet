# Lists

## Keyed lists: `for_each`

```rust
component(move || {
    let todos = signal(vec![/* Todo { id, title, done } */]);
    let rows = for_each(move || todos.get(), |t| t.id, |todo: Memo<Todo>| todo_row(todo));
    move |_, _| div().flex().flex_col().children(rows.render())
})
```

* Create the `ForEach` in **setup**, call `rows.render()` in render.
* Each key gets its own child component. It is created when the key first
  appears and kept, with its signals, focus and scroll position, while the key
  stays in the list, even when items move.
* A row receives a `Memo<T>` of *its* item, so editing one item updates one row.
* `rows.render()` only tracks the list of keys: a change inside an item doesn't
  re-render the parent.

### Making big lists fast

GPUI re-renders a parent's uncached children when the parent re-renders. For
long lists, cache the rows so GPUI skips the ones that didn't change:

```rust
for_each(..).cached_rows(StyleRefinement::default().w_full().h(px(44.)))
```

Cached views need a definite size, so this suits fixed-height rows.

## Virtual lists: `virtual_list`

For tens of thousands of rows, build only what's visible:

```rust
let people = signal(load_people()); // or a Memo<Vec<Person>>
virtual_list("people", people, |index, person: &Person| {
    div().h(px(32.)).child(person.name.clone())
})
.h_full()
```

Rows must share one height (GPUI measures the first). Rows see the list's
context and may contain components; a row's identity is its index, so state
that should follow an item belongs in the item or a store. The list re-renders when
the signal or memo changes; each row spans the list's width. The
[big list example](https://github.com/irah02/ripplet-examples) filters
100,000 rows as you type.
