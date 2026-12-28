# Lists

## Keyed lists: `for_each`

```rust,no_run
# use ripplet::prelude::*;
# #[derive(Clone, PartialEq)]
# struct Todo { id: u64, title: String, done: bool }
# fn todo_row(_: Memo<Todo>) -> Component { component(|| |_, _| div()) }
component(move || {
    let todos = signal(Vec::<Todo>::new());
    let rows = for_each(move || todos.get(), |t| t.id, |todo: Memo<Todo>| todo_row(todo));
    move |_, _| div().flex().flex_col().children(rows.render())
})
# ;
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

```rust,no_run
# use ripplet::prelude::*;
# #[derive(Clone, PartialEq)]
# struct Todo { id: u64, title: String, done: bool }
# fn todo_row(_: Memo<Todo>) -> Component { component(|| |_, _| div()) }
# let todos = signal(Vec::<Todo>::new());
for_each(move || todos.get(), |t| t.id, todo_row).cached_rows(StyleRefinement::default().w_full().h(px(44.)))
# ;
```

Cached views need a definite size, so this suits fixed-height rows.

## Virtual lists: `virtual_list`

For tens of thousands of rows, build only what's visible:

```rust,no_run
# use ripplet::prelude::*;
# #[derive(Clone, PartialEq)]
# struct Person { name: String, score: u32 }
# fn load_people() -> Vec<Person> { vec![] }
let people = signal(load_people()); // or a Memo<Vec<Person>>
virtual_list("people", people, |index, person: &Person| {
    div().h(px(32.)).child(person.name.clone())
})
.h_full()
# ;
```

Rows must share one height (GPUI measures the first). Rows see the list's
context and may contain components; a row's identity is its index, so state
that should follow an item belongs in the item or a store. The list re-renders when
the signal or memo changes; each row spans the list's width. The
[big list example](https://github.com/irah02/ripplet-examples) filters
100,000 rows as you type.

## Rows of any height: `feed`

Chat logs, timelines and comment threads have rows of different heights.
`feed` virtualizes them: only rows near the viewport are built, and each is
measured as it is laid out. Create it in setup, render it in render:

```rust,no_run
# use ripplet::prelude::*;
# #[derive(Clone, PartialEq)]
# struct Message { id: u64, text: String }
# fn bubble(_: &Message) -> Div { div() }
# fn load_older() {}
component(move || {
    let messages = signal(Vec::<Message>::new());
    let log = feed(move || messages.get(), |m| m.id, |m: &Message| bubble(m))
        .align_bottom()            // a chat log: starts at the newest message
        .follow_tail()             // keep new messages in view while at the end
        .on_reach_start(load_older); // fetch the previous page near the top
    move |_, _| div().size_full().child(log.render().size_full())
})
# ;
```

Each render, the items are compared with the previous ones by key and value,
and only the range that changed is re-measured. Appending, prepending a page
of history, editing or deleting one message is cheap, and prepending keeps
the view on the message you were reading. Rows are identified by key, so a
component inside a row keeps its state while its item stays in the list.

`log.scroll_to_end()`, `log.scroll_to_key(&id)`, `log.reveal_key(&id)` and
`log.is_at_end()` control and query the scroll position.

> **Row functions that borrow the item.** In Rust 2024 a function like
> `fn bubble(m: &Message) -> impl IntoElement` is assumed to keep borrowing
> `m`, which a list row can't allow. Declare that it doesn't:
> `fn bubble(m: &Message) -> impl IntoElement + use<>`. The same applies to
> `virtual_list` rows.

## Scrollbars

`scrollbar` shows where you are in a list, and can be dragged. Create the
list's scroll handle in setup, give it to both, and put the bar after the list
in a `relative()` container:

```rust,no_run
# use ripplet::prelude::*;
# use ripplet::gpui::UniformListScrollHandle;
# component(|| {
# let lines = signal(Vec::<String>::new());
let scroll = UniformListScrollHandle::new(); // from `ripplet::gpui`

move |_, _| {
    div()
        .relative()
        .h_full()
        .child(virtual_list("log", lines, |_, line: &String| div().child(line.clone())).track_scroll(&scroll).h_full())
        .child(scrollbar("log-bar", &scroll))
}
# });
```

It works the same with a `ListHandle` (for `variable_list`) and with GPUI's
`ScrollHandle` (for `.overflow_y_scroll()`; put the bar beside that element,
not in it). `scrollbar_x` goes along the bottom. A bar hides when everything
fits. Data grids and tree views have theirs built in.
