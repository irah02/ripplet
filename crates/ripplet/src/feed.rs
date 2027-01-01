//! [`feed`]: a virtualized list whose rows may have any height (chat logs,
//! timelines, comment threads, logs with wrapped lines).
//!
//! It wraps GPUI's measured `list` element. Each render the item list is
//! diffed against the previous one by key and value, and only the changed
//! range is spliced into the list state, so rows that didn't change keep
//! their measured heights and the scroll position stays anchored to the item
//! under it, even when older items are prepended above.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::Hash;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    AnyElement, App, FollowMode, InteractiveElement, IntoElement, List, ListAlignment, ListOffset, ListState,
    ParentElement, Pixels, Styled, Window, div, list, px,
};
use ripplet_reactive::{Memo, Signal, current_owner, derived, signal, untrack, with_owner};

/// A virtualized list with rows of any height. Create it once in a
/// component's setup and call [`Feed::render`] in render; give the element a
/// height (`.flex_1()`, `.h_full()`).
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # #[derive(Clone, PartialEq)]
/// # struct Message {
/// #     id: u32,
/// # }
/// # fn bubble(_: &Message) -> Div {
/// #     div()
/// # }
/// # fn load_older() {}
/// # fn main() {
/// component(move || {
///     let messages = signal(Vec::<Message>::new());
///     let log = feed(move || messages.get(), |m| m.id, |m: &Message| bubble(m))
///         .align_bottom()
///         .follow_tail()
///         .on_reach_start(move || load_older());
///     move |_, _| div().size_full().child(log.render().size_full())
/// });
/// # }
/// ```
///
/// Rows are identified by key: a component inside a row keeps its state
/// while its item stays in the list, wherever the item moves.
pub struct Feed<T: 'static, K: 'static> {
    inner: Rc<Inner<T, K>>,
}

impl<T, K> Clone for Feed<T, K> {
    fn clone(&self) -> Self {
        Feed { inner: self.inner.clone() }
    }
}

struct Inner<T: 'static, K: 'static> {
    state: RefCell<ListState>,
    snapshot: Memo<Snapshot<T, K>>,
    /// What the list state currently describes.
    applied: RefCell<Snapshot<T, K>>,
    render_row: Rc<dyn Fn(&T) -> AnyElement>,
    on_reach_start: RefCell<Option<Rc<dyn Fn()>>>,
    /// Item count when `on_reach_start` last fired, so it fires once per page.
    fired_at: Cell<Option<usize>>,
    overdraw: Pixels,
    /// Changed when the list is scrolled from code: it has to be drawn again.
    scrolled: Signal<u32>,
}

struct Snapshot<T, K> {
    keys: Rc<Vec<K>>,
    items: Rc<Vec<T>>,
}

impl<T, K> Clone for Snapshot<T, K> {
    fn clone(&self) -> Self {
        Snapshot { keys: self.keys.clone(), items: self.items.clone() }
    }
}

impl<T: PartialEq, K: PartialEq> PartialEq for Snapshot<T, K> {
    fn eq(&self, other: &Self) -> bool {
        (Rc::ptr_eq(&self.items, &other.items) || self.items == other.items) && self.keys == other.keys
    }
}

/// How close to the first item (in items) counts as reaching the start. GPUI
/// reports the range from before the scroll, so this also absorbs that lag.
const NEAR_START: usize = 2;

/// See [`Feed`].
pub fn feed<T, K, E>(
    items: impl Fn() -> Vec<T> + 'static,
    key: impl Fn(&T) -> K + 'static,
    render_row: impl Fn(&T) -> E + 'static,
) -> Feed<T, K>
where
    T: PartialEq + 'static,
    K: Clone + Eq + Hash + 'static,
    E: IntoElement,
{
    let snapshot = derived(move || {
        let items = items();
        let keys: Vec<K> = items.iter().map(&key).collect();
        debug_assert!(
            keys.iter().collect::<std::collections::HashSet<_>>().len() == keys.len(),
            "feed: duplicate keys in the list"
        );
        Snapshot { keys: Rc::new(keys), items: Rc::new(items) }
    });
    let overdraw = px(400.);
    Feed {
        inner: Rc::new(Inner {
            state: RefCell::new(ListState::new(0, ListAlignment::Top, overdraw)),
            snapshot,
            applied: RefCell::new(Snapshot { keys: Rc::default(), items: Rc::default() }),
            render_row: Rc::new(move |item| render_row(item).into_any_element()),
            on_reach_start: RefCell::new(None),
            fired_at: Cell::new(None),
            overdraw,
            scrolled: signal(0),
        }),
    }
}

