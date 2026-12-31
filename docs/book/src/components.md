# Components and props

## Setup once, render reactively

```rust,no_run
# use ripplet::prelude::*;
fn counter(start: i32) -> Component {
    component(move || {
        let count = signal(start);                    // setup: runs once
        move |_window, _cx| {                         // render: re-runs when
            div().child(format!("{}", count.get()))   // `count` changes
        }
    })
}
```

A component is a cheap *description*. You can create it in every render; its
setup runs only the first time it appears at its position, and the instance
(with its signals) is kept while it stays there.

Use `component_with(|window, cx| ..)` when setup needs GPUI access, for example
to read `cx.reduce_motion()` or focus something.

## Identity and keys

By default a component's identity is its **position**: the call site plus how
many times that call site was used during the parent's render. That is the
same rule as React's rules of hooks, applied to children, so helpers like
`counter()` can be used several times in a row without keys.

Lists that reorder, filter or insert need explicit keys:

```rust,no_run
# use ripplet::prelude::*;
# struct Item { id: u64 }
# fn row(_: u64) -> Component { component(|| |_, _| div()) }
# let items: Vec<Item> = vec![];
items.iter().map(|item| row(item.id).key(("row", item.id)))
# ;
```

Or use [`keyed`](lists.md), which keys rows for you. Changing a component's
key is also the way to throw away its state and start fresh.

In a debug build, Ripplet prints a warning when two components side by side
have the same key, as they would share one state. A test can ask for these with
`testing::warnings()`.

## Props

Plain function arguments are the simplest props, but they are captured by
setup, which runs once. If a prop can change while the component stays
mounted, choose one of these:

* **Pass a signal or memo.** The child reads it in render and stays current.
* **`Prop<T>`**: a static value *or* a reactive one, decided by the caller:

  ```rust,no_run
  # use ripplet::prelude::*;
  # let my_signal = signal(String::new());
  fn label(text: impl Into<Prop<String>>) -> Component {
      let text = text.into();
      component(move || move |_, _| div().child(text.get()))
  }

  label("fixed".to_string()); // static
  label(my_signal);           // reactive
  ```

* **`component_props(props, |props| ..)`**: the React model. On every parent
  render the latest props are written into a per-instance signal, and the child
  re-renders only if they changed (`!=`):

  ```rust,no_run
  # use ripplet::prelude::*;
  fn badge(label: String, count: u32) -> Component {
      component_props((label, count), |props| {
          let hovered = signal(false);           // instance state survives
          move |_, _| {
              let (label, count) = props.get();  // always the latest props
              div().child(format!("{label}: {count}"))
          }
      })
  }
  ```

## Lifecycle

When GPUI drops a component, its scope is disposed: effects stop, resources
cancel their in-flight requests, `on_cleanup` handlers run, and shortcuts it
registered are removed.

To save something when the app ends, use `on_exit`. It runs once, when the
window closes or the app quits, while the component's signals can still be read:

```rust,no_run
# use ripplet::prelude::*;
# fn write_down(_: &str) {}
# fn note() -> Component {
component(|| {
    let draft = signal(String::new());
    on_exit(move || draft.with(|d| write_down(d)));
    move |_, _| text_input(draft)
})
# }
```

GPUI's own `on_app_quit` is too late for that: when closing the last window
ends the app, its signals are already gone.
