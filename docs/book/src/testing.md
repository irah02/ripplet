# Testing

Ripplet apps are tested at three levels: plain reactive logic with no window,
components in real headless GPUI windows, and whole apps through their
commands. All of it runs under `cargo test`, on every platform, with no
display.

## Setup

```toml
[dev-dependencies]
ripplet = { version = "3", features = ["test-support"] }
gpui = { version = "0.3", features = ["test-support"] }
```

## Reactive logic: no window needed

State that lives in signals, memos and stores can be tested directly. Create
it inside a `Root`, which owns it:

```rust,no_run
# struct Todo { done: bool }
# fn todo(_: &str, done: bool) -> Todo { Todo { done } }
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

```rust,no_run
# use ripplet::prelude::*;
# fn todo_app() -> Component { component(|| |_, _| div()) }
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
| `trace()` | records the work each of these causes ([below](#tracing-the-work-a-step-causes)) |

Elements are found by debug selector: `.debug_selector(|| "name".into())`.
Ripplet's controls expose their id as a selector, and their parts have
derived ones: dropdown items are `<id>-item-<n>`, tabs `<id>-tab-<n>`, tree
rows `<id>-row-<n>`.

### Does it fit?

`check_layout` gives the window several sizes and says what doesn't work there:
an element you name that isn't wholly in view, an open dialog that reaches out
of the window, and anything clickable without a name for screen readers.

```rust,no_run
# use ripplet::prelude::*;
# use ripplet::testing::{check_layout, mount};
# fn editor() -> Component { component(|| |_, _| div()) }
# fn f(cx: &mut gpui::TestAppContext) {
let cx = mount(cx, editor);
let problems = check_layout(cx, &[(1280., 800.), (800., 600.), (480., 640.)], &["save", "zoom"]);
assert!(problems.is_empty(), "{problems:#?}");
# }
```

### Time and background work

Work on background threads (`spawn_background`, async resources) finishes on
its own schedule. Call `cx.executor().allow_parking()` and settle in a loop
until the result shows. For timers, `cx.executor().advance_clock(duration)`
moves the test clock forward instantly.

### Tracing the work a step causes

> Since Ripplet 2.1.

`trace()` records what each helper call makes the app do: signal writes, memo
and effect runs, renders, mounts and commands. Print it to see them, with
what ran because of something nested under it:

```text
── click(inc): 1 write, 1 memo, 1 effect, 6 renders (5 wasted) · 171µs
   write   i32 counter.rs:14
   effect  counter.rs:16 · 2µs
   memo    i32 counter.rs:15 · 1µs
   render  counter.rs:8 · 2µs
   ...
```

To trace a test without changing it, set `RIPPLET_TRACE`; each step prints as
it ends:

```sh
RIPPLET_TRACE=1 cargo test adds_a_todo -- --nocapture
```

The counts are the same on every machine, where a time is not, so a test can
hold a step to them and catch an effect that starts to run too often:

```rust,no_run
# use ripplet::prelude::*;
# use ripplet::testing::{click, mount};
# fn todo_app() -> Component { component(|| |_, _| div()) }
# fn f(cx: &mut gpui::TestAppContext) {
let trace = ripplet::testing::trace();
let cx = mount(cx, todo_app);
let before = trace.work();
click(cx, "toggle-1");
let work = trace.work() - before;
assert_eq!((work.writes, work.effects, work.needed_renders()), (1, 0, 1));
# }
```

A *wasted* render is one where nothing the component reads had changed. GPUI
redraws the window when a button is pressed and released, and redraws what is
around a changed component, so most clicks have some;
[`cached`](performance.md) components avoid them. `needed_renders()` leaves
them out. Work your test causes without a helper is listed as
`(outside a step)`. Layout and painting are not traced, and times are the
test platform's: compare them only with each other.

### Asking why something ran

`trace.why(…)` follows one thing back to its cause: what changed, the line
that changed it, and what ran that line, up to the test's step.

```rust,no_run
# use ripplet::prelude::*;
# let trace = ripplet::testing::trace();
println!("{}", trace.why("cart.rs:31"));
```

```text
render cart.rs:31
  because memo i32 cart.rs:12 changed
  because signal i32 cart.rs:9 was set at cart.rs:24
  written by command cart.add
  in click(add-one)
```

Name it by any part of its line in the trace: where a component, memo or
effect was created, a command's id, or `render cart.rs` for the last component
drawn from that file. It explains the last time it ran, and passes over
wasted renders if there is a better answer. When several values changed
together, it names the first one that made the thing run.

## Replaying what a running app did

`App::flight_recorder(true)` keeps the last 2,000 things an app did: the
commands it ran, and every change to the signals you name, with the line that
made it. A panic saves them to a file in the app's data folder, and so does
the "Save recording" command. It is for you; the user's unsaved work comes back
with [`recovery`](unsaved-work.md).

```rust,no_run
use ripplet::prelude::*;
use ripplet::recorder;

fn app() -> Component {
    component(|| {
        let cart = signal(Vec::<String>::new());
        recorder::track("cart", cart);
        move |_, _| div().child(format!("{} items", cart.with(|c| c.len())))
    })
}

fn main() {
    App::new("Shop").flight_recorder(true).run(app);
}
```

Print a recording to read what led up to the problem, or play it to the app
in a test:

```rust,no_run
# use ripplet::prelude::*;
# use ripplet::testing::mount;
# fn app() -> Component { component(|| |_, _| div()) }
# fn f(cx: &mut gpui::TestAppContext) {
use ripplet::{recorder::Recording, testing::replay};

let cx = mount(cx, app);
let recording = Recording::load("tests/crash.json").unwrap();
replay(cx, &recording).unwrap();
# }
```

`replay` runs the same commands and compares the tracked signals after each.
It stops at the first step that goes differently: "`price` is 18, but was 20".
A command that panicked runs again too, so the test fails until it is fixed.

Clicks and keys are only known through the commands they run and the tracked
signals they change, so an app whose actions are [commands](commands.md)
replays best. Untracked state, files and the network are not recorded.

**A recording holds what the user did and typed.** The recorder is off unless
you turn it on, and never sends anything. Don't track passwords, and tell
people what is in a file before they send it to you.

## Picture tests

Counting elements doesn't notice a wrong colour or text drawn over text. A
picture test draws a component without opening a window and compares it with a
saved image:

```rust,no_run
# use ripplet::prelude::*;
# fn price_tag(_: u32) -> Component { component(|| |_, _| div()) }
use ripplet::testing::Picture;

#[test]
fn a_price_tag_looks_right() {
    Picture::new("price-tag").size(200., 80.).check(|| price_tag(12));
}
```

The first run saves `tests/pictures/price-tag.png`. Look at it, then commit
it. When a later run draws something else, the test fails, says where, and
puts the new image in `target/pictures/`. To accept the new look, run with
`RIPPLET_PICTURES=update`.

* It works on Linux and macOS. GPUI can't draw without a window on Windows, so
  the check is skipped there, as it is without a graphics driver. Set
  `RIPPLET_PICTURES=require` in CI to fail instead of skipping.
* Systems draw text slightly differently. Compare on one system, and give the
  picture its own font with `.font(include_bytes!("…"), "Family")`.
* `.draw(…)` returns the image, to check pixels yourself.

## Whole apps through their commands

An app built on [commands](commands.md) can be tested the way an agent drives
it: through `automation::handle_mcp` or `handle_json`, with no clicking at
all. Each command is a tool with a validated schema, so these tests exercise
the same paths as the UI and survive layout changes.

## Leaks

A view that closes should free what it created. Check it with reactive node
counts:

```rust,no_run
# use ripplet::prelude::*;
# use ripplet::testing::settle;
# fn open_and_close_the_dialog(_: &mut gpui::VisualTestContext) {}
# fn f(cx: &mut gpui::VisualTestContext) {
let before = ripplet::reactive::live_nodes();
open_and_close_the_dialog(cx);
settle(cx);
assert_eq!(ripplet::reactive::live_nodes(), before);
# }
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

## Stories: every component, every way

A `Story` shows a component in a typical state. Keep a list of them, and you
have a gallery to look at and a test that goes through all of it:

```rust,no_run
# use ripplet::prelude::*;
use ripplet::story::{self, Story};

fn stories() -> Vec<Story> {
    vec![Story::new("Save button", || {
        component(|| |_, _| ui::row().child(ui::button("save", "Save", Variant::Primary)))
    })]
}

// examples/stories.rs: choose a story, theme, size and direction.
fn main() {
    App::new("Stories").run(|| story::gallery(stories()));
}

// In a test:
fn stories_are_sound(cx: &mut gpui::TestAppContext) {
    let problems = ripplet::testing::check_stories(cx, stories());
    assert!(problems.is_empty(), "{problems:#?}");
}
# use ripplet::gpui;
```

The test shows each story in all three themes, with large controls, from right
to left and with less motion, in a narrow window. It reports what doesn't fit,
what has no name for a screen reader, and where Tab gets stuck. It doesn't judge
looks: use the gallery or a picture test for that. Ripplet's own components are
checked this way; `cargo run -p ripplet --example stories` shows them.
