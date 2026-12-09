# Testing

Enable the test helpers in `Cargo.toml`:

```toml
[dev-dependencies]
ripplet = { git = "https://github.com/irah02/ripplet", features = ["test-support"] }
gpui = { version = "0.3", features = ["test-support"] }
```

Then mount components in real, headless GPUI windows:

```rust
use ripplet::testing::{click, exists, mount, press, type_text};

#[gpui::test]
fn adds_a_todo(cx: &mut gpui::TestAppContext) {
    let cx = mount(cx, todo_app);
    type_text(cx, "Buy milk");
    press(cx, "enter");
    assert!(exists(cx, "todo-buy-milk"));
}
```

* Find elements by `.debug_selector(|| "name".into())`. Controls expose their
  id as a selector; dropdown items are `<id>-item-<n>`.
* `mount_app` also renders the toast layer.
* Pure reactive logic needs no window: create state in a `Root` and assert on
  signals directly.

```rust
let (_root, count) = ripplet::Root::new(|| signal(0));
count.update(|n| *n += 1);
assert_eq!(count.get(), 1);
```
