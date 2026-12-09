# Async data

## Resources

```rust
let user_id = signal(1);
let user = resource(move || user_id.get(), |id| async move { api::fetch_user(id).await });
```

A resource runs the fetcher whenever `source()` changes. A new fetch cancels
the one in flight, and disposing the component cancels it too. The fetcher
returns `Result<T, E>` where `E: Display`.

Render its state:

```rust
// The common case: loading, value, or a default error view.
user.view(|| ui::muted("Loading…"), |u| div().child(u.name))

// Or match yourself:
match user.state() {
    AsyncState::Loading => ..,
    AsyncState::Ready(u) => ..,
    AsyncState::Failed(message) => ..,
}
```

* `refetch()` runs the fetcher again **without** clearing the value: the old
  data stays on screen and `refreshing()` is true until the new data arrives
  (stale-while-revalidate). A change of `source()` does show `Loading`, since
  the old value belongs to something else.
* `mutate(value)` replaces the value optimistically after a mutation.

## Background work

The UI thread must never block. Run heavy or blocking work on GPUI's
background executor and await it:

```rust
let textures = resource(|| (), |_| async {
    spawn_background(async { decode_textures() }).await
});
```

`spawn_local(future)` runs a future on the UI thread (it may read and write
signals), and `sleep(duration)` is a timer. Keep the returned task alive, or
`.detach()` it, or drop it in `on_cleanup` to cancel.
