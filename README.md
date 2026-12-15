# Ripplet

**A reactive application framework for [GPUI](https://www.gpui.rs)**, the GPU-accelerated UI toolkit behind the Zed editor.

Ripplet is to GPUI what Solid, React and Next.js are to the DOM: signals, components, context, async data and routing, without `cx.listener`, `cx.notify()` or entity plumbing.

> Status: **1.0, stable.** Built against `gpui 0.3`; needs Rust 1.100. Ripplet's API follows SemVer;
> GPUI upgrades arrive in minor releases. See [Stability and versioning](docs/book/src/stability.md).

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
| Lists | `<For>`, `key` | `for_each` (keyed, state kept on reorder), `virtual_list` (100k+ rows) |
| App state | Zustand, Redux, `createStore` | `store`, `.select`, `.field`, `reducer` |
| Forms | React Hook Form | `text_input`, `checkbox`, `switch`, `segmented`, `select`, `form` + `rules` |
| Async | `createResource`, React Query | `resource` with cancellation and stale-while-revalidate |
| Routing | Next.js, React Router | `Router`, `:params`, `*rest`, layouts, `link`, `use_navigator` |
| Overlays | | `modal` (with focus trap), `toast::success(..)` |
| Accessibility | | Tab order, keyboard-operable controls, AccessKit roles and states, focus rings |
| Shortcuts | | `shortcut("mod-k", ..)`, scoped to the component |
| Persistence | `localStorage` | `persisted("key", default)` |
| Fonts | `next/font` | `App::font(include_bytes!(..))` |
| Motion & pixels | | `Spring`, `Tween`, `paint::FrameImages` |
| Testing | Testing Library | `testing::{mount, click, type_text, press}` in headless windows |

Debug builds also warn about the classic render loop (a component writing a
signal it read in the same render) and point at the line.

## Quick start

```toml
[dependencies]
ripplet = "1.0"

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

**[Read the guide →](https://irah02.github.io/ripplet/)** (source in [`docs/book`](docs/book/src/SUMMARY.md))

## Examples and apps

In this repository, under [`apps/`](apps), built only on Ripplet's public API and tested
headlessly:

* **Prism** (`cargo run --release -p ripplet-prism [image]`): a layered image editor in the
  style of pro suites. Documents in tabs, each with its own undo history; a tiled canvas where
  only changed tiles are recomposited; pixel layers with blend modes, opacity and locks;
  non-destructive adjustment layers (curves, levels, hue/saturation and more); marquee,
  ellipse and lasso selections that confine painting and filters; blur, sharpen, noise and
  stylize filters previewed live off the UI thread; crop, resize, rotate; brush, eraser,
  fill, gradient, eyedropper, move and zoom tools; docked Properties, Adjustments, Colour,
  Swatches, Navigator, Histogram, Layers and History panels; open PNG/JPEG/WebP, save
  layered `.prism` documents, export. Every action is a command, so an AI agent can edit
  images with it: `prism --mcp`.
* **Notes** (`cargo run -p ripplet-notes`): notes saved as you type, live search, a virtual
  list sidebar, keyed editors, context menus and toasts. Every action is a command, so it has
  a shortcut, a menu item, a palette entry and undo, and AI agents can use the app over MCP
  (`notes --mcp`).
* **Files** (`cargo run -p ripplet-files -- [folder]`): a file browser with folders listed on
  background threads, a reducer for back/forward history, breadcrumbs, keyboard navigation,
  a filter, hidden files, and image and text previews.

Elsewhere:

* **[ripplet-examples](https://github.com/irah02/ripplet-examples)**: a counter, a routing
  showcase, TodoMVC with persistence and shortcuts, a validated sign-up form, and a
  searchable 100,000-row list.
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
- [x] Field-level stores (`#[derive(Store)]`)
- [x] Multi-window apps, native menus, notifications
- [ ] `gpui-component` adapters
- [x] Devtools: node counts and per-component render stats
- [ ] Devtools: signal graph inspector
- [x] Project template (`cargo generate`)

## Development

```sh
cargo test --workspace     # reactive core, unit tests, headless GPUI window tests
```

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
