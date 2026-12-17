//! App state in one place, like Zustand / Redux / Solid's `createStore`.
//!
//! A [`Store`] holds a whole state struct. Components subscribe to *slices*
//! with [`Store::select`] and re-render only when their slice changes, no
//! matter how often the rest of the state changes.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # #[derive(Clone)]
//! # struct Todo {
//! #     done: bool,
//! # }
//! # #[derive(Clone)]
//! # enum Filter {
//! #     All,
//! #     Active,
//! # }
//! #[derive(Clone)]
//! struct AppState { user: String, todos: Vec<Todo>, filter: Filter }
//! # fn main() {
//! # let initial = AppState { user: String::new(), todos: Vec::new(), filter: Filter::All };
//! let state = store(initial);
//! provide_context(state);
//!
//! // anywhere below:
//! let state = expect_context::<Store<AppState>>();
//! let remaining = state.select(|s| s.todos.iter().filter(|t| !t.done).count());
//! state.update(|s| s.filter = Filter::Active);
//! # }
//! ```

use std::rc::Rc;

use ripplet_reactive::{Memo, Signal, derived, signal, untrack, watch};

/// Shared, reactive state. `Copy`; put it in context or pass it around.
pub struct Store<T: 'static> {
    state: Signal<T>,
}

impl<T> Clone for Store<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Store<T> {}

/// Creates a [`Store`] owned by the current scope.
pub fn store<T: 'static>(initial: T) -> Store<T> {
    Store { state: signal(initial) }
}

impl<T: PartialEq + 'static> Store<T> {
    #[track_caller]
    /// Replaces the whole value and notifies readers, unless it is equal to the
    /// old one. See [`Signal::set`](crate::Signal::set).
    pub fn set(&self, value: T) {
        self.state.set(value)
    }
}

impl<T: 'static> Store<T> {
    /// Reads the whole state (tracked: re-runs on *any* change; prefer `select`).
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.state.with(f)
    }

    /// Reads without subscribing.
    pub fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        untrack(|| self.state.with(f))
    }

    /// Mutates the state; subscribers of slices that changed are notified.
    #[track_caller]
    pub fn update(&self, f: impl FnOnce(&mut T)) {
        self.state.update(f)
    }

    #[track_caller]
    /// Replaces the whole value and notifies readers even if it is unchanged.
    /// See [`Signal::set_always`](crate::Signal::set_always).
    pub fn set_always(&self, value: T) {
        self.state.set_always(value)
    }

    /// A derived slice. Notifies only when the selected value changes (`!=`).
    /// Create it in setup (it's a memo), read it in render.
    pub fn select<U: PartialEq + 'static>(&self, f: impl Fn(&T) -> U + 'static) -> Memo<U> {
        let state = self.state;
        derived(move || state.with(&f))
    }

    /// A two-way bound signal for one field: writes go into the store and store
    /// changes flow back. Ideal for inputs: `text_input(state.field(|s| &mut s.name))`.
    /// Create it in setup.
    pub fn field<U>(&self, lens: impl Fn(&mut T) -> &mut U + 'static) -> Signal<U>
    where
        U: Clone + PartialEq + 'static,
    {
        let lens = Rc::new(lens);
        let state = self.state;
        // The lens needs `&mut T`; read through `update_if(.. false)`, which
        // borrows mutably but never notifies.
        let read = {
            let lens = lens.clone();
            move || {
                let mut out = None;
                untrack(|| {
                    state.update_if(|s| {
                        out = Some(lens(s).clone());
                        false
                    })
                });
                out.expect("store was disposed")
            }
        };
        let field = signal(read());
        // store -> field
        {
            watch(
                move || {
                    state.track();
                    read()
                },
                move |value, _| {
                    if untrack(|| field.with(|f| f != value)) {
                        field.set(value.clone());
                    }
                },
                false,
            );
        }
        // field -> store
        watch(
            move || field.get(),
            move |value, _| {
                state.update_if(|s| {
                    let slot = lens(s);
                    if slot != value {
                        *slot = value.clone();
                        true
                    } else {
                        false
                    }
                })
            },
            false,
        );
        field
    }

    /// The underlying signal (for APIs that take one).
    pub fn signal(&self) -> Signal<T> {
        self.state
    }
}

