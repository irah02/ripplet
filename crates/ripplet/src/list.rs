//! Lists: keyed rows that keep their state ([`for_each`], like Solid's `<For>`
//! or React's `key`), and virtualized lists for 10k+ rows ([`virtual_list`]).

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, StyleRefinement, Styled,
    UniformList, Window, div, uniform_list,
};
use ripplet_reactive::{Memo, Signal, current_owner, derived, memo, untrack, with_owner};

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
///     let rows = for_each(move || todos.get(), |t| t.id, |todo: Memo<Todo>| todo_row(todo));
///     move |_, _| div().children(rows.render())
/// });
/// # }
/// ```
pub struct ForEach<T: 'static, K: 'static> {
    /// Distinguishes this list's rows from another list's with the same keys.
    list: gpui::SharedString,
    keys: Memo<Vec<K>>,
    index: Memo<Rc<HashMap<K, T>>>,
    render: Rc<dyn Fn(Memo<T>) -> Component>,
    row_style: Option<StyleRefinement>,
}

impl<T, K> Clone for ForEach<T, K> {
    fn clone(&self) -> Self {
        ForEach {
            list: self.list.clone(),
            keys: self.keys,
            index: self.index,
            render: self.render.clone(),
            row_style: self.row_style.clone(),
        }
    }
}

/// See [`ForEach`].
pub fn for_each<T, K>(
    items: impl Fn() -> Vec<T> + 'static,
    key: impl Fn(&T) -> K + 'static,
    render: impl Fn(Memo<T>) -> Component + 'static,
) -> ForEach<T, K>
where
    T: Clone + PartialEq + 'static,
    K: Clone + Eq + Hash + 'static,
{
    let snapshot = derived(move || {
        let items = items();
        let keys: Vec<K> = items.iter().map(&key).collect();
        let index: HashMap<K, T> = keys.iter().cloned().zip(items).collect();
        debug_assert!(index.len() == keys.len(), "for_each: duplicate keys in the list");
        Snapshot(keys, Rc::new(index))
    });
    thread_local!(static NEXT_LIST: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });
    let list = NEXT_LIST.with(|n| n.replace(n.get() + 1));
    ForEach {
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

impl<T, K> ForEach<T, K>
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
                    let item = memo(move |previous: Option<&T>| {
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
