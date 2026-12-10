# Shortcuts, dialogs and toasts

## Keyboard shortcuts

```rust
component(|| {
    shortcut("mod-k", |_, _| palette.set(true));  // cmd-k on macOS, ctrl-k elsewhere
    shortcut("?", |_, _| help.set(true));
    shortcut_when("escape", move || palette.get(), move |_, _| palette.set(false));
    move |_, _| ..
})
```

* Register in setup; the shortcut lives as long as the component.
* When several match, the most recently registered wins, so a dialog's
  `escape` overrides the page's.
* While a text input has focus, shortcuts without a modifier (`?`, `j`,
  `enter`) are left to the input. `escape` still works.
* Modifiers: `mod`, `cmd`/`super`, `ctrl`, `alt`/`option`, `shift`, `fn`.
  Keys use GPUI names: `enter`, `escape`, `tab`, `space`, `up`, `left`, `f1`...

## Dialogs

```rust
let confirm = signal(false);
modal(confirm, "Delete project?", move || {
    ui::row()
        .child(ui::button("cancel", "Cancel", Variant::Ghost).on_click(move |_, _, _| confirm.set(false)))
        .child(ui::button("delete", "Delete", Variant::Danger).on_click(move |_, _, _| delete()))
})
```

The dialog is open while the signal is true. Escape and a click on the backdrop
close it. Its title and body stay current as the parent re-renders.

## Toasts

```rust
toast::success("Saved");
toast::error(format!("Upload failed: {e}"));
toast::info("Copied");
```

Call from anywhere: event handlers, effects, async tasks. Toasts stack in the
bottom-right corner, dismiss themselves after four seconds, and close on click.
`App` renders the toast layer; when embedding Ripplet, render `toaster()` once.

## Tooltips, popovers and menus

`tooltip(text)` plugs into GPUI's `.tooltip(..)` on any element with an id
and uses the current theme:

```rust
div().id("save").child("💾").tooltip(tooltip("Save (Ctrl+S)"))
```

`popover(id, open, trigger, content)` floats `content` below `trigger`
while `open` is true. Escape and clicks outside close it, and it stays
inside the window. Toggle `open` yourself, usually from the trigger's click.

`menu(id, open, trigger, items)` is a popover holding a list of
`MenuItem`s. Up and Down move the highlight, skipping disabled items and
separators; Enter or a click chooses an item and closes the menu.
`context_menu(id, child, items)` opens the same list at the pointer when
`child` is right-clicked.

```rust
let open = signal(false);
let trigger = ui::button("more", "⋯", Variant::Ghost).on_click(move |_, _, _| open.update(|o| *o = !*o));
menu("more", open, trigger, move || vec![
    MenuItem::new("Rename", rename).hint("F2"),
    MenuItem::new("Archive", archive).disabled(!can_archive.get()),
    MenuItem::separator(),
    MenuItem::new("Delete", delete).danger(),
])
```

`items` is called on every render, so items can depend on signals.

Menu actions are plain closures. When one needs the window or the app,
for example to copy to the clipboard, use `MenuItem::with_app`:

```rust
MenuItem::with_app("Copy text", move |_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))
```

`context_menu`'s right-click target is a block sized by its child. An
absolutely positioned child (a full-window canvas, an overlay) gives it no
size, so make the target fill its parent with `.fill()`, or style it with
`.target_style(..)`:

```rust
div().relative().size_full().child(context_menu("scene", canvas_layer, scene_items).fill())
```

## System notifications

`toast` shows a message inside the window. `notify` posts to the
operating system's notification center, which the user sees even when the
app is in the background:

```rust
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
`dismiss_notification(tag)` removes one.

GPUI has no system tray (status icon) support yet, so neither does Ripplet.
