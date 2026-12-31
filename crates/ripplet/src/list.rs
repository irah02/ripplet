//! Lists: keyed rows that keep their state ([`keyed`], like Solid's `<For>`
//! or React's `key`), and virtualized lists for 10k+ rows: [`virtual_list`]
//! when rows share one height, [`variable_list`] when they don't.

use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, List, ListAlignment, ListOffset, ListState,
    ParentElement, StyleRefinement, Styled, UniformList, Window, div, list, px, uniform_list,
};
use ripplet_reactive::{Memo, Signal, current_owner, derived, derived_with_previous, untrack, with_owner};

use crate::component::Component;

/// A keyed list, created once in a component's setup.
///
/// Each item gets its own child component, created the first time its key
/// appears and kept (with all its signals, focus and scroll state) while the
/// key stays in the list, even when items are reordered. The row receives a
/// `Memo<T>` that updates when *that* item changes, so editing one row re-renders
/// only that row.
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # #[derive(Clone, PartialEq)]
/// # struct Todo {
/// #     id: u32,
/// # }
/// # fn todo_row(_: Memo<Todo>) -> Component {
/// #     component(|| move |_, _| div())
/// # }
/// # fn main() {
/// # let todo = Todo { id: 0 };
/// component(move || {
///     let todos = signal(vec![todo]);
///     let rows = keyed(move || todos.get(), |t| t.id, |todo: Memo<Todo>| todo_row(todo));
///     move |_, _| div().children(rows.render())
/// });
/// # }
/// ```
pub struct Keyed<T: 'static, K: 'static> {
    /// Distinguishes this list's rows from another list's with the same keys.
    list: gpui::SharedString,
    keys: Memo<Vec<K>>,
    index: Memo<Rc<HashMap<K, T>>>,
    render: Rc<dyn Fn(Memo<T>) -> Component>,
    row_style: Option<StyleRefinement>,
}

impl<T, K> Clone for Keyed<T, K> {
    fn clone(&self) -> Self {
        Keyed {
            list: self.list.clone(),
            keys: self.keys,
            index: self.index,
            render: self.render.clone(),
            row_style: self.row_style.clone(),
        }
    }
}

/// See [`Keyed`].
pub fn keyed<T, K>(
    items: impl Fn() -> Vec<T> + 'static,
    key: impl Fn(&T) -> K + 'static,
    render: impl Fn(Memo<T>) -> Component + 'static,
) -> Keyed<T, K>
where
    T: Clone + PartialEq + 'static,
    K: Clone + Eq + Hash + 'static,
{
    let snapshot = derived(move || {
        let items = items();
        let keys: Vec<K> = items.iter().map(&key).collect();
        let index: HashMap<K, T> = keys.iter().cloned().zip(items).collect();
        debug_assert!(index.len() == keys.len(), "keyed: duplicate keys in the list");
        Snapshot(keys, Rc::new(index))
    });
    thread_local!(static NEXT_LIST: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });
    let list = NEXT_LIST.with(|n| n.replace(n.get() + 1));
    Keyed {
        list: format!("ripplet-for-{list}").into(),
        keys: derived(move || snapshot.with(|s| s.0.clone())),
        index: derived(move || snapshot.with(|s| s.1.clone())),
        render: Rc::new(render),
        row_style: None,
    }
}

/// Compared by keys and values, so unchanged lists don't notify.
struct Snapshot<K, T>(Vec<K>, Rc<HashMap<K, T>>);
impl<K: PartialEq + Eq + Hash, T: PartialEq> PartialEq for Snapshot<K, T> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0 && *self.1 == *other.1
    }
}

