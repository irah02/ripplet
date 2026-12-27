# Embedding in an existing GPUI app

Ripplet components are GPUI views, so you can adopt Ripplet one screen at a
time.

```rust,no_run
# use ripplet::prelude::*;
# use ripplet::gpui;
# fn settings_page() -> Component { component(|| |_, _| div()) }
# fn f(window: &mut Window, cx: &mut gpui::App) {
// once, at startup:
ripplet::init(cx);

// anywhere you'd create a view:
let view = cx.new(|cx| ripplet::Mounted::from_component(settings_page(), window, cx));
# }
```

`init` installs the scheduler, the text input key bindings and shortcut
handling; it's idempotent. The returned entity is an ordinary view: put it in
a pane, a window, or a parent element's children.

If you use toasts, render `ripplet::toaster()` once near the top of the window.
To use a plain GPUI view inside a Ripplet component, pass the `Entity` as a
child; entities are elements.
