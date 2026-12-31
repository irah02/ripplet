# Using gpui-component

[gpui-component](https://crates.io/crates/gpui-component), part of GPUI Kit, is
a large styled widget library for GPUI: tables, date pickers, code editors,
docks, charts, dialogs and more. Ripplet and gpui-component build on the same
GPUI, so its widgets render inside Ripplet components. The
`ripplet-gpui-component` crate does the wiring.

```toml
[dependencies]
ripplet = "3"
ripplet-gpui-component = "3"
```

gpui-component is a big dependency, so expect a long first build. That's why
this support lives in its own crate.

## Setup

Pass your `RippletApp` through `install`:

```rust,no_run
use ripplet::prelude::*;
use ripplet_gpui_component as gc;
# fn app() -> Component { component(|| |_, _| div()) }

fn main() {
    gc::install(RippletApp::new("Demo").theme(Theme::studio())).run(app);
}
```

`install` initialises gpui-component with your Ripplet theme's colours,
registers its icons, and wraps each window in its `Root`, which hosts its
dialogs, sheets, notifications and tooltips. After switching Ripplet's theme
at runtime, call `gc::sync_theme(&theme, cx)` so its widgets follow.

## Widgets bound to signals

These adapters bind a gpui-component widget to a signal in both directions,
like Ripplet's own controls:

```rust,no_run
# use ripplet::prelude::*;
# use ripplet_gpui_component as gc;
let name = signal(String::new());
let volume = signal(0.5f32);
let size = signal(2u32);
let dark = signal(true);

div()
    .child(gc::input(name).placeholder("Your name").cleanable())
    .child(gc::slider(volume, 0.0..=1.0).step(0.01))
    .child(gc::select(size, vec![(1, "Small".into()), (2, "Medium".into()), (3, "Large".into())]))
    .child(gc::switch("dark", dark).label("Dark mode"))
# ;
```

`gc::checkbox(id, signal)` works like `switch`. `switch` and `checkbox` return
the gpui-component widget, so its own options chain on.

## Everything else

Any other gpui-component widget works directly in a render:

```rust,no_run
# use ripplet::prelude::*;
# use ripplet_gpui_component as gc;
# fn save() {}
use gc::gpui_component::button::{Button, ButtonVariants as _};

Button::new("save").primary().label("Save").on_click(move |_, _, _| save())
# ;
```

Widgets that keep state in an entity (tables, editors, date pickers) are
created in `component_with`'s setup, which gets the window and app context.
Keep the entity in the render closure, and subscribe to its events there to
write your signals:

```rust,no_run
# use ripplet::prelude::*;
# use ripplet_gpui_component as gc;
use gc::gpui_component::date_picker::{DatePicker, DatePickerEvent, DatePickerState};

component_with(move |window, cx| {
    let due = signal(String::new());
    let state = cx.new(|cx| DatePickerState::new(window, cx));
    let changes = cx.subscribe(&state, move |_, event, _| match event {
        DatePickerEvent::Change(date) => due.set(date.format("%d %b %Y").unwrap_or_default().to_string()),
    });
    move |_, _| {
        let _ = &changes; // keep the subscription alive
        div().child(DatePicker::new(&state)).child(format!("Due {}", due.get()))
    }
})
# ;
```

The adapters in `ripplet-gpui-component` follow this pattern; read them when
binding another widget.