impl<T, K> Feed<T, K>
where
    T: PartialEq + 'static,
    K: Clone + Eq + Hash + 'static,
{
    /// Lays the list out from the bottom, like a chat log: when the items
    /// don't fill the viewport they sit at the bottom, and it opens scrolled
    /// to the end. Call during setup.
    pub fn align_bottom(self) -> Self {
        self.replace_state(ListAlignment::Bottom);
        self
    }

    /// Keeps the newest item in view as items are appended, while the user
    /// is at the end. Scrolling up pauses following; scrolling back to the
    /// end resumes it.
    pub fn follow_tail(self) -> Self {
        self.inner.state.borrow().set_follow_mode(FollowMode::Tail);
        self
    }

    /// Calls `load` when the user scrolls to within a couple of items of the
    /// start, e.g. to fetch older history. Fires once per list length, so it
    /// isn't called again until the items change.
    pub fn on_reach_start(self, load: impl Fn() + 'static) -> Self {
        *self.inner.on_reach_start.borrow_mut() = Some(Rc::new(load));
        self.install_scroll_handler();
        self
    }

    /// Scrolls so the end of the last item is visible.
    pub fn scroll_to_end(&self) {
        self.scroll(ListState::scroll_to_end);
    }

    /// Scrolls the item with `key` to the top of the viewport. Returns false
    /// if no item has that key.
    pub fn scroll_to_key(&self, key: &K) -> bool {
        self.sync();
        let Some(ix) = self.inner.applied.borrow().keys.iter().position(|k| k == key) else {
            return false;
        };
        self.scroll(|state| state.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(0.) }));
        true
    }

    /// Scrolls just enough to bring the item with `key` into view.
    pub fn reveal_key(&self, key: &K) -> bool {
        self.sync();
        let Some(ix) = self.inner.applied.borrow().keys.iter().position(|k| k == key) else {
            return false;
        };
        self.scroll(|state| state.scroll_to_reveal_item(ix));
        true
    }

    fn scroll(&self, to: impl FnOnce(&ListState)) {
        let place = |state: &ListState| {
            let top = state.logical_scroll_top();
            (top.item_ix, top.offset_in_item)
        };
        let moved = {
            let state = self.inner.state.borrow();
            let before = place(&state);
            to(&state);
            place(&state) != before
        };
        if moved && self.inner.scrolled.is_alive() {
            self.inner.scrolled.update(|n| *n = n.wrapping_add(1));
        }
    }

    /// Whether the view is scrolled to the end (`None` before the first layout).
    pub fn is_at_end(&self) -> Option<bool> {
        self.inner.state.borrow().is_scrolled_to_end()
    }

    /// Number of items (tracked).
    pub fn len(&self) -> usize {
        self.inner.snapshot.with(|s| s.keys.len())
    }

    /// `true` when the feed holds no items (tracked).
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The list element. Call in render; it re-renders when the items change.
    /// Give it a height, e.g. `.size_full()` or `.flex_1()`.
    pub fn render(&self) -> List {
        self.inner.snapshot.with(|_| ());
        self.inner.scrolled.get();
        self.sync();
        let owner = current_owner();
        let inner = self.inner.clone();
        let state = inner.state.borrow().clone();
        list(state, move |ix, _window: &mut Window, _cx: &mut App| {
            let (key, item_render) = {
                let applied = inner.applied.borrow();
                let Some(key) = applied.keys.get(ix) else { return div().into_any_element() };
                (crate::list::hash_key(key), (applied.items.clone(), ix))
            };
            let render_row = inner.render_row.clone();
            with_owner(owner, || {
                let (items, ix) = item_render;
                let row = crate::component::key_scope(|| untrack(|| render_row(&items[ix])));
                div().id(("ripplet-feed", key)).w_full().child(row).into_any_element()
            })
        })
        .w_full()
    }

    /// Brings the list state up to date with the items: splices the range
    /// that differs between the applied snapshot and the current one.
    fn sync(&self) {
        let next = self.inner.snapshot.with_untracked(Snapshot::clone);
        let mut applied = self.inner.applied.borrow_mut();
        if Rc::ptr_eq(&applied.items, &next.items) {
            return;
        }
        if let Some((old, new_len)) = changed_range(&applied, &next) {
            // The same items with other contents, such as an answer still being
            // written, keep the place within them.
            if old.len() == new_len && applied.keys[old.clone()] == next.keys[old.clone()] {
                self.inner.state.borrow().remeasure_items(old);
            } else {
                let state = self.inner.state.borrow();
                let top = state.logical_scroll_top();
                state.splice(old.clone(), new_len);
                // Everything between two changes is replaced, and the place
                // with it. The item there, or the next that is left, keeps it.
                if old.contains(&top.item_ix) && !state.is_following_tail() {
                    let new = old.start..old.start + new_len;
                    let places: HashMap<&K, usize> = new.clone().map(|i| (&next.keys[i], i)).collect();
                    let left = applied.keys[top.item_ix..old.end]
                        .iter()
                        .enumerate()
                        .find_map(|(n, key)| places.get(key).map(|&i| (n, i)));
                    state.scroll_to(match left {
                        Some((0, i)) => ListOffset { item_ix: i, offset_in_item: top.offset_in_item },
                        Some((_, i)) => ListOffset { item_ix: i, offset_in_item: px(0.) },
                        None => ListOffset { item_ix: new.end, offset_in_item: px(0.) },
                    });
                }
            }
        }
        if applied.keys.len() != next.keys.len() {
            // A new page arrived: allow `on_reach_start` to fire again.
            self.inner.fired_at.set(None);
        }
        *applied = next;
    }

    fn replace_state(&self, alignment: ListAlignment) {
        let count = self.inner.applied.borrow().keys.len();
        let follow = self.inner.state.borrow().is_following_tail();
        let state = ListState::new(count, alignment, self.inner.overdraw);
        if follow {
            state.set_follow_mode(FollowMode::Tail);
        }
        *self.inner.state.borrow_mut() = state;
        if self.inner.on_reach_start.borrow().is_some() {
            self.install_scroll_handler();
        }
    }

    fn install_scroll_handler(&self) {
        let inner = Rc::downgrade(&self.inner);
        self.inner.state.borrow().set_scroll_handler(move |event, _window, _cx| {
            let Some(inner) = inner.upgrade() else { return };
            if event.visible_range.start > NEAR_START || !event.is_scrolled {
                return;
            }
            let count = inner.applied.borrow().keys.len();
            if inner.fired_at.get() == Some(count) {
                return;
            }
            inner.fired_at.set(Some(count));
            let load = inner.on_reach_start.borrow().clone();
            if let Some(load) = load {
                // GPUI is still busy with the list here: `load` may scroll it.
                crate::scheduler::with_app_later(move |_| load());
            }
        });
    }
}

