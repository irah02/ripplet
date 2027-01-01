//! Application menus: [`app_menus_once`] and [`menu_bar`].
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
//!     app_menus_once(cx, vec![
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
use std::collections::HashSet;

use gpui::{
    InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, div,
};
use ripplet_reactive::{Root, Signal, current_owner, signal, with_owner};

use crate::component::{Component, component};
use crate::i18n::tr;
use crate::menu::{Action, MenuItem, menu};
use crate::ui::use_theme;

/// One top-level menu ("File", "Edit", …).
#[derive(Clone)]
pub struct AppMenu {
    name: SharedString,
    items: Vec<MenuItem>,
    application: bool,
}

impl AppMenu {
    /// A menu titled `name` with `items`, in order.
    pub fn new(name: impl Into<SharedString>, items: Vec<MenuItem>) -> Self {
        AppMenu { name: name.into(), items, application: false }
    }

    /// The first menu on macOS, which the system shows under the app's name:
    /// About, Preferences, Quit. It isn't shown elsewhere.
    ///
    /// Without one, Ripplet makes it, of what every Mac app has there: Hide,
    /// Hide Others, Show All and Quit. That Quit is your own menu item of
    /// that name, moved there, or else ends the app.
    pub fn application(items: Vec<MenuItem>) -> Self {
        AppMenu { name: SharedString::default(), items, application: true }
    }
}

/// Runs registered menu item `id`. One action type for every item: GPUI
/// menus take actions, Ripplet menu items hold closures.
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = ripplet, no_json)]
pub(crate) struct RunMenuItem {
    id: usize,
    /// Its shortcut. macOS shows the one that is bound to an equal action.
    keys: Option<SharedString>,
}

/// A native item's own shortcuts are GPUI key bindings, which stay for good.
/// One of a menu that has changed since must not run what is now in its place.
fn action_of(item: &RunMenuItem) -> Option<Action> {
    with_registry(|r| r.actions.get(item.id).filter(|(_, keys)| *keys == item.keys).map(|(a, _)| a.clone()))
}

struct Registry {
    menus: Vec<AppMenu>,
    actions: Vec<(Action, Option<SharedString>)>,
    /// Bumped on every `app_menus_once`, so `menu_bar` re-renders.
    revision: Signal<u64>,
}

thread_local! {
    static REGISTRY: RefCell<Option<Registry>> = const { RefCell::new(None) };
}

impl Registry {
    /// Keeps `menus` and what their items run; gives them for the native bar.
    fn run_instead(&mut self, menus: Vec<AppMenu>) -> Vec<gpui::Menu> {
        let mac = cfg!(target_os = "macos");
        let shown = if mac { mac_menus(menus.clone()) } else { menus.clone() };
        self.menus = menus;
        self.actions.clear();
        let actions = &mut self.actions;
        shown.iter().map(|m| gpui::Menu::new(m.name.clone()).items(native_items(&m.items, actions))).collect()
    }

