# Forms and controls

## Controls

Every control takes a `Signal` and keeps it in sync, so there are no change
handlers to write.

```rust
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
```

All of them work from the keyboard and report their state to screen readers;
see [Keyboard and accessibility](accessibility.md). `text_input` supports selection, clipboard, IME composition, password masking
and `autofocus()`. `select` closes on outside click or Escape, and its option
list can change while it's open.

## Validation

```rust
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
```

* Errors are derived values. They update as the user types, and `error()`
  shows them once the field was edited or a submit was attempted.
* `form.submit(f)` runs `f` only if every field is valid; otherwise it reveals
  all errors. `form.is_valid()` is reactive, for disabling a button.
* Rules are checked in order; the first failure wins. Built in: `required`,
  `min_len`, `max_len`, `email`, `checked`. Write your own with
  `rules::custom(|value| (bad).then(|| "message".into()))`.
* `field(label, control, error)` lays out a label, the control and its error.
