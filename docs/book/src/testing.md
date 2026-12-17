# Testing

Ripplet apps are tested at three levels: plain reactive logic with no window,
components in real headless GPUI windows, and whole apps through their
commands. All of it runs under `cargo test`, on every platform, with no
display.

## Setup

```toml
[dev-dependencies]
ripplet = { version = "1", features = ["test-support"] }
gpui = { version = "0.3", features = ["test-support"] }
```

## Reactive logic: no window needed

State that lives in signals, memos and stores can be tested directly. Create
it inside a `Root`, which owns it:

```rust
use ripplet::prelude::*;

#[test]
fn remaining_counts_open_todos() {
    let (_root, (todos, remaining)) = ripplet::Root::new(|| {
        let todos = signal(vec![todo("a", false), todo("b", true)]);
        let remaining = derived(move || todos.with(|t| t.iter().filter(|t| !t.done).count()));
        (todos, remaining)
    });
    assert_eq!(remaining.get(), 1);
    todos.update(|t| t[1].done = false);
    assert_eq!(remaining.get(), 2);
}
```

This is the fastest kind of test, so keep logic out of views where you can.

## Components in headless windows

`mount` opens a real GPUI window with no display and renders a component;
`mount_app` also adds the toast layer, as `App` does. The helpers then drive
it like a user:

```rust
use ripplet::testing::{click, drag, exists, mount, press, settle, type_text};

#[gpui::test]
fn adds_a_todo(cx: &mut gpui::TestAppContext) {
    let cx = mount(cx, todo_app);
    click(cx, "new-todo");          // focus the field
    type_text(cx, "Buy milk");
    press(cx, "enter");
    assert!(exists(cx, "todo-buy-milk"));
}
```

| Helper | Does |
|--------|------|
| `click(cx, sel)` | clicks the centre of the element |
| `drag(cx, sel, from, to, steps)` | drags with the left button between two points given as fractions of the element's size; works with sliders, curves, canvases and anything built on `drag_area` |
| `type_text(cx, text)` | types into the focused input |
| `press(cx, "ctrl-a backspace enter")` | presses keys in turn; use `secondary-` for Cmd on macOS and Ctrl elsewhere |
| `exists(cx, sel)` | whether the element was painted in the last frame |
| `settle(cx)` | runs pending effects, tasks and renders |

Elements are found by debug selector: `.debug_selector(|| "name".into())`.
Ripplet's controls expose their id as a selector, and their parts have
derived ones: dropdown items are `<id>-item-<n>`, tabs `<id>-tab-<n>`, tree
rows `<id>-row-<n>`.

### Time and background work

Work on background threads (`spawn_background`, async resources) finishes on
its own schedule. Call `cx.executor().allow_parking()` and settle in a loop
until the result shows. For timers, `cx.executor().advance_clock(duration)`
moves the test clock forward instantly.

## Whole apps through their commands

An app built on [commands](commands.md) can be tested the way an agent drives
it: through `automation::handle_mcp` or `handle_json`, with no clicking at
all. Each command is a tool with a validated schema, so these tests exercise
the same paths as the UI and survive layout changes.

## Leaks

A view that closes should free what it created. Check it with reactive node
counts:

```rust
let before = ripplet::reactive::live_nodes();
open_and_close_the_dialog(cx);
settle(cx);
assert_eq!(ripplet::reactive::live_nodes(), before);
```

`signal.is_alive()` checks one value, and `testing::images_freed()` counts
GPU images released. The [devtools graph](devtools.md) shows what is still
alive, and who owns it, when a count doesn't come back down.

## Fuzzing

For code with many interacting operations, such as an editor, a canvas, or a
reducer, a seeded random test finds what hand-written cases miss. Apply
thousands of random operations and check invariants after each one. Ripplet
tests its text input this way: random edits, cursor moves and IME calls over
emoji, combining marks and right-to-left text, asserting the selection stays
in bounds and an undo-all/redo-all round trip ends where it started. That
test found a crash that no example-based test had.