    /// The items of the menu at `i` in the window's own bar, as they are now.
    fn items(&self, i: usize) -> Vec<MenuItem> {
        self.menus.iter().filter(|m| !m.application).nth(i).map(|m| m.items.clone()).unwrap_or_default()
    }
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
fn native_items(
    items: &[MenuItem],
    actions: &mut Vec<(Action, Option<SharedString>)>,
) -> Vec<gpui::MenuItem> {
    let native = |item: &MenuItem| {
        if item.is_submenu() {
            let menu = gpui::Menu::new(item.label.clone())
                .items(native_items(&item.children, actions))
                .disabled(item.disabled);
            return gpui::MenuItem::submenu(menu);
        }
        let Some(action) = item.action.clone() else { return gpui::MenuItem::separator() };
        let id = actions.len();
        let keys = item.keys.clone().filter(|_| !item.disabled);
        actions.push((action, keys.clone()));
        gpui::MenuItem::Action {
            name: item.label.clone(),
            action: Box::new(RunMenuItem { id, keys }),
            os_action: None,
            checked: false,
            disabled: item.disabled,
        }
    };
    items.iter().map(native).collect()
}

/// The menus as macOS wants them: the application's own first.
fn mac_menus(mut menus: Vec<AppMenu>) -> Vec<AppMenu> {
    if let Some(i) = menus.iter().position(|m| m.application) {
        let own = menus.remove(i);
        menus.insert(0, own);
        return menus;
    }
    let is_quit = |i: &MenuItem| i.action.is_some() && (i.label == "Quit" || i.label == tr("Quit"));
    let quit = menus.iter_mut().find_map(|m| {
        let i = m.items.iter().position(is_quit)?;
        let quit = m.items.remove(i);
        // Nor the line that set it apart.
        if i == m.items.len() && m.items.last().is_some_and(MenuItem::is_separator) {
            m.items.pop();
        }
        Some(quit)
    });
    menus.retain(|m| !m.items.is_empty());
    let quit = quit.unwrap_or_else(|| MenuItem::with_app(tr("Quit"), |_, cx| cx.quit()).keys("cmd-q"));
    let items = vec![
        MenuItem::with_app(tr("Hide"), |_, cx| cx.hide()).keys("cmd-h"),
        MenuItem::with_app(tr("Hide Others"), |_, cx| cx.hide_other_apps()).keys("cmd-alt-h"),
        MenuItem::with_app(tr("Show All"), |_, cx| cx.unhide_other_apps()),
        MenuItem::separator(),
        quit,
    ];
    menus.insert(0, AppMenu::application(items));
    menus
}

/// Has the native menus show the shortcuts of `actions`. The keys reach the
/// app's own shortcuts before these bindings.
fn bind_shown_keys(actions: &[(Action, Option<SharedString>)], cx: &mut gpui::App) {
    /// What this app has bound already.
    #[derive(Default)]
    struct Bound(HashSet<(usize, SharedString)>);
    impl gpui::Global for Bound {}
    let bound = &mut cx.default_global::<Bound>().0;
    let new: Vec<_> = actions
        .iter()
        .enumerate()
        .filter_map(|(id, (_, keys))| {
            let keys = keys.clone()?;
            // One that types text stays with the text fields.
            if !["mod-", "cmd-", "ctrl-"].iter().any(|m| keys.to_lowercase().contains(m)) {
                return None;
            }
            bound.insert((id, keys.clone())).then_some((id, keys))
        })
        .collect();
    let bindings: Vec<_> = new
        .into_iter()
        .map(|(id, keys)| {
            let native = keys.to_lowercase().replace("mod-", "cmd-").replace("option-", "alt-");
            let outside_text = Some("!RippletInput");
            // Each is bound once, so little is kept.
            gpui::KeyBinding::new(native.leak(), RunMenuItem { id, keys: Some(keys) }, outside_text)
        })
        .collect();
    cx.bind_keys(bindings);
}

/// Sets the application's menus, replacing any set before. Call it again
/// whenever items should change (labels, `disabled`): the native menu bar
/// doesn't track signals by itself.
///
/// On macOS an app with [`quit_on_close(false)`](crate::App::quit_on_close)
/// keeps its menus when its last window is closed. Items work there too, but
/// signals made in that window are gone: use only state made outside it.
pub fn app_menus_once(cx: &mut gpui::App, menus: Vec<AppMenu>) {
    let mac = cfg!(target_os = "macos");
    let (native, revision) = with_registry(|r| (r.run_instead(menus), r.revision));
    // Outside the registry's borrow: this may run effects that read the menus.
    revision.update(|n| *n += 1);
    if mac {
        let actions = with_registry(|r| r.actions.clone());
        bind_shown_keys(&actions, cx);
    }
    cx.set_menus(native);
}

/// What people see of a menu: its name and each item's label, hint, keys,
/// disabled and danger state.
type MenuShape = (SharedString, Vec<ItemShape>);

#[derive(PartialEq)]
struct ItemShape {
    label: SharedString,
    hint: Option<SharedString>,
    keys: Option<SharedString>,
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
            keys: i.keys.clone(),
            disabled: i.disabled,
            danger: i.danger,
            children: shapes(&i.children),
        })
        .collect()
}

/// Keeps the application's menus up to date: `build` runs now and again
/// whenever a signal it read changes, such as a command's
/// [`enabled_when`](crate::Command::enabled_when) condition or a command
/// appearing. Menus are only replaced when something visible changed; what the
/// items do is always that of the last build.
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
        let same = last.as_ref() == Some(&shape);
        last = Some(shape);
        // Not inside whatever update triggered this effect: GPUI's app is
        // borrowed there.
        let app = app.clone();
        crate::spawn_local(async move {
            if same {
                with_registry(|r| r.run_instead(menus));
            } else {
                app.update(|cx| app_menus_once(cx, menus));
            }
        })
        .detach();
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
                    if let Some(action) = action_of(&item) {
                        action(None, cx);
                    }
                }
            }
        });
    });
}

/// Handler for [`RunMenuItem`], installed on every window's root.
pub(crate) fn run_menu_item(item: &RunMenuItem, window: &mut gpui::Window, cx: &mut gpui::App) {
    if let Some(action) = action_of(item) {
        crate::menu::run_action(&action, window, cx);
    }
}

/// The keys of a menu bar you draw yourself, for the menus whose `open`
/// signals `menus` gives, from left to right: F10 opens the first, Left and
/// Right go from an open one to the next. [`menu_bar`] has them. Call it once
/// in the bar's setup.
pub fn menu_bar_keys(menus: impl Fn() -> Vec<Signal<bool>> + 'static) {
    let menus = std::rc::Rc::new(menus);
    let any = |menus: &[Signal<bool>]| menus.iter().position(|o| o.get_untracked());
    let all = menus.clone();
    crate::shortcut::library_shortcut(
        "f10",
        || true,
        move |_, _| {
            let all = all();
            match any(&all) {
                Some(open) => all[open].set(false),
                None => all.first().into_iter().for_each(|o| o.set(true)),
            }
        },
    );
    for (keys, step) in [("right", 1), ("left", usize::MAX)] {
        let (all, there) = (menus.clone(), menus.clone());
        crate::menu::menu_key(
            keys,
            move || any(&there()).is_some(),
            move |_, _| {
                let all = all();
                let Some(open) = any(&all) else { return };
                let next = open.wrapping_add(step).wrapping_add(all.len()) % all.len();
                ripplet_reactive::batch(|| {
                    all[open].set(false);
                    all[next].set(true);
                });
            },
        );
    }
}

