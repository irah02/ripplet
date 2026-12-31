# Async data

| You want to | Use |
| --- | --- |
| load a value, and load it again when something changes | `resource` |
| compute it again on a background thread, where only the newest result counts | `restartable` |
| do one long piece of work, with progress and Cancel | `task` |
| `await` something on the UI thread, and set signals | `spawn_local` |
| the same, but only while a document or a window exists | `spawn_for` |
| get slow work off the UI thread, inside one of the above | `spawn_background` |
| receive what another thread or a library sends | `channel` or `listen` |
| run a library that needs tokio | `spawn_tokio` |

## Resources

```rust,no_run
# use ripplet::prelude::*;
# mod api {
#     #[derive(Clone, PartialEq)]
#     pub struct User;
#     pub async fn fetch_user(_: i32) -> Result<User, String> { todo!() }
# }
let user_id = signal(1);
let user = resource(move || user_id.get(), |id| async move { api::fetch_user(id).await });
```

A resource runs the fetcher whenever `source()` changes. A new fetch cancels
the one in flight, and disposing the component cancels it too. The fetcher
returns `Result<T, E>` where `E: Display`.

Render its state:

```rust,no_run
# use ripplet::prelude::*;
# #[derive(Clone, PartialEq)]
# struct User { name: String }
# fn f(user: Resource<User>) {
// The common case: loading, value, or a default error view.
user.view(|| ui::muted("Loading…"), |u| div().child(u.name));

// Or match yourself:
match user.state() {
    AsyncState::Loading => ui::muted("Loading…"),
    AsyncState::Ready(u) => div().child(u.name),
    AsyncState::Failed(message) => div().child(message),
    _ => div(),
}
# ;
# }
```

* `refetch()` runs the fetcher again **without** clearing the value: the old
  data stays on screen and `refreshing()` is true until the new data arrives
  (stale-while-revalidate). A change of `source()` does show `Loading`, since
  the old value belongs to something else.
* `mutate(value)` replaces the value optimistically after a mutation.

## Background work

The UI thread must never block. Run heavy or blocking work on GPUI's
background executor and await it:

```rust,no_run
# use ripplet::prelude::*;
# fn decode_textures() -> Result<Vec<u8>, String> { Ok(vec![]) }
let textures = resource(|| (), |_| async {
    spawn_background(async { decode_textures() }).await
});
```

`spawn_local(future)` runs a future on the UI thread (it may read and write
signals), and `sleep(duration)` is a timer. Keep the returned task alive, or
`.detach()` it, or drop it in `on_cleanup` to cancel.

When a future uses signals after an `.await`, they may be gone by then: the
user can close a document while a file picker is open for it. Start such work
with `spawn_for`, which stops it once what it belongs to is gone:

```rust,no_run
# use ripplet::prelude::*;
# use ripplet::dialogs::{self, OpenDialog};
# fn f(images: Signal<Vec<std::path::PathBuf>>) {
spawn_for(images, async move {
    if let Some(paths) = dialogs::open(OpenDialog::files().multiple()).await {
        images.update(|i| i.extend(paths));
    }
})
.detach();
# }
```

### Tasks with progress and cancellation

For synchronous work that reports progress and can be stopped — extracting a
batch of PDF pages, decoding many files — use `task`. It runs on the
background executor and returns a reactive handle:

```rust,no_run
# use ripplet::prelude::*;
# fn extract_page(_: usize) {}
# let (n, pages) = (3, 3);
let extraction = task(move |ctx: TaskCtx| {
    for i in 0..n {
        if ctx.cancelled() {
            return None;
        }
        ctx.progress(i as f32 / n as f32);
        extract_page(i);
    }
    Some(pages)
});
```

`extraction.progress()` (0..=1), `extraction.status()` and
`extraction.result()` are signals: read them in render to show a progress
bar, a spinner or a retry button. `status()` is `TaskStatus::Running`,
`Done`, `Cancelled` or `Failed` (a panic in the closure). Return `Some`
with the result or `None` once cancelled.

Dropping the handle cancels the task, as does `extraction.cancel()`. Keep the
handle in a component setup (and move it into render, or store it in a signal)
and the work stops when the component unmounts. Check `ctx.cancelled()`
between chunks so the background thread returns quickly.

Call `ctx.commit()?` right before the result is written or sent: from then on
the task can't be cancelled, so nobody is told "Cancelled" about a file that is
there.

### A window for the work: `job`

Most long work wants the same window: what is being done, how far it is, and a
Cancel button. `job()` has it ready:

