//! Tree views: an expandable hierarchy (files, layers, outlines) with
//! selection and keyboard navigation.
//!
//! ```no_run
//! # use std::collections::HashSet;
//! # use std::path::PathBuf;
//! # use ripplet::prelude::*;
//! # fn folder_items() -> Vec<TreeItem<PathBuf>> {
//! #     Vec::new()
//! # }
//! # fn open(_: PathBuf) {}
//! # fn main() {
//! let selected = signal(None::<PathBuf>);
//! let expanded = signal(HashSet::new());
//! tree_view("files", move || folder_items(), selected, expanded)
//!     .on_activate(|path| open(path));
//! # }
//! ```
//!
//! The items closure is called when it's rendered and re-runs when the
//! signals it reads change, so a tree can load children lazily: watch
//! `expanded` and add a folder's children when it opens (mark unloaded
//! folders [`TreeItem::expandable`] so they show an arrow).
//!
//! Only visible rows are built ([`virtual_list`](crate::virtual_list)), so
//! trees with many thousands of rows stay fast. Keys: Up/Down move,
//! Right opens a folder or moves to its first child, Left closes one or
//! moves to the parent, Home/End jump, Enter activates.

use std::collections::HashSet;
use std::hash::Hash;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use ripplet_reactive::{Signal, derived, untrack};

use crate::component::component;
use crate::focus::focus_ring;
use crate::icons::{Icon, icon};
use crate::ui::use_theme;

/// One node of a [`tree_view`].
#[derive(Clone, Debug, PartialEq)]
pub struct TreeItem<K> {
    /// Identifies the item in `selected` and `expanded`; unique in the tree.
    pub key: K,
    /// The text shown.
    pub label: SharedString,
    /// An icon before the label.
    pub icon: Option<Icon>,
    /// Child items, shown when the item is expanded.
    pub children: Vec<TreeItem<K>>,
    /// Show an expand arrow even without children (they load on expand).
    pub expandable: bool,
}

impl<K> TreeItem<K> {
    /// An item with `key` and `label` and no children.
    pub fn new(key: K, label: impl Into<SharedString>) -> Self {
        TreeItem { key, label: label.into(), icon: None, children: Vec::new(), expandable: false }
    }
    /// Shows `icon` before the label.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Sets the item's children.
    pub fn children(mut self, children: impl IntoIterator<Item = TreeItem<K>>) -> Self {
        self.children = children.into_iter().collect();
        self
    }
    /// Shows an expand arrow before the children are loaded.
    pub fn expandable(mut self) -> Self {
        self.expandable = true;
        self
    }
}

/// A visible row: the item flattened with its depth.
#[derive(Clone, Debug, PartialEq)]
struct Row<K> {
    key: K,
    label: SharedString,
    icon: Option<Icon>,
    depth: usize,
    parent: Option<usize>,
    has_children: bool,
    open: bool,
}

fn flatten<K: Clone + Eq + Hash>(items: &[TreeItem<K>], expanded: &HashSet<K>) -> Vec<Row<K>> {
    fn walk<K: Clone + Eq + Hash>(
        items: &[TreeItem<K>],
        expanded: &HashSet<K>,
        depth: usize,
        parent: Option<usize>,
        out: &mut Vec<Row<K>>,
    ) {
        for item in items {
            let has_children = item.expandable || !item.children.is_empty();
            let open = has_children && expanded.contains(&item.key);
            let at = out.len();
            out.push(Row {
                key: item.key.clone(),
                label: item.label.clone(),
                icon: item.icon,
                depth,
                parent,
                has_children,
                open,
            });
            if open {
                walk(&item.children, expanded, depth + 1, Some(at), out);
            }
        }
    }
    let mut out = Vec::new();
    walk(items, expanded, 0, None, &mut out);
    out
}

