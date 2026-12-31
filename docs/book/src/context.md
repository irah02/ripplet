# Context

Context passes values down the tree without threading them through every
function, like React's `useContext`.

```rust,no_run
# use ripplet::prelude::*;
#[derive(Clone, Copy)]
struct Session { user: Signal<Option<String>> }

fn app() -> Component {
    component(|| {
        provide_context(Session { user: signal(None) });
        move |_, _| div().child(profile_menu())
    })
}

fn profile_menu() -> Component {
    component(|| {
        let session = expect_context::<Session>();   // or use_context::<T>() -> Option<T>
        move |_, _| div().child(session.user.get().unwrap_or("Sign in".into()))
    })
}
```

* Read context in **setup**. It is looked up through the component tree at the
  moment you call it; event handlers and async tasks run outside the tree.
* A good pattern is a small `Copy` struct of signals (like `Session` above):
  provided once, and every reader gets fine-grained updates.
* `RippletApp` provides the [`Theme`](app-shell.md) this way. Override it for a
  subtree with `provide_context(theme)`.
