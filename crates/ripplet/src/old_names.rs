//! What some things were called before 3.0. They stay for all of 3.x.

use std::hash::Hash;

use ripplet_reactive::Memo;

use crate::{AppMenu, Component};

/// Renamed to [`Keyed`](crate::Keyed).
#[deprecated(since = "3.0.0", note = "renamed to `Keyed`")]
pub type ForEach<T, K> = crate::Keyed<T, K>;

/// Renamed to [`FitPane`](crate::FitPane).
#[deprecated(since = "3.0.0", note = "renamed to `FitPane`")]
pub type SharedPane = crate::FitPane;

/// Renamed to [`PaneSpace`](crate::PaneSpace).
#[deprecated(since = "3.0.0", note = "renamed to `PaneSpace`")]
pub type SharedSpace = crate::PaneSpace;

/// Renamed to [`keyed`](crate::keyed).
#[deprecated(since = "3.0.0", note = "renamed to `keyed`")]
pub fn for_each<T, K>(
    items: impl Fn() -> Vec<T> + 'static,
    key: impl Fn(&T) -> K + 'static,
    render: impl Fn(Memo<T>) -> Component + 'static,
) -> crate::Keyed<T, K>
where
    T: Clone + PartialEq + 'static,
    K: Clone + Eq + Hash + 'static,
{
    crate::keyed(items, key, render)
}

/// Renamed to [`fit_panes`](crate::fit_panes).
#[deprecated(since = "3.0.0", note = "renamed to `fit_panes`")]
pub fn share_space(room: impl Fn() -> f32 + 'static, panes: Vec<crate::FitPane>) -> crate::PaneSpace {
    crate::fit_panes(room, panes)
}

/// Renamed to [`app_menus_once`](crate::app_menus_once).
#[deprecated(since = "3.0.0", note = "renamed to `app_menus_once`; `app_menus` follows signals")]
pub fn set_app_menus(cx: &mut gpui::App, menus: Vec<AppMenu>) {
    crate::app_menus_once(cx, menus);
}
