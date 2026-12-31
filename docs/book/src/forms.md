# Forms and controls

## Controls

Every control takes a `Signal` and keeps it in sync, so there are no change
handlers to write.

```rust,no_run
# use ripplet::prelude::*;
# #[derive(Clone, Copy, PartialEq)]
# enum Size { S, M, L }
# #[derive(Clone, Copy, PartialEq)]
# enum Plan { Free, Pro }
# fn save(_: String) {}
# let password = signal(String::new());
let name = signal(String::new());
let agree = signal(false);
let dark = signal(true);
let size = signal(Size::M);
let plan = signal(Plan::Pro);

div()
    .child(text_input(name).placeholder("Name").on_submit(|text| save(text)))
    .child(text_input(password).password())
    .child(checkbox("agree", agree, "I accept the terms"))
    .child(switch("dark", dark))
    .child(segmented("size", size, [(Size::S, "S"), (Size::M, "M"), (Size::L, "L")]))
    .child(select("plan", plan, vec![(Plan::Free, "Free".into()), (Plan::Pro, "Pro".into())]))
# ;
```

All of them work from the keyboard and report their state to screen readers;
see [Keyboard and accessibility](accessibility.md). `text_input` supports selection, clipboard, IME composition, password masking
and `autofocus()`; text longer than the field scrolls to keep the cursor in view. `select` closes on outside click or Escape, and its option
list can change while it's open.

## Multi-line text: `text_area`

`text_area` wraps, grows with its content between a minimum and maximum
number of rows, then scrolls:

```rust,no_run
# use ripplet::prelude::*;
# let notes = signal(String::new());
text_area(notes).rows(3, 10).placeholder("Notes")
# ;
```

By default Enter starts a new line and Ctrl/⌘+Enter submits. For a chat
composer, flip it: Enter sends, Shift+Enter starts a new line.

```rust,no_run
# use ripplet::prelude::*;
# let draft = signal(String::new());
# fn send(_: String) {}
text_area(draft).rows(1, 6).submit_on_enter().on_submit(move |text| send(text))
# ;
```

## Giving up an edit, and where the keys go next

`on_cancel` runs when the user presses Escape in the field. The field takes
the key, so a dialog around it stays open. `on_submit_in` is `on_submit` with
the window at hand:

```rust,no_run
# use ripplet::prelude::*;
# let name = signal(String::new());
# let renaming = signal(true);
# fn rename(_: String) {}
text_input(name)
    .autofocus()
    .on_submit(move |text| {
        rename(text);
        renaming.set(false);
    })
    .on_cancel(move |_, _| renaming.set(false))
# ;
```

When a field disappears with the keyboard focus, as this one does, what had
the focus before it gets it back.

## Read-only text you can copy: `selectable_text`

Plain text elements can't be selected. For message bodies, logs or error
details, use `selectable_text`: it wraps like normal text and inherits the
surrounding font and colour, and the user can select it with the mouse
(double-click for a word) or Ctrl/⌘+A, then copy. It is focusable for
copying but isn't a Tab stop.

```rust,no_run
# use ripplet::prelude::*;
# struct Message { body: String }
# let message = Message { body: String::new() };
div().max_w(px(420.)).child(selectable_text(message.body.clone()))
# ;
```

### Editing keys

Both fields share one editor:

| Keys | Action |
|---|---|
| Ctrl/⌘+Z, Ctrl/⌘+Shift+Z (Ctrl+Y) | Undo, redo. Typing is undone a word at a time. |
| Ctrl+←/→ (⌥ on macOS) | Move by word; add Shift to select |
| Ctrl+Backspace/Delete (⌥ on macOS) | Delete a word |
| Home/End | Start/end of the row; Ctrl/⌘+Home/End for the whole text; add Shift to select |
| Page Up/Page Down | A page up or down in a `text_area` that scrolls |
| ↑/↓ | Previous/next visual line in a `text_area`, keeping the column |
| Double-click, triple-click | Select a word, a line; dragging on selects more of them |
| Middle button (Linux) | Paste what was selected last |

Setting the bound signal from code (say, clearing a composer after sending)
starts a fresh undo history.

## Validation

```rust,no_run
# use ripplet::prelude::*;
# fn create(_: String, _: String) {}
component(|| {
    let form = form();
    let email = form.field(signal(String::new()), [rules::required("Enter your email"), rules::email()]);
    let password = form.field(signal(String::new()), [rules::min_len(8, "At least 8 characters")]);
    let terms = form.field(signal(false), [rules::checked("Please accept the terms")]);

    move |_, _| {
        ui::column()
            .child(field("Email", text_input(email.value), email.error()))
            .child(field("Password", text_input(password.value).password(), password.error()))
            .child(field("", checkbox("terms", terms.value, "I accept the terms"), terms.error()))
            .child(ui::button("go", "Create account", Variant::Primary)
                .on_click(move |_, _, _| form.submit(|| create(email.get(), password.get()))))
    }
})
# ;
```

* Errors are derived values. They update as the user types, and `error()`
  shows them once the field was edited or a submit was attempted.
* `form.submit(f)` runs `f` only if every field is valid; otherwise it reveals
  all errors and moves the keyboard to the first invalid field, if that is a
  text field. `form.is_valid()` is reactive, for disabling a button.
* Rules are checked in order; the first failure wins. Built in: `required`,
  `min_len`, `max_len`, `email`, `checked`. Write your own with
  `rules::custom(|value| (bad).then(|| "message".into()))`.
* `field(label, control, error)` lays out a label, the control and its error.
