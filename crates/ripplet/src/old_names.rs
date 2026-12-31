//! What some things were called before 3.0. They stay for all of 3.x.

use std::hash::Hash;

use gpui::{AnyElement, IntoElement, SharedString};
use ripplet_reactive::Memo;

use crate::task::{TaskCtx, TaskHandle, TaskSource};
use crate::{AppMenu, Component};

/// Renamed to [`RippletApp`](crate::RippletApp).
#[deprecated(since = "3.0.0", note = "renamed to `RippletApp`, as GPUI has an `App` too")]
pub type App = crate::RippletApp;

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

/// Renamed to [`spawn_ui`](crate::spawn_ui).
#[deprecated(since = "3.0.0", note = "renamed to `spawn_ui`")]
pub fn spawn_local<R: 'static>(future: impl Future<Output = R> + 'static) -> gpui::Task<R> {
    crate::spawn_ui(future)
}

/// Renamed to [`cancellable_task`](crate::cancellable_task).
#[deprecated(since = "3.0.0", note = "renamed to `cancellable_task`")]
pub fn task<T: Send + 'static>(work: impl FnOnce(TaskCtx) -> Option<T> + Send + 'static) -> TaskHandle<T> {
    crate::cancellable_task(work)
}

/// Renamed to [`latest_task`](crate::latest_task).
#[deprecated(since = "3.0.0", note = "renamed to `latest_task`")]
pub fn restartable<S, T, F>(source: impl TaskSource<S> + 'static, work: F) -> TaskHandle<T>
where
    S: Clone + PartialEq + Send + 'static,
    T: Send + 'static,
    F: Fn(S, TaskCtx) -> Option<T> + Send + Sync + 'static,
{
    crate::latest_task(source, work)
}

/// Renamed to [`add_plugin_view`](crate::add_plugin_view).
#[deprecated(since = "3.0.0", note = "renamed to `add_plugin_view`")]
pub fn contribute<E: IntoElement>(place: impl Into<SharedString>, view: impl Fn() -> E + 'static) {
    crate::add_plugin_view(place, view);
}

/// Renamed to [`plugin_views`](crate::plugin_views).
#[deprecated(since = "3.0.0", note = "renamed to `plugin_views`")]
pub fn slot(place: &str) -> Vec<AnyElement> {
    crate::plugin_views(place)
}
