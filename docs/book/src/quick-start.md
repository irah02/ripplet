# Quick start

## Requirements

* Rust 1.100 or newer (edition 2024).
* Linux needs the usual GPUI system libraries, for example on Debian/Ubuntu:

  ```sh
  sudo apt install libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
      libx11-xcb-dev libxcb1-dev libvulkan-dev libfontconfig-dev
  ```

## A new app

The quickest start is the template, with a menu, a saved counter and a UI
test already wired up:

```sh
cargo install cargo-generate
cargo generate --git https://github.com/irah02/ripplet templates/app
```

Or by hand:

```sh
cargo new hello && cd hello
cargo add ripplet
```

GPUI is heavy to compile without optimisation. Add this to `Cargo.toml` so
dependencies are optimised even in debug builds, while your own code still
compiles quickly:

```toml
[profile.dev.package."*"]
opt-level = 2
```

Then `src/main.rs`:

```rust,no_run
use ripplet::prelude::*;

fn main() {
    RippletApp::new("Hello").size(640., 480.).run(app);
}

fn app() -> Component {
    component(|| {
        let name = signal(String::from("world"));
        move |_, _| {
            ui::page()
                .p_8()
                .gap_4()
                .child(ui::heading(format!("Hello, {}!", name.get())))
                .child(text_input(name).placeholder("Your name"))
        }
    })
}
```

`cargo run`, and type in the box: the heading follows along.

## What just happened

* `RippletApp::new(..).run(root)` starts GPUI, installs Ripplet and opens a window.
* `component(|| { setup; render })` is a component. The outer closure (setup)
  runs **once**; it creates the `name` signal. It returns the render closure.
* The render closure reads `name.get()`. Ripplet records that read, so when
  `text_input` writes to `name`, this component (and only components that read
  `name`) re-render.

## Examples

The [`ripplet-examples`](https://github.com/irah02/ripplet-examples) repository
has complete apps: a TodoMVC with persistence, a validated sign-up form, a
searchable 100,000-row list, and a routing showcase.