impl<T, K> Keyed<T, K>
where
    T: Clone + PartialEq + 'static,
    K: Clone + Eq + Hash + 'static,
{
    /// Caches every row with this layout style (it needs a definite size,
    /// e.g. `w_full` plus a fixed height). GPUI then skips rows that didn't
    /// change when the list or one row re-renders: editing one row of 1,000
    /// renders that row alone. Without it, sibling rows re-render (cheaply)
    /// whenever the list's parent does; see the cost model in the docs.
    pub fn cached_rows(mut self, style: StyleRefinement) -> Self {
        self.row_style = Some(style);
        self
    }

    /// The row components, in list order. Call in render; tracks the key list
    /// only, so a change inside one item doesn't re-render the parent.
    pub fn render(&self) -> Vec<Component> {
        let keys = self.keys.get();
        keys.into_iter()
            .map(|k| {
                let id = ElementId::NamedInteger(self.list.clone(), hash_key(&k));
                let (index, render) = (self.index, self.render.clone());
                let row = Component::build(std::panic::Location::caller(), move |_, _| {
                    // The item's latest value; keeps the last one while it's being removed.
                    let item = derived_with_previous(move |previous: Option<&T>| {
                        index
                            .with(|m| m.get(&k).cloned())
                            .or_else(|| previous.cloned())
                            .expect("for_each: item vanished before its first render")
                    });
                    // Re-describing the row each render is cheap: its setup ran once.
                    move |_: &mut Window, _: &mut App| untrack(|| render(item))
                })
                .key(id);
                match &self.row_style {
                    Some(style) => row.cached(style.clone()),
                    None => row,
                }
            })
            .collect()
    }

    /// Number of items (tracked).
    pub fn len(&self) -> usize {
        self.keys.with(Vec::len)
    }

    /// `true` when the list has no items.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub(crate) fn hash_key(k: &impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    k.hash(&mut h);
    h.finish()
}

/// Something a [`virtual_list`] can read rows from.
pub trait ListSource<T>: Copy + 'static {
    /// Subscribes the current render to changes.
    fn track(&self);
    /// Reads the rows without subscribing.
    fn with_rows<R>(&self, f: impl FnOnce(&[T]) -> R) -> R;
}

impl<T: 'static> ListSource<T> for Signal<Vec<T>> {
    fn track(&self) {
        Signal::track(self)
    }
    fn with_rows<R>(&self, f: impl FnOnce(&[T]) -> R) -> R {
        untrack(|| self.with(|v| f(v)))
    }
}

impl<T: PartialEq + 'static> ListSource<T> for Memo<Vec<T>> {
    fn track(&self) {
        self.with(|_| ())
    }
    fn with_rows<R>(&self, f: impl FnOnce(&[T]) -> R) -> R {
        self.with_untracked(|v| f(v))
    }
}

/// A virtualized, scrollable list: only the visible rows are built, so it
/// handles hundreds of thousands of rows. Rows must all have the same height
/// (GPUI measures the first one); each row spans the list's width. Call in
/// render; give it a height (e.g. `.h_full()` or `.flex_1()`).
///
/// Rows see the context of the component that rendered the list, and may
/// contain components. Row identity is the row's index: a component in row
/// 3 keeps its state while row 3 exists, whatever item is shown there. For
/// state that follows an item, keep it in the item or in a store.
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # fn main() {
/// # let lines = signal(vec![String::new()]);
/// virtual_list("log", lines, |i, line: &String| div().h_6().child(format!("{i}: {line}")))
///     .h_full();
/// # }
/// ```
pub fn virtual_list<T, E>(
    id: impl Into<ElementId>,
    rows: impl ListSource<T>,
    render_row: impl Fn(usize, &T) -> E + 'static,
) -> UniformList
where
    T: 'static,
    E: IntoElement,
{
    rows.track();
    let count = rows.with_rows(<[T]>::len);
    // Rows are built during layout, after this render returned: build them
    // as if inside it (same context and owner), each row under its own
    // element id so components in different rows don't share an instance.
    let owner = current_owner();
    uniform_list(id, count, move |range, _window, _cx| {
        with_owner(owner, || {
            rows.with_rows(|all| {
                let end = range.end.min(all.len());
                (range.start.min(end)..end)
                    .map(|i| {
                        let row = crate::component::key_scope(|| render_row(i, &all[i]).into_any_element());
                        div().id(("ripplet-row", i)).w_full().child(row).into_any_element()
                    })
                    .collect::<Vec<AnyElement>>()
            })
        })
    })
    .w_full()
}

