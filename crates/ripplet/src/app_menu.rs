//! Application menus: [`set_app_menus`] and [`menu_bar`].
//!
//! On macOS the menus become the native menu bar. Linux and Windows have no
//! native application menu bar, so render [`menu_bar`] at the top of the
//! window: it draws the same menus there, and nothing on macOS.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # #[derive(Clone, Copy)]
//! # struct State;
//! # impl State {
//! #     fn new_chat(&self) {}
//! # }
//! # fn body() -> Div {
//! #     div()
//! # }
//! # fn main() {
//! # let state = State;
//! component_with(move |_, cx| {
//!     set_app_menus(cx, vec![
//!         AppMenu::new("File", vec![
//!             MenuItem::new("New chat", move || state.new_chat()).hint("Ctrl+N"),
//!             MenuItem::separator(),
//!             MenuItem::with_app("Quit", |_, cx| cx.quit()),
//!         ]),
//!     ]);
//!     move |_, _| div().flex_col().child(menu_bar()).child(body())
//! });
//! # }
//! ```

use std::cell::RefCell;

use gpui::{
    InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, div,
};
use ripplet_reactive::{Root, Signal, current_owner, signal, with_owner};

use crate::component::{Component, component};
use crate::menu::{Action, MenuItem, menu};
use crate::ui::use_theme;

/// One top-level menu ("File", "Edit", …).
#[derive(Clone)]
pub struct AppMenu {
    name: SharedString,
    items: Vec<MenuItem>,
}

impl AppMenu {
    /// A menu titled `name` with `items`, in order.
    pub fn new(name: impl Into<SharedString>, items: Vec<MenuItem>) -> Self {
        AppMenu { name: name.into(), items }
    }
}

/// Runs registered menu item `id`. One action type for every item: GPUI
/// menus take actions, Ripplet menu items hold closures.
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = ripplet, no_json)]
pub(crate) struct RunMenuItem {
    id: usize,
}

struct Registry {
    menus: Vec<AppMenu>,
    actions: Vec<Action>,
    /// Bumped on every `set_app_menus`, so `menu_bar` re-renders.
    revision: Signal<u64>,
}

thread_local! {
    static REGISTRY: RefCell<Option<Registry>> = const { RefCell::new(None) };
}

fn with_registry<R>(f: impl FnOnce(&mut Registry) -> R) -> R {
    REGISTRY.with(|r| {
        let mut r = r.borrow_mut();
        let registry = r.get_or_insert_with(|| Registry {
            menus: Vec::new(),
            actions: Vec::new(),
            revision: app_signal(),
        });
        // The runtime can be reset under us (tests do between cases).
        if !registry.revision.is_alive() {
            registry.revision = app_signal();
        }
        f(registry)
    })
}

/// A signal for app-lifetime state: its scope is never disposed.
fn app_signal() -> Signal<u64> {
    let (root, revision) = Root::new(|| signal(0u64));
    std::mem::forget(root);
    revision
}

/// `items` for the native menu bar; what they run goes to `actions`.
fn native_items(items: &[MenuItem], actions: &mut Vec<Action>) -> Vec<gpui::MenuItem> {
    let native = |item: &MenuItem| {
        if item.is_submenu() {
            let menu = gpui::Menu::new(item.label.clone())
                .items(native_items(&item.children, actions))
                .disabled(item.disabled);
            return gpui::MenuItem::submenu(menu);
        }
        let Some(action) = item.action.clone() else { return gpui::MenuItem::separator() };
        let id = actions.len();
        actions.push(action);
        gpui::MenuItem::Action {
            name: item.label.clone(),
            action: Box::new(RunMenuItem { id }),
            os_action: None,
            checked: false,
            disabled: item.disabled,
        }
    };
    items.iter().map(native).collect()
}

/// Sets the application's menus, replacing any set before. Call it again
/// whenever items should change (labels, `disabled`): the native menu bar
/// doesn't track signals by itself.
///
/// On macOS an app with [`quit_on_close(false)`](crate::App::quit_on_close)
/// keeps its menus when its last window is closed. Items work there too, but
/// signals made in that window are gone: use only state made outside it.
pub fn set_app_menus(cx: &mut gpui::App, menus: Vec<AppMenu>) {
    let (native, revision) = with_registry(|r| {
        r.actions.clear();
        let native: Vec<gpui::Menu> = menus
            .iter()
            .map(|m| gpui::Menu::new(m.name.clone()).items(native_items(&m.items, &mut r.actions)))
            .collect();
        r.menus = menus;
        (native, r.revision)
    });
    // Outside the registry's borrow: this may run effects that read the menus.
    revision.update(|n| *n += 1);
    cx.set_menus(native);
}

/// What people see of a menu: its name and each item's label, hint,
/// disabled and danger state.
type MenuShape = (SharedString, Vec<ItemShape>);

#[derive(PartialEq)]
struct ItemShape {
    label: SharedString,
    hint: Option<SharedString>,
    disabled: bool,
    danger: bool,
    children: Vec<ItemShape>,
}

fn shapes(items: &[MenuItem]) -> Vec<ItemShape> {
    items
        .iter()
        .map(|i| ItemShape {
            label: i.label.clone(),
            hint: i.hint.clone(),
            disabled: i.disabled,
            danger: i.danger,
            children: shapes(&i.children),
        })
        .collect()
}

