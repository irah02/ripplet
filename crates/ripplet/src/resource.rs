//! Async data, like Solid's `createResource` / React Query's `useQuery`.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # mod api {
//! #     #[derive(Clone)]
//! #     pub struct User {
//! #         pub name: ripplet::gpui::SharedString,
//! #     }
//! #     pub async fn user(_id: i32) -> Result<User, String> {
//! #         Ok(User { name: "Ada".into() })
//! #     }
//! # }
//! # fn main() {
//! let user_id = signal(1);
//! let user = resource(move || user_id.get(), |id| async move { api::user(id).await });
//! // in render:
//! match user.state() {
//!     AsyncState::Loading => "Loading…".into_any_element(),
//!     AsyncState::Ready(u) => u.name.into_any_element(),
//!     AsyncState::Failed(e) => e.into_any_element(),
//!     _ => gpui::Empty.into_any_element(),
//! };
//! # }
//! ```

use std::cell::RefCell;
use std::fmt::Display;
use std::rc::Rc;

use gpui::{AnyElement, IntoElement, ParentElement, SharedString, Styled, Task, div};
use ripplet_reactive::{Signal, effect, on_cleanup, signal, untrack};

use crate::scheduler::spawn_local;

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
/// The state of an async value: loading, loaded, or failed.
pub enum AsyncState<T> {
    /// The first load is in progress.
    Loading,
    /// The value has loaded.
    Ready(T),
    /// Loading failed with this message.
    Failed(SharedString),
}

impl<T> AsyncState<T> {
    /// `true` while loading.
    pub fn is_loading(&self) -> bool {
        matches!(self, AsyncState::Loading)
    }
    /// The value, once loaded.
    pub fn ready(&self) -> Option<&T> {
        match self {
            AsyncState::Ready(v) => Some(v),
            _ => None,
        }
    }
}

/// A reactive handle to async data. `Copy`.
pub struct Resource<T: 'static> {
    state: Signal<AsyncState<T>>,
    refetch: Signal<u64>,
    refreshing: Signal<bool>,
}
impl<T> Clone for Resource<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Resource<T> {}

impl<T: Clone + 'static> Resource<T> {
    /// Current state (tracked).
    pub fn state(&self) -> AsyncState<T> {
        self.state.get()
    }
    /// The loaded value, if any (tracked).
    pub fn get(&self) -> Option<T> {
        self.state.with(|s| s.ready().cloned())
    }
    /// `true` during the first load, and a load for another source, when there
    /// is nothing to show yet (tracked). While a [`refetch`](Self::refetch)
    /// keeps the old value showing, [`refreshing`](Self::refreshing) is.
    pub fn loading(&self) -> bool {
        self.state.with(AsyncState::is_loading)
    }
    /// `true` while a [`refetch`](Self::refetch) is in flight (tracked). The
    /// old value stays visible meanwhile (stale-while-revalidate): show a small
    /// spinner instead of replacing the content.
    pub fn refreshing(&self) -> bool {
        self.refreshing.get()
    }

    /// Runs the fetcher again with the current source value, keeping the
    /// current value visible until the new one arrives.
    pub fn refetch(&self) {
        self.refetch.update(|n| *n += 1);
    }
    /// Renders the three states, like `<Suspense fallback=..>` plus an error
    /// boundary. Errors use a default view; match on [`Resource::state`] to customise.
    ///
    /// ```no_run
    /// # use ripplet::gpui::SharedString;
    /// # use ripplet::prelude::*;
    /// # #[derive(Clone)]
    /// # struct User {
    /// #     name: SharedString,
    /// # }
    /// # fn main() {
    /// # let user = resource(|| (), |_| async {
    /// #     Ok::<User, String>(User { name: "Ada".into() })
    /// # });
    /// user.view(|| ui::muted("Loading…"), |u| div().child(u.name));
    /// # }
    /// ```
    pub fn view<L: IntoElement, R: IntoElement>(
        &self,
        loading: impl FnOnce() -> L,
        ready: impl FnOnce(T) -> R,
    ) -> AnyElement {
        match self.state() {
            AsyncState::Loading => loading().into_any_element(),
            AsyncState::Ready(value) => ready(value).into_any_element(),
            AsyncState::Failed(error) => {
                let t = crate::ui::use_theme();
                div().text_sm().text_color(t.danger).child(error).into_any_element()
            }
        }
    }

    /// Optimistically replaces the value (e.g. after a mutation).
    pub fn mutate(&self, value: T) {
        self.state.set_always(AsyncState::Ready(value));
    }
}

/// Fetches whenever `source()` changes, to another value. A new fetch cancels the one in
/// flight; disposing the owning component cancels it too.
///
/// For work on a background thread, or a single run, see the table at
/// [`spawn_local`](crate::spawn_local).
pub fn resource<S, T, E, Fut>(
    source: impl Fn() -> S + 'static,
    fetcher: impl Fn(S) -> Fut + 'static,
) -> Resource<T>
where
    S: Clone + PartialEq + 'static,
    T: 'static,
    E: Display,
    Fut: Future<Output = Result<T, E>> + 'static,
{
    let state = signal(AsyncState::Loading);
    let refetch = signal(0u64);
    crate::boundary::Suspense::register(move || state.with(AsyncState::is_loading));
    let refreshing = signal(false);
    let mut last_refetch = 0u64;
    let mut last_input: Option<S> = None;
    let in_flight: Rc<RefCell<Option<Task<()>>>> = Rc::default();
    {
        let in_flight = in_flight.clone();
        on_cleanup(move || drop(in_flight.borrow_mut().take()));
    }
    effect(move || {
        let generation = refetch.get();
        let is_refetch = std::mem::replace(&mut last_refetch, generation) != generation;
        let input = source();
        // What `source` reads can change without what it returns.
        if !is_refetch && last_input.as_ref() == Some(&input) {
            return;
        }
        last_input = Some(input.clone());
        untrack(|| {
            if is_refetch && state.with(|s| s.ready().is_some()) {
                refreshing.set(true); // keep showing the old value
            } else if !state.with(AsyncState::is_loading) {
                // New input: the old value belongs to something else.
                state.set_always(AsyncState::Loading);
            }
        });
        // Only `source` is a dependency: signals the fetcher reads while
        // building its future must not trigger refetches.
        let future = untrack(|| fetcher(input));
        let task = spawn_local(async move {
            let next = match future.await {
                Ok(value) => AsyncState::Ready(value),
                Err(error) => AsyncState::Failed(error.to_string().into()),
            };
            ripplet_reactive::batch(|| {
                state.set_always(next);
                refreshing.set(false);
            });
        });
        // Replacing the task drops (cancels) the previous fetch.
        *in_flight.borrow_mut() = Some(task);
    });
    Resource { state, refetch, refreshing }
}
