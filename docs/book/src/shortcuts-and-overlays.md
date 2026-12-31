# Shortcuts, dialogs and toasts

## Keyboard shortcuts

```rust,no_run
# use ripplet::prelude::*;
# let (palette, help) = (signal(false), signal(false));
component(move || {
    shortcut("mod-k", move |_, _| palette.set(true));  // cmd-k on macOS, ctrl-k elsewhere
    shortcut("?", move |_, _| help.set(true));
    shortcut_when("escape", move || palette.get(), move |_, _| palette.set(false));
    move |_, _| div()
})
# ;
```

* Register in setup; the shortcut lives as long as the component.
* When several match, the most recently registered wins, so a dialog's
  `escape` overrides the page's.
* While a text input has focus, shortcuts without a modifier (`?`, `j`,
  `enter`) are left to the input. `escape` still works. `shortcut_while_typing`
  takes one from the input: Up and Down for a list of suggestions under it.
* Modifiers: `mod`, `cmd`/`super`, `ctrl`, `alt`/`option`, `shift`, `fn`.
  Keys use GPUI names: `enter`, `escape`, `tab`, `space`, `up`, `left`, `f1`...

## Dialogs

```rust,no_run
# use ripplet::prelude::*;
# fn delete() {}
let confirm = signal(false);
modal(confirm, "Delete project?", move || {
    ui::row()
        .child(ui::button("cancel", "Cancel", Variant::Ghost).on_click(move |_, _, _| confirm.set(false)))
        .child(ui::button("delete", "Delete", Variant::Danger).on_click(move |_, _, _| delete()))
})
# ;
```

The dialog is open while the signal is true. Escape and a click on the backdrop
close it. Its title and body stay current as the parent re-renders.

`wide_modal(open, title, max_width, body)` is a `modal` that may grow wider
than 560 pixels, for a grid or a picker. Both stay inside the window, and
scroll when it is too small for them.

## Toasts

```rust,no_run
# use ripplet::prelude::*;
# use ripplet::toast;
# let e = "";
toast::success("Saved");
toast::error(format!("Upload failed: {e}"));
toast::info("Copied");
```

Call from anywhere: event handlers, effects, async tasks. Toasts stack in the
bottom-right corner, dismiss themselves after four seconds, and close on click.
`App` renders the toast layer; when embedding Ripplet, render `toaster()` once.

## Tooltips, popovers and menus

A dialog never gets larger than its window: what doesn't fit is reached by
scrolling, below the title.

Close a dialog together with what it is about. Left open when its document is
closed or another one comes to the front, its buttons would change something
else:

```rust,no_run
# use ripplet::prelude::*;
# fn setup(active: Signal<Option<u64>>) {
let (rename, renaming) = (signal(false), signal(None::<u64>));
close_when(rename, move || renaming.get() != active.get());
# }
```

`tooltip(text)` plugs into GPUI's `.tooltip(..)` on any element with an id
and uses the current theme:

```rust,no_run
# use ripplet::prelude::*;
div().id("save").child("💾").tooltip(tooltip("Save (Ctrl+S)"))
# ;
```

`popover(id, open, trigger, content)` floats `content` below `trigger`
while `open` is true. Escape and clicks outside close it, and it stays
inside the window. Toggle `open` yourself, usually from the trigger's click.

`menu(id, open, trigger, items)` is a popover holding a list of
`MenuItem`s. It opens and closes by itself when `trigger` is clicked, or when
Enter or Space is pressed on one that has the focus, such as a `ui::button`.
`open` is there to open it from elsewhere, or to know. A trigger that changes
`open` in its own click handler is left to it, and one that must not open the
menu now calls `cx.stop_propagation()` in that handler. Up and Down move the highlight, skipping disabled items and
separators; Enter or a click chooses an item and closes the menu.
`context_menu(id, child, items)` opens the same list at the pointer when
`child` is right-clicked.

```rust,no_run
# use ripplet::prelude::*;
# fn rename() {}
# fn archive() {}
# fn delete() {}
# let can_archive = signal(true);
let open = signal(false);
let trigger = ui::button("more", "⋯", Variant::Ghost);
menu("more-menu", open, trigger, move || vec![
    MenuItem::new("Rename", rename).hint("F2"),
    MenuItem::new("Archive", archive).disabled(!can_archive.get()),
    MenuItem::separator(),
    MenuItem::new("Delete", delete).danger(),
])
# ;
```

`items` is called on every render, so items can depend on signals.

Menu actions are plain closures. When one needs the window or the app,
for example to copy to the clipboard, use `MenuItem::with_app`:

```rust,no_run
# use ripplet::prelude::*;
# use ripplet::gpui::ClipboardItem;
# let text = String::new();
MenuItem::with_app("Copy text", move |_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))
# ;
```

`context_menu`'s right-click target is a block sized by its child. An
absolutely positioned child (a full-window canvas, an overlay) gives it no
size, so make the target fill its parent with `.fill()`, or style it with
`.target_style(..)`:

```rust,no_run
# use ripplet::prelude::*;
# fn canvas_layer() -> Div { div() }
# fn scene_items() -> Vec<MenuItem> { vec![] }
# let canvas_layer = canvas_layer();
div().relative().size_full().child(context_menu("scene", canvas_layer, scene_items).fill())
# ;
```

## System notifications

`toast` shows a message inside the window. `notify` posts to the
operating system's notification center, which the user sees even when the
app is in the background:

```rust,no_run
# use ripplet::prelude::*;
# #[derive(Clone, Copy)]
# struct State;
# impl State { fn open(&self, _: &str) {} fn mark_read(&self, _: &str) {} }
# struct Contact { name: String }
# struct Message { text: String }
# let (state, contact, message) = (State, Contact { name: String::new() }, Message { text: String::new() });
# let (chat_id, open_id, read_id) = (String::new(), String::new(), String::new());
notify(
    Notification::new(&contact.name)
        .body(&message.text)
        .tag(&chat_id)                                   // newer replaces older
        .on_click(move |_, _| state.open(&open_id))      // also brings the app forward
        .action("Mark read", move |_, _| state.mark_read(&read_id)),
);
```

It needs no `cx`, so it can be called from channel handlers and effects.
The notification is shown under your app's name: set
`App::app_id(..)` and give the app a title. It's a no-op where the
platform has no notification service or the user turned notifications off.
`dismiss_notification(tag)` removes one. On Linux, GPUI can neither remove a
notification nor replace one that has the same tag: both stay until the desktop
or the user removes them.

GPUI has no system tray (status icon) support yet, so neither does Ripplet.
