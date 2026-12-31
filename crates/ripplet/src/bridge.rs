//! Getting data from other threads and async runtimes into signals.
//!
//! Signals live on the UI thread. Libraries built on tokio (HTTP clients,
//! databases, chat protocols) or your own worker threads produce data
//! elsewhere. [`channel`] gives them a `Send` [`Sender`]; whatever they send
//! is handed to your handler on the UI thread, where it can write signals.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # struct Message;
//! # fn receive() -> Message {
//! #     Message
//! # }
//! # fn render(_: Signal<Vec<Message>>) -> Div {
//! #     div()
//! # }
//! # fn main() {
//! component(|| {
//!     let messages = signal(Vec::new());
//!     let inbox = channel(move |msg: Message| messages.update(|m| m.push(msg)));
//!     std::thread::spawn(move || loop { inbox.send(receive()); });
//!     move |_, _| render(messages)
//! });
//! # }
//! ```
//!
//! With the `tokio` feature, [`spawn_tokio`] runs a future on a tokio
//! runtime and lets UI code `.await` its result.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use futures::channel::mpsc::{UnboundedSender, unbounded};
use futures::{FutureExt, Stream, StreamExt};
use ripplet_reactive::{batch, current_owner, on_cleanup, with_owner};

/// The sending half of a [`channel`]: `Send`, `Sync` and cheap to clone, so
/// it can be moved into threads and async tasks.
pub struct Sender<T>(UnboundedSender<T>);

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        Sender(self.0.clone())
    }
}

impl<T> std::fmt::Debug for Sender<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sender").field("closed", &self.0.is_closed()).finish()
    }
}

impl<T> Sender<T> {
    /// Queues `message` for the UI thread. Returns false once the receiving
    /// side is gone (its component unmounted), so producers can stop.
    pub fn send(&self, message: T) -> bool {
        self.0.unbounded_send(message).is_ok()
    }

    /// Whether the receiving side is gone.
    pub fn is_closed(&self) -> bool {
        self.0.is_closed()
    }
}

/// Creates a channel whose messages are passed to `handler` on the UI
/// thread. Messages that arrive together are handled in one [`batch`], so
/// a burst of a thousand updates re-renders once.
///
/// Created in a component's setup, it closes when the component unmounts:
/// pending messages are dropped and [`Sender::send`] returns false.
pub fn channel<T: Send + 'static>(handler: impl FnMut(T) + 'static) -> Sender<T> {
    let (tx, rx) = unbounded();
    listen(rx, handler);
    Sender(tx)
}

/// How long one batch may keep the UI thread, so a stream that is always ready
/// can't freeze the window.
const MAX_BATCH: Duration = Duration::from_millis(8);

/// Lets the UI thread's other work run before continuing.
async fn yield_now() {
    let mut yielded = false;
    std::future::poll_fn(|cx| {
        if std::mem::replace(&mut yielded, true) {
            return std::task::Poll::Ready(());
        }
        cx.waker().wake_by_ref();
        std::task::Poll::Pending
    })
    .await
}

/// Passes each item of `stream` to `handler` on the UI thread, batching
/// items that are ready together. Stops when the stream ends or, if called
/// in a component's setup, when the component unmounts.
pub fn listen<S>(stream: S, handler: impl FnMut(S::Item) + 'static)
where
    S: Stream + 'static,
{
    let owner = current_owner();
    let handler = Rc::new(RefCell::new(handler));
    let task = crate::spawn_local(async move {
        // Fused: the drain below can see the end, and polling again after it
        // panics for some streams.
        let mut stream = Box::pin(stream.fuse());
        while let Some(first) = stream.next().await {
            with_owner(owner, || {
                batch(|| {
                    let mut handler = handler.borrow_mut();
                    handler(first);
                    // Drain everything already queued into the same batch.
                    let started = Instant::now();
                    while started.elapsed() < MAX_BATCH
                        // The handler may have closed what it works for.
                        && owner.is_none_or(ripplet_reactive::owner_alive)
                        && let Some(Some(item)) = stream.next().now_or_never()
                    {
                        handler(item);
                    }
                })
            });
            yield_now().await;
        }
    });
    if owner.is_some() {
        let task = RefCell::new(Some(task));
        on_cleanup(move || drop(task.take()));
    } else {
        task.detach();
    }
}

#[cfg(feature = "tokio")]
pub use tokio_support::{set_tokio_handle, spawn_tokio, tokio_handle};

#[cfg(feature = "tokio")]
mod tokio_support {
    use std::future::Future;
    use std::sync::OnceLock;

    use tokio::runtime::{Handle, Runtime};

    static HANDLE: OnceLock<Handle> = OnceLock::new();
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();

    /// Uses your own tokio runtime for [`spawn_tokio`] instead of Ripplet's.
    /// Call before the first `spawn_tokio`; returns false if one is already set.
    pub fn set_tokio_handle(handle: Handle) -> bool {
        HANDLE.set(handle).is_ok()
    }

    /// The tokio runtime [`spawn_tokio`] uses: yours from
    /// [`set_tokio_handle`], or a small multi-threaded one Ripplet starts on
    /// first use.
    pub fn tokio_handle() -> Handle {
        HANDLE
            .get_or_init(|| {
                RUNTIME
                    .get_or_init(|| {
                        tokio::runtime::Builder::new_multi_thread()
                            .worker_threads(2)
                            .thread_name("ripplet-tokio")
                            .enable_all()
                            .build()
                            .expect("ripplet: failed to start the tokio runtime")
                    })
                    .handle()
                    .clone()
            })
            .clone()
    }

    /// Runs `future` on tokio right away; `.await` the result from UI code
    /// (a [`crate::spawn_local`] task, a resource fetcher, an event handler's
    /// task). A panic in `future` is resumed where the result is awaited.
    ///
    /// ```no_run
    /// # use ripplet::prelude::*;
    /// # mod reqwest {
    /// #     pub struct Response;
    /// #     impl Response {
    /// #         pub async fn text(self) -> Result<String, String> {
    /// #             Ok(String::new())
    /// #         }
    /// #     }
    /// #     pub async fn get(_url: String) -> Result<Response, String> {
    /// #         Ok(Response)
    /// #     }
    /// # }
    /// # fn main() {
    /// # let url = signal(String::new());
    /// let page = resource(move || url.get(), |url| spawn_tokio(async move {
    ///     reqwest::get(url).await?.text().await
    /// }));
    /// # }
    /// ```
    pub fn spawn_tokio<F>(future: F) -> impl Future<Output = F::Output> + 'static
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        /// Stops the work when nobody waits for it any more.
        struct Stop<T>(tokio::task::JoinHandle<T>);
        impl<T> Drop for Stop<T> {
            fn drop(&mut self) {
                self.0.abort();
            }
        }
        let mut task = Stop(tokio_handle().spawn(future));
        async move {
            match (&mut task.0).await {
                Ok(value) => value,
                Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
                Err(e) => panic!("ripplet: tokio task cancelled: {e}"),
            }
        }
    }
}
