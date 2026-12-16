# Using gpui-component

[gpui-component](https://crates.io/crates/gpui-component), part of GPUI Kit, is
a large styled widget library for GPUI: tables, date pickers, code editors,
docks, charts, dialogs and more. Ripplet and gpui-component build on the same
GPUI, so its widgets render inside Ripplet components. The
`ripplet-gpui-component` crate does the wiring.

```toml
[dependencies]
ripplet = "1"
ripplet-gpui-component = "1"
```

gpui-component is a big dependency, so expect a long first build. That's why
this support lives in its own crate.

## Setup

Pass your `App` through `install`:

```rust
use ripplet::prelude::*;
use ripplet_gpui_component as gc;

fn main() {
    gc::install(App::new("Demo").theme(Theme::studio())).run(app);
}
```

`install` initialises gpui-component with your Ripplet theme's colours,
registers its icons, and wraps each window in its `Root`, which hosts its
dialogs, sheets, notifications and tooltips. After switching Ripplet's theme
at runtime, call `gc::sync_theme(&theme, cx)` so its widgets follow.

## Widgets bound to signals

These adapters bind a gpui-component widget to a signal in both directions,
like Ripplet's own controls:

```rust
let name = signal(String::new());
let volume = signal(0.5f32);
let size = signal(2u32);
let dark = signal(true);

div()
    .child(gc::input(name).placeholder("Your name").cleanable())
    .child(gc::slider(volume, 0.0..=1.0).step(0.01))
    .child(gc::select(size, vec![(1, "Small".into()), (2, "Medium".into()), (3, "Large".into())]))
    .child(gc::switch("dark", dark).label("Dark mode"))
```

`gc::checkbox(id, signal)` works like `switch`. `switch` and `checkbox` return
the gpui-component widget, so its own options chain on.

## Everything else

Any other gpui-component widget works directly in a render:

```rust
use gc::gpui_component::button::{Button, ButtonVariants as _};

Button::new("save").primary().label("Save").on_click(move |_, _, _| save())
```

Widgets that keep state in an entity (tables, editors, date pickers) are
created in `component_with`'s setup, which gets the window and app context.
Keep the entity in the render closure, and subscribe to its events there to
write your signals:

```rust
component_with(move |window, cx| {
    let state = cx.new(|cx| SomeState::new(window, cx));
    let _sub = cx.subscribe(&state, move |_, event, _| { /* write signals */ });
    move |_, _| {
        let _ = &_sub; // keep the subscription alive
        SomeWidget::new(&state)
    }
})
```

The adapters in `ripplet-gpui-component` follow this pattern; read them when
binding another widget.