/// The row of `key`, or of the closest folder that hides it.
fn row_of<K: Clone + Eq + Hash>(rows: &[Row<K>], items: &[TreeItem<K>], key: &K) -> Option<usize> {
    fn path<'a, K: Eq>(items: &'a [TreeItem<K>], key: &K, out: &mut Vec<&'a K>) -> bool {
        items.iter().any(|item| {
            out.push(&item.key);
            let found = item.key == *key || path(&item.children, key, out);
            if !found {
                out.pop();
            }
            found
        })
    }
    if let Some(i) = rows.iter().position(|r| r.key == *key) {
        return Some(i);
    }
    let mut above = Vec::new();
    path(items, key, &mut above);
    above.into_iter().rev().find_map(|k| rows.iter().position(|r| r.key == *k))
}

/// Builder returned by [`tree_view`].
pub struct TreeView<K: Clone + Eq + Hash + 'static> {
    id: SharedString,
    items: Rc<dyn Fn() -> Vec<TreeItem<K>>>,
    selected: Signal<Option<K>>,
    expanded: Signal<HashSet<K>>,
    on_activate: Option<Rc<dyn Fn(K)>>,
}

/// An expandable tree selecting into `selected`; `expanded` holds the
/// open nodes' keys.
///
/// Rows have debug selectors `<id>-row-<n>` and arrows `<id>-toggle-<n>`,
/// counting visible rows from 0.
pub fn tree_view<K: Clone + Eq + Hash + 'static>(
    id: impl Into<SharedString>,
    items: impl Fn() -> Vec<TreeItem<K>> + 'static,
    selected: Signal<Option<K>>,
    expanded: Signal<HashSet<K>>,
) -> TreeView<K> {
    TreeView { id: id.into(), items: Rc::new(items), selected, expanded, on_activate: None }
}

impl<K: Clone + Eq + Hash + 'static> TreeView<K> {
    /// Called on double-click or Enter.
    pub fn on_activate(mut self, f: impl Fn(K) + 'static) -> Self {
        self.on_activate = Some(Rc::new(f));
        self
    }
}

fn toggle<K: Clone + Eq + Hash + 'static>(expanded: Signal<HashSet<K>>, key: &K, open: bool) {
    let is_open = expanded.with_untracked(|e| e.contains(key));
    if is_open != open {
        expanded.update(|e| {
            if open {
                e.insert(key.clone());
            } else {
                e.remove(key);
            }
        });
    }
}

