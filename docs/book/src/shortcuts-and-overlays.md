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