/// The state of a [`variable_list`]: the rows' measured heights and the
/// scroll position. Create it once, in a component's setup, and pass it to
/// the list each render.
///
/// It is a cheap handle (clones share the same state).
#[derive(Clone)]
pub struct ListHandle {
    state: ListState,
    /// The row count the state was last told about.
    count: Rc<Cell<usize>>,
    /// A row to reveal once the list knows it has that many rows.
    pending_reveal: Rc<Cell<Option<usize>>>,
}

impl ListHandle {
    /// An empty list's state, scrolled to the top.
    pub fn new() -> Self {
        ListHandle {
            state: ListState::new(0, ListAlignment::Top, px(200.)),
            count: Rc::new(Cell::new(0)),
            pending_reveal: Rc::new(Cell::new(None)),
        }
    }

    /// Scrolls to show row `index`: just enough if it has been drawn (its
    /// height is known), otherwise to put it at the top of the list. The
    /// list moves the next time it's drawn, so call it from an event handler
    /// or before the list's view re-renders. Called before the list has
    /// that many rows (say, in the render that first builds it), it waits
    /// until it does.
    pub fn scroll_to_reveal(&self, index: usize) {
        if index >= self.count.get() {
            // GPUI would clamp it to the end, and rows inserted later would
            // push the anchor past them.
            self.pending_reveal.set(Some(index));
            return;
        }
        self.pending_reveal.set(None);
        if self.state.bounds_for_item(index).is_some() {
            self.state.scroll_to_reveal_item(index);
        } else {
            // GPUI places unmeasured rows by the heights it knows, which
            // lands short of far rows: go to the row itself.
            self.state.scroll_to(ListOffset { item_ix: index, offset_in_item: px(0.) });
        }
    }

    /// Forgets every row's measured height, for when rows changed size
    /// without the row count changing (say, a text size setting changed).
    /// Rows in view are measured again as they're drawn.
    pub fn remeasure(&self) {
        let count = self.count.get();
        self.state.splice(0..count, count);
    }

    /// The underlying GPUI list state, for anything this handle doesn't cover.
    pub fn state(&self) -> &ListState {
        &self.state
    }
}

impl Default for ListHandle {
    fn default() -> Self {
        Self::new()
    }
}

/// A virtualized, scrollable list whose rows can each have their own height.
/// Only the rows in view are built and measured, so it handles very long
/// lists of mixed content (chat messages, page thumbnails of mixed sizes,
/// search results with previews). Call in render, with a [`ListHandle`]
/// created in setup; give it a height (e.g. `.h_full()` or `.flex_1()`).
///
/// When rows are added or removed at the end, the heights already measured
/// are kept; any other change in the row count is treated as an edit at the
/// end too, so rows whose size changed are re-measured when drawn. Call
/// [`ListHandle::remeasure`] when rows change height in place.
///
/// Rows see the context of the component that rendered the list, and may
/// contain components; as in [`virtual_list`], a row's identity is its index.
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # fn main() {
/// component(|| {
///     let messages = signal(vec![String::from("Hi!"), String::from("A longer message\nover two lines")]);
///     let handle = ListHandle::new();
///     move |_, _| {
///         variable_list(messages, &handle, |_, text: &String| div().p_2().child(text.clone())).h_full()
///     }
/// });
/// # }
/// ```
pub fn variable_list<T, E>(
    rows: impl ListSource<T>,
    handle: &ListHandle,
    render_row: impl Fn(usize, &T) -> E + 'static,
) -> List
where
    T: 'static,
    E: IntoElement,
{
    rows.track();
    let count = rows.with_rows(<[T]>::len);
    let old = handle.count.replace(count);
    if count > old {
        handle.state.splice(old..old, count - old);
    } else if count < old {
        handle.state.splice(count..old, 0);
    }
    if let Some(index) = handle.pending_reveal.get()
        && index < count
    {
        handle.scroll_to_reveal(index);
    }
    let owner = current_owner();
    list(handle.state.clone(), move |i, _window, _cx| {
        with_owner(owner, || {
            rows.with_rows(|all| match all.get(i) {
                Some(row) => {
                    let row = crate::component::key_scope(|| render_row(i, row).into_any_element());
                    div().id(("ripplet-vrow", i)).w_full().child(row).into_any_element()
                }
                None => div().into_any_element(),
            })
        })
    })
    .w_full()
}
