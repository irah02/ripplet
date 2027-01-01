# Fonts, theming and the app shell

## `App`

`App` says how your app starts. GPUI has a type of the same name for the
running app, the one in `cx: &mut gpui::App`. The prelude has Ripplet's, so
write GPUI's as `gpui::App`.

```rust,no_run
# use ripplet::prelude::*;
# macro_rules! include_bytes { ($path:literal) => { b"" } }
# fn root() -> Component { component(|| |_, _| div()) }
App::new("Atlas")
    .app_id("dev.example.Atlas")     // Wayland app_id / X11 WM_CLASS, persistence folder
    .size(1200., 800.)
    .theme(Theme::light())
    .font(include_bytes!("../assets/Inter.ttf"))
    .run(root);
```

* `app_id` lets Linux launchers match the window to its `.desktop` file (name
  and icon in the dock). Name the `.desktop` file after it.
* `font` embeds a font in the binary and makes its family available to
  `.font_family("…")`, like `next/font`. Check the font's license; most good
  open fonts use the SIL Open Font License.
* The window quits the app when closed (`quit_on_close(false)` to keep running).

## Theme

`Theme` is a small set of colours provided through context. The `ui` helpers
(`page`, `card`, `heading`, `muted`, `button`, `row`, `column`) and the
controls read it with `use_theme()`.

```rust,no_run
# use ripplet::prelude::*;
# use ripplet::gpui::rgb;
let mut theme = Theme::light();
theme.accent = rgb(0x1f6feb).into();
provide_context(theme);
```

The helpers return plain GPUI elements, so keep chaining style methods to
adjust them, or skip them and style everything yourself; nothing in Ripplet
depends on them.

`Theme` is `#[non_exhaustive]`: build one by starting from `Theme::dark()` or
`Theme::light()` and setting fields, so a colour added in a later release
doesn't break your code.

## Default font

`App::font_family("Inter")` sets the font every text inherits. Without it,
macOS and Windows use the system UI font; on Linux, where GPUI's system font
often doesn't resolve, Ripplet picks the first installed of Inter, Noto Sans,
Cantarell, Ubuntu, DejaVu Sans, Liberation Sans, Roboto and Open Sans.

## Where to keep files

`ripplet::app_data_dir()` returns the app's per-user data folder, creating
it if needed: `~/.local/share/<app id>` on Linux,
`~/Library/Application Support/<app id>` on macOS and `%APPDATA%\<app id>` on
Windows. `persisted` state lives there too, in `state.json`. Keep
databases, caches and downloads next to it:

```rust,no_run
# use ripplet::prelude::*;
let db = ripplet::app_data_dir().expect("no home folder").join("app.db");
```

## Files opened from the desktop

On Linux and Windows, a file opened with your app arrives as an argument
(`std::env::args_os()`). On macOS it never does: Finder tells the running app,
also about the file it is started with. `on_open_files` hears of those, once
the first window is open:

```rust,no_run
# use ripplet::prelude::*;
# fn root() -> Component { component(|| |_, _| div()) }
App::new("Viewer")
    .on_open_files(|files| {
        for file in files {
            ripplet::command::trigger("file.open", Args::new().with("path", file));
        }
    })
    .run(root);
```

## More windows

`open_window(cx, NewWindow::new(title), root)` opens another window from
any event handler. It gets the app's theme (or `.theme(..)` for its own),
font, toasts and focus handling, and runs `root()` like the main window.

```rust,no_run
# use ripplet::prelude::*;
# #[derive(Clone, Copy)]
# struct State;
# fn settings(_: State) -> Component { component(|| |_, _| div()) }
# let state = State;
ui::button("prefs", "Settings…", Variant::Ghost).on_click(move |_, _, cx| {
    open_window(cx, NewWindow::new("Settings").size(480., 360.).min_size(360., 280.), move || settings(state));
})
# ;
```

A new window doesn't inherit context from the component that opened it:
capture the state it needs (Ripplet state is `Copy`). Closing the window
disposes everything it created; a component inside can close its own
window with `window.remove_window()`. With `quit_on_close` (the default),
the app quits when the last window closes.

`await` what `open_window` returns to have the window's handle, or the reason
why it couldn't be opened; ignore it, and a toast tells the user.

Shortcuts and commands work in the window they were registered in. A command
for the whole app says so: `Command::new("app.quit", "Quit").in_every_window()`.

### Reopening where they were

`NewWindow::remember("settings")` opens a window where it was last time, with
the size it had, maximized or full screen if it was. For the app's first
window, it is `App::remember_window()`:

```rust,no_run
# use ripplet::prelude::*;
# fn root() -> Component { component(|| |_, _| div()) }
App::new("Notes").size(900., 600.).remember_window().run(root);
```

The size you give is for the first time. If the display is gone, or smaller
now, the window opens where it can be reached. On Wayland, only the size and
state come back: there, the desktop alone decides where windows go.

## Application menus

`app_menus_once(cx, menus)` sets the app's menus from `AppMenu`s of the
same `MenuItem`s as `menu` and `context_menu`. On macOS they become the
native menu bar. Linux and Windows have no native application menu bar,
so put `menu_bar()` at the top of your window: it draws the same menus
there, and nothing on macOS.

```rust,no_run
# use ripplet::prelude::*;
# #[derive(Clone, Copy)]
# struct State;
# impl State { fn new_chat(&self) {} }
# fn body() -> Div { div() }
# let state = State;
component_with(move |_, cx| {
    app_menus_once(cx, vec![
        AppMenu::new("File", vec![
            MenuItem::new("New chat", move || state.new_chat()).keys("mod-n"),
            MenuItem::separator(),
            MenuItem::with_app("Quit", |_, cx| cx.quit()).keys("mod-q"),
        ]),
    ]);
    move |_, _| div().size_full().flex().flex_col().child(menu_bar()).child(body())
})
# ;
```

Native menus don't follow signals by themselves: call `app_menus_once`
again when labels or `disabled` states should change, or use `app_menus`,
which does. `keys` shows a shortcut beside the item; it doesn't make it (use
`shortcut` or a command for that).

On macOS, the first menu is shown under the app's name. Ripplet puts one there
with what every Mac app has: Hide, Hide Others, Show All, and your item called
"Quit", moved out of its menu. To fill it yourself, with About and Preferences
say, give a menu made with `AppMenu::application(items)`; other systems don't
show it.

`menu_bar` works by keyboard too: F10 opens it, and Left and Right go from one
menu to the next. If you draw a bar of your own, `menu_bar_keys` adds those.

## Colours people can read

If users pick the accent colour, use `with_accent`: the text on it turns dark
or light to stay readable, and the focus ring follows.

```rust
# use ripplet::gpui::rgb;
# use ripplet::ui::Theme;
let theme = Theme::dark().with_accent(rgb(0xffe14d));
assert_eq!(theme.contrast_problems(), []);
```

`contrast_problems()` lists the colours of a theme that are too much alike, by
the web's accessibility rules; check your own theme with it in a test.
`with_readable_colors()` mends them, and `ui::contrast` and `ui::readable` do
the same for any two colours.
