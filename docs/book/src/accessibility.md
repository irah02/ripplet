# Keyboard and accessibility

Ripplet's controls work from the keyboard and tell screen readers what
they are, through GPUI's [AccessKit](https://accesskit.dev) integration (VoiceOver
on macOS, Narrator and NVDA on Windows, Orca on Linux).

## What you get for free

| Control | Keys | Announced as |
|---|---|---|
| `ui::button` | Tab to reach, Space or Enter to press | button, with its label |
| `link` | Tab, Space or Enter | link |
| `checkbox` | Tab, Space or Enter toggles | checkbox, checked or not, with its label |
| `switch` | Tab, Space or Enter toggles | switch, on or off |
| `segmented` | **one** Tab stop; arrows move the selection, Home and End jump | radio group of radio buttons, "2 of 3" |
| `select` | arrows step the value while closed; Space or Enter opens; arrows move, Space or Enter picks, Escape closes | combo box, expanded or not, with its value; list options |
| `text_input` | Tab to reach, then type | text input, with its name, placeholder and value (not for passwords) |
| `slider` | arrows, Home and End | slider, with its value and range |
| `menu`, `context_menu` | arrows, also into submenus and out; Enter, Escape | menu, with its items |
| `menu_bar` | F10 opens it, Left and Right go to the next menu | menu items |
| `command_palette` | type, arrows, Enter | dialog; each command as the arrows reach it |
| `modal` | focus moves into it, Tab stays inside, Escape closes, focus returns to where it was | dialog, with its title |
| `toast` | | alert, read when it appears |

Tab and Shift-Tab follow the order elements are drawn. The focus ring shows
only when focus came from the keyboard, so mouse users don't see it.

## Your own elements

A clickable `div` becomes keyboard-accessible with three calls. GPUI turns
Space and Enter on a focused element into a click, so your `on_click` keeps
working unchanged:

```rust,no_run
# use ripplet::prelude::*;
# let starred = signal(false);
let t = use_theme();
div()
    .id("star")
    .focusable()
    .tab_stop(true)                                  // reachable with Tab
    .role(gpui::Role::Button)                        // what a screen reader says
    .aria_label("Star this planet")
    .focus_visible(move |s| ripplet::focus::focus_ring(s, &t))
    .on_click(move |_, _, _| starred.update(|s| *s = !*s))
    .child(if starred.get() { "★" } else { "☆" })
# ;
```

Give controls without visible text a label: `switch("digest", on).aria_label("Weekly digest")`.

## Labels and text

A label drawn beside a control is not connected to it. `field` connects them,
and so does `labelled`, which changes nothing about the layout:

```rust,no_run
# use ripplet::prelude::*;
# let author = signal(String::new());
div().flex().child("Author").child(labelled("Author", text_input(author)))
# ;
```

Both work for text fields, `select` and sliders. Those, and every other
control, also take a name of their own with `.aria_label("…")`.

Plain text, as in `.child("Nothing here yet")`, is **not** passed on to screen
readers by GPUI. Text that matters goes through `gpui::text!`:

```rust,no_run
# use ripplet::prelude::*;
div().child(gpui::text!("Nothing here yet"))
# ;
```

Say what happens away from the keyboard focus with `announce`:

```rust,no_run
ripplet::announce("12 results");
```

For composite widgets (a toolbar, a colour palette), follow the same pattern as
`segmented`: make the container the one Tab stop and handle the arrow keys
with `.on_key_down(..)`.

## Taking over Tab

Tab and Shift-Tab are actions (`focus::FocusNext`, `focus::FocusPrev`); the
innermost handler wins. A code editor that inserts tabs handles them itself:

```rust,no_run
# use ripplet::prelude::*;
# fn insert_tab() {}
div().on_action(|_: &ripplet::focus::FocusNext, _, _| insert_tab())
# ;
```

`focus::trap_focus(element, handle)` keeps Tab inside an element, as dialogs
do; `focus::focus_first_in` and `focus_last_in` move focus into one.

When you embed Ripplet in your own GPUI window, add Tab handling to your root
element with `ripplet::focus::tab_navigation(div())`.

## Testing it

`testing::press` presses and releases keys like a real keyboard, so keyboard
behaviour is testable headlessly:

```rust,no_run
# use ripplet::prelude::*;
# use ripplet::testing::{mount_app, press};
# fn f(cx: &mut gpui::TestAppContext, settings: fn() -> Component, agree: Signal<bool>) {
let cx = mount_app(cx, settings);   // mount_app includes Tab handling
press(cx, "tab space");             // focus the first control and toggle it
assert!(agree.get_untracked());
# }
```

`testing::screen_reader` returns what a screen reader is told about the window.
Hold your app to it that everything clickable has a name:

```rust,no_run
# use ripplet::testing::screen_reader;
# fn f(cx: &mut gpui::VisualTestContext) {
for thing in screen_reader(cx) {
    assert!(!thing.clickable || !thing.name.is_empty(), "{thing:#?}");
}
# }
```