/// Keeps the application's menus up to date: `build` runs now and again
/// whenever a signal it read changes, such as a command's
/// [`enabled_when`](crate::Command::enabled_when) condition or a command
/// appearing. Menus are only replaced when something visible changed.
/// Lives as long as the current component or scope.
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # fn setup(cx: &mut ripplet::gpui::App) {
/// app_menus(cx, || vec![AppMenu::new("Edit", vec![command::menu_item("edit.undo")])]);
/// # }
/// # fn main() {}
/// ```
pub fn app_menus(cx: &mut gpui::App, build: impl Fn() -> Vec<AppMenu> + 'static) {
    let app = cx.to_async();
    let mut last: Option<Vec<MenuShape>> = None;
    ripplet_reactive::effect(move || {
        let menus = build();
        let shape: Vec<_> = menus.iter().map(|m| (m.name.clone(), shapes(&m.items))).collect();
        if last.as_ref() == Some(&shape) {
            return;
        }
        last = Some(shape);
        // Not inside whatever update triggered this effect: GPUI's app is
        // borrowed there.
        let app = app.clone();
        crate::spawn_local(async move { app.update(|cx| set_app_menus(cx, menus)) }).detach();
    });
}

/// App-wide fallback for [`RunMenuItem`], for when no window element
/// handled it (nothing focused yet, or no window open): runs the item in the
/// active window, if there is one, once the current dispatch is done.
pub(crate) fn install(cx: &mut gpui::App) {
    cx.on_action(|item: &RunMenuItem, cx| {
        let item = item.clone();
        cx.defer(move |cx| {
            let window = cx.active_window().or_else(|| cx.windows().first().copied());
            match window {
                Some(window) => {
                    let _ = window.update(cx, |_, window, cx| run_menu_item(&item, window, cx));
                }
                // On macOS the menus stay when every window is closed.
                None => {
                    if let Some(action) = with_registry(|r| r.actions.get(item.id).cloned()) {
                        action(None, cx);
                    }
                }
            }
        });
    });
}

/// Handler for [`RunMenuItem`], installed on every window's root.
pub(crate) fn run_menu_item(item: &RunMenuItem, window: &mut gpui::Window, cx: &mut gpui::App) {
    if let Some(action) = with_registry(|r| r.actions.get(item.id).cloned()) {
        crate::menu::run_action(&action, window, cx);
    }
}

/// An in-window menu bar showing the menus from [`set_app_menus`]. Renders
/// nothing on macOS, where they're in the native menu bar.
#[track_caller]
pub fn menu_bar() -> Component {
    component(|| {
        let opens: RefCell<Vec<Signal<bool>>> = RefCell::new(Vec::new());
        // Signals made while rendering would belong to that render and be
        // disposed by the next one: make them the component's.
        let owner = current_owner();
        move |_, _| {
            if cfg!(target_os = "macos") {
                return div().into_any_element();
            }
            let t = use_theme();
            let menus = with_registry(|r| {
                r.revision.track();
                r.menus.clone()
            });
            let mut opens = opens.borrow_mut();
            while opens.len() < menus.len() {
                opens.push(with_owner(owner, || signal(false)));
            }
            let all = opens.clone();
            div()
                .w_full()
                .h(use_theme().scaled(30.))
                .px_1()
                .flex()
                .items_center()
                .gap_1()
                .border_b_1()
                .border_color(t.border)
                .bg(t.surface)
                .text_size(use_theme().scaled(14.))
                .children(menus.into_iter().enumerate().map(|(i, m)| {
                    let open = opens[i];
                    let others = all.clone();
                    let trigger = div()
                        .id(("ripplet-menubar", i))
                        .debug_selector({
                            let name = m.name.clone();
                            move || format!("menubar-{name}")
                        })
                        .role(gpui::Role::MenuItem)
                        .aria_label(m.name.clone())
                        .focusable()
                        .tab_stop(true)
                        .focus_visible(move |s| crate::focus::focus_ring(s, &t))
                        .px_2()
                        .h(use_theme().scaled(24.))
                        .flex()
                        .items_center()
                        .rounded(t.corner(4.))
                        .cursor_pointer()
                        .text_color(t.text)
                        .when_open(open.get(), |d| d.bg(t.border))
                        .hover(move |s| s.bg(t.border.opacity(0.7)))
                        // With a menu open, pointing at another name goes to it.
                        .on_hover(move |on, _, _| {
                            if *on && !open.get_untracked() && others.iter().any(|o| o.get_untracked()) {
                                others.iter().filter(|o| o.get_untracked()).for_each(|o| o.set(false));
                                open.set(true);
                            }
                        })
                        .on_click(move |_, _, _| open.update(|o| *o = !*o))
                        .child(m.name.clone());
                    let items = m.items;
                    menu(("ripplet-menubar-menu", i), open, trigger, move || items.clone())
                }))
                .into_any_element()
        }
    })
}

trait WhenOpen: Styled + Sized {
    fn when_open(self, open: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if open { f(self) } else { self }
    }
}
impl<T: Styled> WhenOpen for T {}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    #[gpui::test]
    fn an_item_runs_without_a_window(cx: &mut gpui::TestAppContext) {
        let ran: Rc<RefCell<Vec<bool>>> = Rc::default();
        let into = ran.clone();
        cx.update(|cx| {
            crate::init(cx);
            let item =
                MenuItem::with_app("New window", move |window, _| into.borrow_mut().push(window.is_some()));
            set_app_menus(cx, vec![AppMenu::new("File", vec![item])]);
            cx.dispatch_action(&RunMenuItem { id: 0 });
        });
        cx.run_until_parked();
        assert_eq!(*ran.borrow(), [false]);
    }
}