```rust,no_run
# use ripplet::prelude::*;
# fn export_page(_: usize) -> Result<(), String> { Ok(()) }
fn export_button() -> Component {
    component(|| {
        let export = job();
        let start = move || {
            export.run(
                "Exporting 40 pages",
                |ctx| {
                    for page in 0..40 {
                        if ctx.cancelled() {
                            break;
                        }
                        export_page(page)?;
                        ctx.progress(page as f32 / 40.0);
                    }
                    Ok(40)
                },
                |result| match result {
                    Ok(pages) => drop(toast::success(format!("Exported {pages} pages"))),
                    Err(why) => drop(toast::error(why.to_string())),
                },
            );
        };
        move |_, _| {
            div()
                .child(ui::button("export", "Export", Variant::Primary).on_click(move |_, _, _| start()))
                .child(export.dialog())
        }
    })
}
# fn main() {}
```

The last closure runs on the UI thread, once, with the result, an error, or
`JobError::Cancelled`. Escape cancels as well. One job runs at a time, and
`run` returns `false` if another is still going. To fetch files with it that
your app needs only now and then, see [Updates](updates.md#files-fetched-when-they-are-needed).

### Latest wins: `restartable`

When only the newest result matters — filter previews while typing, search
results, a rendered page after zooming — `restartable(source, work)` reruns
whenever `source` changes, cancels the previous run, and never publishes a
stale result:

```rust,no_run
# use ripplet::prelude::*;
# use std::time::Duration;
# fn filter_previews(_: &str) -> Vec<u8> { vec![] }
let query = signal(String::new());
let previews = restartable(query, |query, ctx: TaskCtx| {
    if ctx.cancelled() {
        return None;
    }
    Some(filter_previews(&query))
})
.debounce(Duration::from_millis(150));
```

`source` can be a signal, a memo, or a closure that reads signals. Without
`.debounce(..)` a run starts as soon as the source changes; with it, rapid
changes coalesce and the run starts after the quiet period. The handle has
the same `progress()`, `status()`, `result()` and `cancel()` methods as
`task`, and cancels the current run when dropped.

## Data from other threads: `channel` and `listen`

Signals live on the UI thread; using one on another thread doesn't compile. When data comes from somewhere else (a
worker thread, a tokio-based library, a socket), give that code a
`Sender` and handle what it sends on the UI thread:

```rust,no_run
# use ripplet::prelude::*;
# use ripplet::channel;
# struct Message;
# struct Socket;
# impl Socket { fn recv(&mut self) -> Option<Message> { None } }
# fn render_messages(_: Signal<Vec<Message>>) -> Div { div() }
# let mut socket = Socket;
component(|| {
    let messages = signal(Vec::<Message>::new());
    let inbox = channel(move |msg: Message| messages.update(|m| m.push(msg)));

    // `Sender` is Send + Clone: move it into any thread or async task.
    std::thread::spawn(move || {
        while let Some(msg) = socket.recv() {
            if !inbox.send(msg) { break } // the component is gone
        }
    });

    move |_, _| render_messages(messages)
})
# ;
```

Messages that arrive together are handled in one `batch`, so a burst of a
thousand updates re-renders once. A channel created in a component's setup
closes when the component unmounts; `send` then returns `false`, which
tells producers to stop.

`listen(stream, handler)` does the same for any `futures::Stream`.

## Tokio: `spawn_tokio`

Many Rust libraries need a tokio runtime, which GPUI's executor is not.
Enable the `tokio` feature and run such futures with `spawn_tokio`; the
result can be awaited from UI code, including a resource fetcher:

```toml
ripplet = { version = "3", features = ["tokio"] }
```

```rust,no_run
# use ripplet::prelude::*;
# mod reqwest {
#     pub struct Response;
#     impl Response { pub async fn text(self) -> Result<String, std::io::Error> { todo!() } }
#     pub async fn get(_: String) -> Result<Response, std::io::Error> { todo!() }
# }
# let url = signal(String::new());
let page = resource(move || url.get(), |url| {
    spawn_tokio(async move { reqwest::get(url).await?.text().await })
});
```

Ripplet starts a small runtime on first use. To use your own, call
`ripplet::set_tokio_handle(handle)` at startup. For long-lived connections,
combine the two: spawn the connection with `tokio_handle().spawn(...)` and
send what it receives through a `channel`.

## Suspense and error boundaries

`suspense(fallback, children)` shows `fallback` while any `resource`
created inside `children` is loading with nothing to show yet. Children
stay mounted meanwhile, so their fetches run. A `refetch` keeps the old
value and doesn't bring the fallback back.

`error_boundary(fallback, children)` catches panics raised while a
component inside it sets up or renders. The broken subtree is disposed
and `fallback(message, reset)` is shown; `reset.reset()` rebuilds it.
Without a boundary, panics propagate as before. Panics in event handlers,
effects and async tasks aren't caught: report those errors through state.

```rust,no_run
# use ripplet::prelude::*;
# fn profile_page() -> Component { component(|| |_, _| div()) }
error_boundary(
    |error, reset| div().child(format!("Couldn't show the profile: {error}"))
        .child(ui::button("retry", "Try again", Variant::Primary).on_click(move |_, _, _| reset.reset())),
    || suspense(|| ui::muted("Loading…"), || profile_page()),
)
# ;
```