impl<T: Clone + 'static> Store<T> {
    /// Clones the whole state (tracked).
    pub fn get(&self) -> T {
        self.state.get()
    }
}

/// Elm/Redux-style state: all changes go through `reduce(state, action)`.
/// Returns the store (for `select`) and a `Copy` dispatcher.
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # #[derive(Clone, Default, PartialEq)]
/// # struct Todos;
/// # fn reduce(_: &mut Todos, _: Action) {}
/// enum Action { Add(String), Toggle(u64), ClearDone }
/// # fn main() {
/// let (todos, dispatch) = reducer(Todos::default(), reduce);
/// ui::button("clear", "Clear done", Variant::Ghost).on_click(move |_, _, _| dispatch.send(Action::ClearDone));
/// # }
/// ```
pub fn reducer<T: 'static, A: 'static>(
    initial: T,
    reduce: impl Fn(&mut T, A) + 'static,
) -> (Store<T>, Dispatch<A>) {
    let store = store(initial);
    let reduce: Rc<dyn Fn(A)> = Rc::new(move |action| store.update(|s| reduce(s, action)));
    // Keep the reducer alive in a signal so `Dispatch` can be `Copy`.
    (store, Dispatch { reduce: signal(reduce) })
}

/// Sends actions to a [`reducer`]. `Copy`, so it drops into any event handler.
pub struct Dispatch<A: 'static> {
    reduce: Signal<Rc<dyn Fn(A)>>,
}
impl<A> Clone for Dispatch<A> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<A> Copy for Dispatch<A> {}

impl<A: 'static> Dispatch<A> {
    /// Sends `action` to the reducer, which updates the store.
    pub fn send(&self, action: A) {
        if let Some(reduce) = untrack(|| self.reduce.is_alive().then(|| self.reduce.with(Rc::clone))) {
            reduce(action)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripplet_reactive::{Root, effect};
    use std::cell::Cell;

    #[derive(Clone, Debug, Default, PartialEq)]
    struct State {
        name: String,
        count: u32,
    }

    #[test]
    fn select_notifies_only_when_its_slice_changes() {
        let runs = Rc::new(Cell::new(0));
        let (_root, s) = Root::new(|| {
            let s = store(State::default());
            let name = s.select(|s| s.name.clone());
            let runs = runs.clone();
            effect(move || {
                name.get();
                runs.set(runs.get() + 1);
            });
            s
        });
        assert_eq!(runs.get(), 1);
        s.update(|s| s.count += 1);
        assert_eq!(runs.get(), 1, "count changed, name didn't");
        s.update(|s| s.name = "Ada".into());
        assert_eq!(runs.get(), 2);
    }

    #[test]
    fn field_binds_both_ways() {
        let (_root, (s, name)) = Root::new(|| {
            let s = store(State { name: "a".into(), count: 0 });
            let name = s.field(|s| &mut s.name);
            (s, name)
        });
        assert_eq!(name.get(), "a");
        name.set("b".into());
        assert_eq!(s.with_untracked(|s| s.name.clone()), "b");
        s.update(|s| s.name = "c".into());
        assert_eq!(name.get(), "c");
    }

    #[test]
    fn reducer_dispatches_actions() {
        enum Action {
            Inc,
            Rename(&'static str),
        }
        let (_root, (s, dispatch)) = Root::new(|| {
            reducer(State::default(), |s, a| match a {
                Action::Inc => s.count += 1,
                Action::Rename(n) => s.name = n.into(),
            })
        });
        dispatch.send(Action::Inc);
        dispatch.send(Action::Inc);
        dispatch.send(Action::Rename("x"));
        assert_eq!(s.get(), State { name: "x".into(), count: 2 });
    }
}