/// An in-window menu bar showing the menus from [`app_menus_once`]. Renders
/// nothing on macOS, where they're in the native menu bar.
#[track_caller]
pub fn menu_bar() -> Component {
    component(|| {
        let opens: RefCell<Vec<Signal<bool>>> = RefCell::new(Vec::new());
        // Signals made while rendering would belong to that render and be
        // disposed by the next one: make them the component's.
        let owner = current_owner();
        let shown = signal(Vec::new());
        if !cfg!(target_os = "macos") {
            menu_bar_keys(move || shown.get_untracked());
        }
        move |_, _| {
            if cfg!(target_os = "macos") {
                return div().into_any_element();
            }
            let t = use_theme();
            let menus = with_registry(|r| {
                r.revision.track();
                r.menus.iter().filter(|m| !m.application).cloned().collect::<Vec<_>>()
            });
            let mut opens = opens.borrow_mut();
            while opens.len() < menus.len() {
                opens.push(with_owner(owner, || signal(false)));
            }
            let all = opens.clone();
            // Read by the keys alone, never while rendering.
            shown.set(all[..menus.len()].to_vec());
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
                        // The menu does it. This says that it can be pressed.
                        .on_click(|_, _, _| {})
                        .child(m.name.clone());
                    menu(("ripplet-menubar-menu", i), open, trigger, move || with_registry(|r| r.items(i)))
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

    /// The id of the first item given: a Mac has the application's own four before it.
    const FIRST: usize = if cfg!(target_os = "macos") { 4 } else { 0 };

    #[gpui::test]
    fn an_item_runs_without_a_window(cx: &mut gpui::TestAppContext) {
        let ran: Rc<RefCell<Vec<bool>>> = Rc::default();
        let into = ran.clone();
        cx.update(|cx| {
            crate::init(cx);
            let item =
                MenuItem::with_app("New window", move |window, _| into.borrow_mut().push(window.is_some()));
            app_menus_once(cx, vec![AppMenu::new("File", vec![item])]);
            cx.dispatch_action(&RunMenuItem { id: FIRST, keys: None });
        });
        cx.run_until_parked();
        assert_eq!(*ran.borrow(), [false]);
    }

    fn labels(menu: &AppMenu) -> Vec<String> {
        menu.items.iter().map(|i| i.label.to_string()).collect()
    }

    #[test]
    fn a_mac_gets_a_menu_of_the_application_itself() {
        let item = |label: &'static str| MenuItem::new(label, || {});
        let file = || AppMenu::new("File", vec![item("New"), MenuItem::separator(), item("Quit")]);
        let menus = mac_menus(vec![file(), AppMenu::new("Edit", vec![item("Undo")])]);
        assert_eq!(labels(&menus[0]), ["Hide", "Hide Others", "Show All", "", "Quit"]);
        assert_eq!(labels(&menus[1]), ["New"], "the Quit has moved, and its line is gone");
        assert_eq!(menus.len(), 3);

        // Only a Quit in it: no empty menu stays.
        assert_eq!(mac_menus(vec![AppMenu::new("File", vec![item("Quit")])]).len(), 1);

        // An app with its own keeps everything as it is.
        let own = AppMenu::application(vec![item("About")]);
        let menus = mac_menus(vec![file(), own]);
        assert_eq!((labels(&menus[0]), labels(&menus[1]).len()), (vec!["About".to_string()], 3));
    }

    #[gpui::test]
    fn native_items_show_their_keys_and_run_only_themselves(cx: &mut gpui::TestAppContext) {
        let ran: Rc<RefCell<Vec<&'static str>>> = Rc::default();
        let item = |label: &'static str| {
            let ran = ran.clone();
            MenuItem::new(label, move || ran.borrow_mut().push(label))
        };
        cx.update(|cx| {
            crate::init(cx);
            app_menus_once(cx, vec![AppMenu::new("File", vec![item("Save").keys("cmd-s")])]);
            let actions = with_registry(|r| r.actions.clone());
            bind_shown_keys(&actions, cx);
            let save = RunMenuItem { id: FIRST, keys: Some("cmd-s".into()) };
            let keymap = cx.key_bindings();
            assert_eq!(keymap.borrow().bindings_for_action(&save).count(), 1);
            cx.dispatch_action(&save);
            // Another item is in its place now: the old keys must not run it.
            app_menus_once(cx, vec![AppMenu::new("File", vec![item("Delete").keys("cmd-d")])]);
        });
        cx.run_until_parked();
        cx.update(|cx| cx.dispatch_action(&RunMenuItem { id: FIRST, keys: Some("cmd-s".into()) }));
        cx.run_until_parked();
        assert_eq!(*ran.borrow(), [] as [&str; 0], "Save ran after the menus had changed");
    }
}