/// The smallest range of `old` that, replaced by `new_len` items, turns
/// `old` into `new` (by key and value). `None` if they're equal.
fn changed_range<T: PartialEq, K: PartialEq>(
    old: &Snapshot<T, K>,
    new: &Snapshot<T, K>,
) -> Option<(Range<usize>, usize)> {
    let same = |i: usize, j: usize| old.keys[i] == new.keys[j] && old.items[i] == new.items[j];
    let (n, m) = (old.keys.len(), new.keys.len());
    let mut prefix = 0;
    while prefix < n && prefix < m && same(prefix, prefix) {
        prefix += 1;
    }
    if prefix == n && prefix == m {
        return None;
    }
    let mut suffix = 0;
    while suffix < n - prefix && suffix < m - prefix && same(n - 1 - suffix, m - 1 - suffix) {
        suffix += 1;
    }
    Some((prefix..n - suffix, m - prefix - suffix))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(v: &[(u32, &'static str)]) -> Snapshot<&'static str, u32> {
        Snapshot {
            keys: Rc::new(v.iter().map(|x| x.0).collect()),
            items: Rc::new(v.iter().map(|x| x.1).collect()),
        }
    }

    #[test]
    fn diffs_to_the_minimal_splice() {
        let base = snap(&[(1, "a"), (2, "b"), (3, "c")]);
        assert_eq!(changed_range(&base, &base.clone()), None);
        // Append.
        assert_eq!(changed_range(&base, &snap(&[(1, "a"), (2, "b"), (3, "c"), (4, "d")])), Some((3..3, 1)));
        // Prepend older items.
        assert_eq!(changed_range(&base, &snap(&[(0, "z"), (1, "a"), (2, "b"), (3, "c")])), Some((0..0, 1)));
        // Edit in place.
        assert_eq!(changed_range(&base, &snap(&[(1, "a"), (2, "B"), (3, "c")])), Some((1..2, 1)));
        // Remove.
        assert_eq!(changed_range(&base, &snap(&[(1, "a"), (3, "c")])), Some((1..2, 0)));
        // Clear and fill.
        assert_eq!(changed_range(&base, &snap(&[])), Some((0..3, 0)));
        assert_eq!(changed_range(&snap(&[]), &base), Some((0..0, 3)));
    }
}