impl<K: Clone + Eq + Hash + 'static> IntoElement for TreeView<K> {
    type Element = <crate::component::Component as IntoElement>::Element;

    fn into_element(self) -> Self::Element {
        let TreeView { id, items, selected, expanded, on_activate } = self;
        let key = id.clone();
        component(move || {
            let items = items.clone();
            let all_items = items.clone();
            let rows = derived(move || {
                let items = items();
                expanded.with(|e| flatten(&items, e))
            });
            let on_activate = on_activate.clone();
            let id = id.clone();
            // Scrolls the selection into view when it changes (by keys, or
            // from outside), not on every render.
            let scroll = gpui::UniformListScrollHandle::new();
            let shown = std::cell::RefCell::new(None::<K>);
            move |_, _| {
                let t = use_theme();
                let current = selected.get();
                if current.is_none() {
                    *shown.borrow_mut() = None;
                }
                if *shown.borrow() != current
                    && let Some(i) =
                        current.as_ref().and_then(|k| rows.with(|r| r.iter().position(|r| &r.key == k)))
                {
                    scroll.scroll_to_item(i, gpui::ScrollStrategy::Center);
                    *shown.borrow_mut() = current.clone();
                }
                let on_activate = on_activate.clone();
                let on_key = on_activate.clone();
                let items = all_items.clone();
                let row_h = t.scaled(26.);
                let list_id = SharedString::from(format!("{id}-list"));
                let rid = id.clone();
                let list = crate::list::virtual_list(list_id, rows, move |i, row: &Row<K>| {
                    let on = current.as_ref() == Some(&row.key);
                    let (k1, k2) = (row.key.clone(), row.key.clone());
                    let (open, has_children) = (row.open, row.has_children);
                    let activate = on_activate.clone();
                    let arrow = div()
                        .id(("tree-toggle", i))
                        .debug_selector({
                            let s = format!("{rid}-toggle-{i}");
                            move || s.clone()
                        })
                        .size(px(16.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(t.muted)
                        .when(has_children, |d| {
                            d.cursor_pointer()
                                .child(
                                    icon(if open { Icon::ChevronDown } else { Icon::ChevronRight })
                                        .size(px(12.)),
                                )
                                .on_mouse_down(MouseButton::Left, move |_, _, cx: &mut App| {
                                    toggle(expanded, &k1, !open);
                                    cx.stop_propagation();
                                })
                        });
                    div()
                        .id(("tree-row", i))
                        .debug_selector({
                            let s = format!("{rid}-row-{i}");
                            move || s.clone()
                        })
                        .role(Role::TreeItem)
                        .aria_label(row.label.clone())
                        .aria_level(row.depth + 1)
                        .when(has_children, |d| d.aria_expanded(open))
                        .aria_selected(on)
                        .when(on, |d| d.aria_active_descendant())
                        .h(row_h)
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_1()
                        .pl(px(4. + 16. * row.depth as f32))
                        .pr_2()
                        .rounded(t.corner(4.))
                        .cursor_pointer()
                        .when(on, |d| d.bg(t.accent.opacity(0.22)))
                        .when(!on, |d| d.hover(move |s| s.bg(t.border.opacity(0.6))))
                        .on_mouse_down(MouseButton::Left, move |e, _, _| {
                            selected.set(Some(k2.clone()));
                            if e.click_count >= 2 {
                                if let Some(f) = &activate {
                                    f(k2.clone());
                                } else if has_children {
                                    toggle(expanded, &k2, !open);
                                }
                            }
                        })
                        .child(arrow)
                        .children(row.icon.map(|ic| div().text_color(t.muted).child(icon(ic).size(px(14.)))))
                        .child(div().flex_1().min_w_0().truncate().child(row.label.clone()))
                });
                let sel = id.to_string();
                div()
                    .id(gpui::ElementId::Name(id.clone()))
                    .debug_selector(move || sel.clone())
                    .role(Role::Tree)
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(move |s| focus_ring(s, &t))
                    .relative()
                    .size_full()
                    .text_size(t.scaled(14.))
                    .text_color(t.text)
                    .on_key_down(move |e: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                        let all = untrack(|| rows.get());
                        if all.is_empty() {
                            return;
                        }
                        let at = untrack(|| selected.get().and_then(|k| row_of(&all, &items(), &k)));
                        let pick = |i: usize| selected.set(Some(all[i].key.clone()));
                        match (e.keystroke.key.as_str(), at) {
                            ("down", None) | ("home", _) => pick(0),
                            ("up", None) | ("end", _) => pick(all.len() - 1),
                            ("down", Some(i)) => pick((i + 1).min(all.len() - 1)),
                            ("up", Some(i)) => pick(i.saturating_sub(1)),
                            ("right", Some(i)) => {
                                let r = &all[i];
                                if r.has_children && !r.open {
                                    toggle(expanded, &r.key, true);
                                } else if all.get(i + 1).is_some_and(|next| next.parent == Some(i)) {
                                    pick(i + 1);
                                }
                            }
                            ("left", Some(i)) => {
                                let r = &all[i];
                                if r.open {
                                    toggle(expanded, &r.key, false);
                                } else if let Some(p) = r.parent {
                                    pick(p);
                                }
                            }
                            ("enter", Some(i))
                                if untrack(|| selected.get()).as_ref() == Some(&all[i].key) =>
                            {
                                let r = &all[i];
                                match &on_key {
                                    Some(f) => f(r.key.clone()),
                                    None if r.has_children => toggle(expanded, &r.key, !r.open),
                                    None => {}
                                }
                            }
                            _ => return,
                        }
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .child(list.track_scroll(&scroll).size_full())
                    .child(crate::scrollbar(format!("{id}-scrollbar"), &scroll))
            }
        })
        .key(SharedString::from(format!("tree-{key}")))
        .into_element()
    }
}
