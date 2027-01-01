# Ripplet

**A reactive application framework for [GPUI](https://www.gpui.rs)**, the GPU-accelerated UI toolkit behind the Zed editor.

Ripplet is to GPUI what Solid, React and Next.js are to the DOM: signals, components, context, async data and routing, without `cx.listener`, `cx.notify()` or entity plumbing.

> Status: **stable (3.x).** Built against `gpui 0.3`; needs Rust 1.100. Ripplet's API follows SemVer;
> GPUI upgrades arrive in minor releases. See [Stability and versioning](docs/book/src/stability.md), also for
> moving from 2.x.

## The same counter, two ways

<table>
<tr><th>Plain GPUI</th><th>Ripplet</th></tr>
<tr><td>

```rust
struct Counter { count: i32 }

impl Render for Counter {
    fn render(&mut self, _: &mut Window,
              cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .child(format!("{}", self.count))
            .child(
                div().id("inc").child("+1").on_click(
                    cx.listener(|this, _, _, cx| {
                        this.count += 1;
                        cx.notify();
                    }),
                ),
            )
    }
}

// cx.open_window(.., |_, cx| cx.new(|_| Counter { count: 0 }))
```

</td><td>

```rust
fn counter() -> Component {
    component(|| {
        let count = signal(0);
        move |_, _| {
            div()
                .child(format!("{}", count.get()))
                .child(
                    div().id("inc").child("+1").on_click(
                        move |_, _, _| count.update(|n| *n += 1),
                    ),
                )
        }
    })
}

// use it anywhere: .child(counter())
```

</td></tr>
</table>

Signals are `Copy`, so they move straight into handlers, effects, async tasks and child components. Writing one re-renders the components that read it, with no `notify` needed.

## What you get

| | Inspired by | Ripplet |
|---|---|---|
| State | Solid `createSignal`, `useState` | `signal`, `derived`, `memo`, `effect`, `watch`, `batch` |
| Components | Solid, React | `component(\|\| { setup; move \|_, _\| render })`, `.key()`, `component_props` |
| Context | `useContext` | `provide_context`, `use_context` |
| Lists | `<For>`, `key` | `keyed` (state kept on reorder), `virtual_list` (100k+ rows) |
| App state | Zustand, Redux, `createStore` | `store`, `.select`, `.field`, `reducer` |
| Forms | React Hook Form | `text_input`, `checkbox`, `switch`, `segmented`, `select`, `form` + `rules` |
| Async | `createResource`, React Query | `resource` with cancellation and stale-while-revalidate; `job`: long work with a progress window and Cancel |
| Routing | Next.js, React Router | `Router`, `:params`, `*rest`, layouts, `link`, `use_navigator` |
| Overlays | | `modal` (traps the focus, scrolls in a small window), `close_when`, `menu`, `toast::success(..)` |
| Accessibility | | Tab order, keyboard-operable controls, focus rings; names, roles and `announce(..)` for screen readers |
| Commands & undo | | `Command`s with a shortcut, menu item and palette entry; undo history |
| Shortcuts | | `shortcut("mod-k", ..)`, scoped to the component; `keymap::editor()`: a page where people change them |
| Languages | | `tr("Save")`, plurals, numbers, rows from right to left |
| Persistence | `localStorage` | `persisted("key", default)`, a backup, migrations, profiles |
| Fonts | `next/font` | `App::font(include_bytes!(..))` |
| Automation | | `--run` from the command line, MCP for AI agents, both through the same commands |
| Shipping | | Packages for Linux, macOS and Windows; signed updates, and large files fetched when first needed, with `ripplet-update` |
| Motion & pixels | | `Spring`, `Tween`, `paint::FrameImages` |
| Panels & editors | | split panes, tabs, docking, trees, `Viewport` (zoom and pan), timeline, data grid, property inspector |
| Drag & drop | | between elements, files from other apps, images on the clipboard |
| Unsaved work | | `unsaved::guard` asks before closing, `recovery` restores after a crash |
| Testing | Testing Library | `testing::{mount, click, type_text, press}` in headless windows, picture tests, `check_layout` at any window size, `screen_reader`, `check_stories` in every theme and size |
| Tracing | | `testing::trace()`: what each step made the app do, and `trace.why(..)` |
| Devtools | React Devtools | see components redraw and why, render counts, the signal graph |

Debug builds also warn about the classic render loop (a component writing a
signal it read in the same render) and point at the line.

## Ask why something redrew

`trace()` records what each step of a test makes your app do: signal writes, memos, effects and renders. The counts
are the same on every computer, unlike times, so a test can fail when something starts running too often:

```rust
let trace = trace();
let cx = mount(cx, cart);
let before = trace.work();
click(cx, "add");
let work = trace.work() - before;
assert_eq!((work.writes, work.memos, work.needed_renders()), (1, 1, 1));

println!("{}", trace.why("cart.rs:6"));
```

`why` follows a redraw back to the line that caused it:

```text
render cart.rs:6
  because memo i32 cart.rs:8 changed
  because signal i32 cart.rs:7 was set at cart.rs:11
  in click(add)
```

`RIPPLET_TRACE=1 cargo test -- --nocapture` traces your existing tests without changing them. In a running app, the
devtools answer the same question for the component you click. The flight recorder, off unless you turn it on, keeps
the last things an app did and saves them when it panics, so you can replay them as a test. More in
[Testing](docs/book/src/testing.md).

## Quick start

```toml
[dependencies]
ripplet = "3"

# GPUI is slow unoptimised; this keeps debug builds smooth.
[profile.dev.package."*"]
opt-level = 2
```

```rust
use ripplet::prelude::*;

fn main() {
    App::new("Hello").run(|| {
        Router::new()
            .route("/", |_| home())
            .route("/users/:id", |p| user(p.get("id").unwrap()))
            .layout(|outlet, _, _| ui::page().child(outlet))
            .into_component()
    });
}
```

**[Read the guide →](https://irah02.github.io/ripplet/introduction.html)** (source in [`docs/book`](docs/book/src/SUMMARY.md))

## Examples and apps

Built only on Ripplet's public API, each in its own repository:

* **[Quire](https://github.com/irah02/quire)**: a fast PDF reader and workbench on the PdfCraft
  engine. Pages are rendered pixel-exact on a thread pool, with find, thumbnails, outline, tabs
  and every action a command.
* **[Prism](https://github.com/irah02/prism)**: a layered image editor in the style of pro
  suites. It has documents in tabs with undo, a tiled canvas, blend modes, non-destructive
  adjustment layers, selections, live-previewed filters, docked panels, and MCP (`prism --mcp`).
* **[ripplet-examples](https://github.com/irah02/ripplet-examples)**: a counter, a routing
  showcase, TodoMVC, a validated sign-up form, a searchable 100,000-row list, and two small
  apps: **Notes** (notes saved as you type, search, context menus, MCP) and **Files** (a file
  browser with background listing, history, previews).
* **[Solar System](https://github.com/irah02/solar-explorer)**: a photoreal, interactive 3D
  orrery: ray-traced planets on all CPU cores, Earth's city lights and clouds, Saturn's rings,
  and a fly-to camera.

## How it works

* **`ripplet-reactive`** is a standalone, dependency-free reactive graph (push-pull,
  Solid/Reactively style). Memos stop propagation when their value is unchanged; diamonds run
  effects once.
* Each component is a GPUI entity whose render runs inside an observer. When a signal it read
  changes, Ripplet notifies that entity on the next tick, batching any number of writes.
* Identity is positional (call site plus occurrence), like React's rules of hooks; `.key(id)`
  overrides it.
* When GPUI drops a component, its scope is disposed: effects stop, requests cancel, shortcuts
  unregister.

GPUI re-renders the path from the window root to each notified view, plus uncached children.
Ripplet decides *which* views are notified; use `.cached(style)` for expensive subtrees. The
guide's [performance chapter](docs/book/src/performance.md) explains the trade-offs.

## Embedding in an existing GPUI app

```rust
ripplet::init(cx);
let view = cx.new(|cx| ripplet::Mounted::from_component(settings_page(), window, cx));
```

## Roadmap

- [x] Keyboard focus and screen-reader support for the controls
- [x] Error boundaries and coordinated loading (`Suspense` across resources)
- [x] Menus, context menus, popovers, tooltips; selectable text; images that free GPU memory
- [x] Multi-line text area, undo, long-line scrolling in `text_input`
- [x] Field-level stores (`#[derive(FieldStore)]`)
- [x] Multi-window apps, native menus, notifications
- [x] `gpui-component` adapters
- [x] Devtools: node counts and per-component render stats
- [x] Devtools: signal graph inspector
- [x] Project template (`cargo generate`)
- [x] Dockable panels, zoomable canvas, timeline and data grid
- [x] Drag and drop, file drops, images on the clipboard
- [x] Plugins

## Development

```sh
cargo test --workspace     # reactive core, unit tests, headless GPUI window tests
```

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
