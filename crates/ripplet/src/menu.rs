//! Floating UI: [`tooltip`], [`popover`], [`menu`] and [`context_menu`].
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # fn rename() {}
//! # fn delete() {}
//! # fn copy() {}
//! # fn main() {
//! # let id = 0u64;
//! # let row_element = div();
//! // A hint on hover:
//! ui::button("save", "Save", Variant::Primary).tooltip(tooltip("Save (Ctrl+S)"));
//!
//! // A dropdown menu:
//! let open = signal(false);
//! menu("more", open, ui::button("more", "⋯", Variant::Ghost), move || vec![
//!     MenuItem::new("Rename", move || rename()).hint("F2"),
//!     MenuItem::submenu("Copy as", vec![MenuItem::new("Text", copy)]),
//!     MenuItem::separator(),
//!     MenuItem::new("Delete", move || delete()).danger(),
//! ]);
//!
//! // Right-click anywhere on a row:
//! context_menu(("row", id), row_element, move || vec![MenuItem::new("Copy", copy)]);
//! # }
//! ```

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Anchor, AnyElement, AnyView, App, AppContext, Bounds, ElementId, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, Point, Refineable, Render, SharedString, StatefulInteractiveElement,
    StyleRefinement, Styled, Window, anchored, canvas, deferred, div, point, px,
};
use ripplet_reactive::{Signal, signal, untrack};

use crate::component::Component;
use crate::shortcut::shortcut_when;
use crate::ui::{Theme, use_theme};

// ===========================================================================
// Tooltip
// ===========================================================================

/// Builds a tooltip for GPUI's `.tooltip(..)` on any element with an id:
/// `div().id("x").tooltip(tooltip("Explains x"))`. Uses the current theme.
pub fn tooltip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    let theme = use_theme();
    move |_, cx| cx.new(|_| Tooltip { text: text.clone(), theme }).into()
}

struct Tooltip {
    text: SharedString,
    theme: Theme,
}

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let t = self.theme;
        div()
            .px_2()
            .py_1()
            .rounded(t.corner(4.))
            .bg(t.text)
            .text_color(t.background)
            .text_xs()
            .shadow_md()
            .child(self.text.clone())
    }
}

// ===========================================================================
// Popover
// ===========================================================================

/// Shows `content` in a floating panel below `trigger` while `open` is
/// true. Escape and clicks outside the panel close it; it stays inside the
/// window. Toggle `open` from the trigger's click handler.
#[track_caller]
pub fn popover<T: IntoElement, C: IntoElement>(
    id: impl Into<ElementId>,
    open: Signal<bool>,
    trigger: T,
    content: impl Fn() -> C + 'static,
) -> Component {
    let props = Panel {
        trigger: Rc::new(std::cell::RefCell::new(Some(trigger.into_any_element()))),
        content: Rc::new(move || content().into_any_element()),
    };
    let id = id.into();
    Component::with_props(std::panic::Location::caller(), props, move |props, _, _| {
        shortcut_when("escape", move || open.get(), move |_, _| open.set(false));
        let press = Press::watch(open);
        move |_: &mut Window, _: &mut App| {
            let (trigger, content) = props.with(|p| (p.trigger.borrow_mut().take(), p.content.clone()));
            let t = use_theme();
            press.over(div().flex().flex_col().children(trigger), open).when_open(open.get(), || {
                deferred(
                    anchored().snap_to_window_with_margin(px(8.)).child(
                        panel(&t)
                            .id(ElementId::NamedChild(std::sync::Arc::new(id.clone()), "panel".into()))
                            .mt_1()
                            .on_mouse_down_out(press.outside(open, |_| false))
                            .child(untrack(|| content())),
                    ),
                )
                .with_priority(1)
            })
        }
    })
}

/// Tells a click on the trigger of an open popover from other clicks outside
/// it. The press closes the popover; the trigger, which toggles it when it is
/// clicked, must not open it again.
#[derive(Clone, Default)]
pub(crate) struct Press {
    /// Where the trigger is.
    trigger: Rc<Cell<Bounds<Pixels>>>,
    /// The press under way closed the popover from there.
    closed: Rc<Cell<bool>>,
    /// Whether it was open when the press, or the key on the trigger, began.
    before: Rc<Cell<bool>>,
    /// Enter or Space is down on the trigger.
    key: Rc<Cell<bool>>,
}

impl Press {
    pub(crate) fn watch(open: Signal<bool>) -> Press {
        let press = Press::default();
        let closed = press.closed.clone();
        ripplet_reactive::watch(
            move || open.get(),
            move |&now, _| {
                if now && closed.take() {
                    open.set(false);
                }
            },
            false,
        );
        press
    }

    /// `trigger`, watched for its place and for new presses.
    pub(crate) fn over(&self, trigger: gpui::Div, open: Signal<bool>) -> gpui::Div {
        let (place, closed, before) = (self.trigger.clone(), self.closed.clone(), self.before.clone());
        trigger
            .relative()
            .capture_any_mouse_down(move |_, _, _| {
                before.set(open.get_untracked());
                if !open.get_untracked() {
                    closed.set(false);
                }
            })
            .child(canvas(move |bounds, _, _| place.set(bounds), |_, _, _, _| {}).absolute().inset_0())
    }

    /// Has a click on `trigger`, or Enter or Space while it has the focus, open and close the
    /// menu, unless the trigger's own handler just did.
    fn toggles(&self, id: ElementId, trigger: gpui::Div, open: Signal<bool>) -> gpui::Stateful<gpui::Div> {
        let toggle = {
            let Press { closed, before, .. } = self.clone();
            move || {
                if before.get() {
                    open.set(false);
                    closed.set(false);
                } else if !open.get_untracked() {
                    open.set(true);
                }
            }
        };
        let activates = |key: &gpui::Keystroke| {
            matches!(key.key.as_str(), "enter" | "space") && !key.modifiers.modified()
        };
        let (before, down, up, on_key) =
            (self.before.clone(), self.key.clone(), self.key.clone(), toggle.clone());
        trigger
            .id(id)
            .on_click(move |_, _, _| toggle())
            .on_key_down(move |e, window, _| {
                down.set(activates(&e.keystroke) && !window.default_prevented());
                before.set(open.get_untracked());
            })
            .on_key_up(move |e, window, _| {
                if up.take() && activates(&e.keystroke) && !window.default_prevented() {
                    on_key();
                }
            })
    }

    /// Closes the popover on a press outside it, unless `inside` accepts the
    /// place.
    pub(crate) fn outside(
        &self,
        open: Signal<bool>,
        inside: impl Fn(Point<Pixels>) -> bool + 'static,
    ) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
        let Press { trigger, closed, .. } = self.clone();
        move |e, _, _| {
            if !inside(e.position) {
                open.set(false);
                closed.set(trigger.get().contains(&e.position));
            }
        }
    }
}

/// Popover props: the trigger element (taken once per render) and the
/// content builder. Neither can be compared, so they always report "equal"
/// (see `ModalProps`): the popover re-renders with its parent anyway.
struct Panel {
    trigger: Rc<std::cell::RefCell<Option<AnyElement>>>,
    content: Rc<dyn Fn() -> AnyElement>,
}

impl PartialEq for Panel {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

fn panel(t: &Theme) -> gpui::Div {
    div()
        .occlude()
        .min_w(px(180.))
        .p_1()
        .flex()
        .flex_col()
        .rounded(t.corner(6.))
        .border_1()
        .border_color(t.border)
        .bg(t.surface)
        .text_color(t.text)
        .text_size(t.scaled(14.))
        .shadow_lg()
}

trait WhenOpen: ParentElement + Sized {
    fn when_open<E: IntoElement>(mut self, open: bool, f: impl FnOnce() -> E) -> Self {
        if open {
            // What floats takes no room, so in a column it would start at the
            // top, over the trigger. This empty element comes after that.
            self.extend(std::iter::once(div().flex_none().h_0().child(f()).into_any_element()));
        }
        self
    }
}
impl<T: ParentElement> WhenOpen for T {}

// ===========================================================================
// Menus
// ===========================================================================

pub(crate) type Action = Rc<dyn Fn(Option<&mut Window>, &mut App)>;

/// Runs what was chosen in `window`.
pub(crate) fn run_action(action: &Action, window: &mut Window, cx: &mut App) {
    crate::here::acting_in(window.window_handle().window_id(), || action(Some(window), cx));
}

/// One entry of a [`menu`] or [`context_menu`].
#[derive(Clone)]
pub struct MenuItem {
    pub(crate) label: SharedString,
    pub(crate) hint: Option<SharedString>,
    /// The shortcut that does the same, for the native menu bar on macOS.
    pub(crate) keys: Option<SharedString>,
    pub(crate) action: Option<Action>,
    pub(crate) disabled: bool,
    pub(crate) danger: bool,
    /// The items of its submenu, if it is one.
    pub(crate) children: Vec<MenuItem>,
}

impl MenuItem {
    /// An item that runs `action` and closes the menu when chosen.
    pub fn new(label: impl Into<SharedString>, action: impl Fn() + 'static) -> Self {
        Self::with_app(label, move |_, _| action())
    }

    /// Like [`new`](Self::new), for actions that need the window or app,
    /// such as copying to the clipboard. The window is `None` for an item of
    /// the menu bar on macOS chosen while the app has no window open.
    ///
    /// ```no_run
    /// # use ripplet::gpui::ClipboardItem;
    /// # use ripplet::prelude::*;
    /// # fn main() {
    /// # let text = String::new();
    /// MenuItem::with_app("Copy", move |_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())));
    /// # }
    /// ```
    pub fn with_app(
        label: impl Into<SharedString>,
        action: impl Fn(Option<&mut Window>, &mut App) + 'static,
    ) -> Self {
        MenuItem {
            label: label.into(),
            hint: None,
            keys: None,
            action: Some(Rc::new(action)),
            disabled: false,
            danger: false,
            children: Vec::new(),
        }
    }

    /// An item that opens a menu of its own beside it. It is greyed out while
    /// nothing in it can be chosen. Submenus nest.
    ///
    /// ```no_run
    /// # use ripplet::prelude::*;
    /// # fn main() {
    /// # let theme = signal(0);
    /// MenuItem::submenu("Theme", vec![
    ///     MenuItem::new("Light", move || theme.set(0)),
    ///     MenuItem::new("Dark", move || theme.set(1)),
    /// ]);
    /// # }
    /// ```
    pub fn submenu(label: impl Into<SharedString>, items: Vec<MenuItem>) -> Self {
        MenuItem {
            label: label.into(),
            hint: None,
            keys: None,
            action: None,
            disabled: !items.iter().any(MenuItem::selectable),
            danger: false,
            children: items,
        }
    }

    /// A divider line between groups of items.
    pub fn separator() -> Self {
        MenuItem {
            label: SharedString::default(),
            hint: None,
            keys: None,
            action: None,
            disabled: true,
            danger: false,
            children: Vec::new(),
        }
    }

    /// Another label, such as for a [`command::menu_item`](crate::command::menu_item)
    /// that says what it would undo.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }

    /// Shows the shortcut `keys` (`"mod-n"`) beside the item, here and in the
    /// menu bar of macOS. It doesn't make the shortcut: that is
    /// [`shortcut`](crate::shortcut), or a [`Command`](crate::Command)'s.
    pub fn keys(mut self, keys: impl Into<SharedString>) -> Self {
        let keys = keys.into();
        self.hint = Some(crate::command::format_keys(&keys).into());
        self.keys = Some(keys);
        self
    }

    /// Right-aligned hint text, usually the item's keyboard shortcut.
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// Greys the item out; it can't be chosen.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Shows the item in the danger colour (for destructive actions).
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub(crate) fn is_separator(&self) -> bool {
        self.action.is_none() && !self.is_submenu()
    }

    pub(crate) fn is_submenu(&self) -> bool {
        !self.children.is_empty()
    }

    fn selectable(&self) -> bool {
        !self.disabled && !self.is_separator()
    }
}

/// A dropdown menu below `trigger`, open while `open` is true. A click on
/// `trigger` opens and closes it, as do Enter and Space when it can have the
/// focus, like a [`ui::button`](crate::ui::button). Arrow keys move the
/// highlight, Enter chooses, Escape or a click outside closes.
///
/// A trigger that changes `open` when it is clicked is left to it. One that
/// must not open the menu now stops the click: `cx.stop_propagation()`.
///
/// `items` is called each time the menu renders, so it can depend on state.
#[track_caller]
pub fn menu<T: IntoElement>(
    id: impl Into<ElementId>,
    open: Signal<bool>,
    trigger: T,
    items: impl Fn() -> Vec<MenuItem> + 'static,
) -> Component {
    let props =
        Dropdown { trigger: Rc::new(RefCell::new(Some(trigger.into_any_element()))), items: Rc::new(items) };
    let id = id.into();
    // The component owns the highlight: made here, it would belong to one
    // render of whatever shows the menu.
    Component::with_props(std::panic::Location::caller(), props, move |props, _, _| {
        let highlight = MenuHighlight::new();
        shortcut_when("escape", move || open.get(), move |_, _| open.set(false));
        let press = Press::watch(open);
        let items = props;
        highlight.install_keys(open, Rc::new(move || untrack(|| items.with(|p| p.items.clone())())));
        move |_: &mut Window, _: &mut App| {
            let (trigger, items) = props.with(|p| (p.trigger.borrow_mut().take(), p.items.clone()));
            let t = use_theme();
            let named = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "trigger".into());
            let trigger = press.over(div().flex().flex_col().children(trigger), open);
            press.toggles(named, trigger, open).when_open(open.get(), || {
                let trigger = press.trigger.clone();
                let list = list(open, highlight, items, move || trigger.get().bottom());
                deferred(
                    anchored().snap_to_window_with_margin(px(8.)).child(
                        panel(&t)
                            .id(ElementId::NamedChild(std::sync::Arc::new(id.clone()), "panel".into()))
                            .mt_1()
                            .on_mouse_down_out(press.outside(open, move |at| highlight.covers(at)))
                            .child(list),
                    ),
                )
                .with_priority(1)
            })
        }
    })
}

/// The items of an open menu, as a component of their own: the highlight
/// re-renders them, but not what the menu belongs to. That has its trigger
/// for one render only.
#[track_caller]
fn list(
    open: Signal<bool>,
    highlight: MenuHighlight,
    items: Rc<dyn Fn() -> Vec<MenuItem>>,
    top: impl Fn() -> Pixels + 'static,
) -> Component {
    let props = Dropdown { trigger: Rc::default(), items };
    Component::with_props(std::panic::Location::caller(), props, move |props, _, _| {
        move |window: &mut Window, _: &mut App| {
            let items = props.with(|p| p.items.clone());
            let items = untrack(|| items());
            // One too long for the window scrolls, below its trigger if there
            // is some room there.
            let height = window.viewport_size().height;
            let below = height - top() - px(28.);
            let most = if below < px(160.) { height - px(28.) } else { below };
            div()
                .id("ripplet-menu-scroll")
                .max_h(most)
                .overflow_y_scroll()
                .child(menu_list(open, highlight, &items, 0))
        }
    })
}

/// The props of [`menu`]; like a popover's ([`Panel`]), always "equal".
struct Dropdown {
    trigger: Rc<RefCell<Option<AnyElement>>>,
    items: Rc<dyn Fn() -> Vec<MenuItem>>,
}

impl PartialEq for Dropdown {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Shows a menu at the pointer when `child` is right-clicked.
///
/// The right-click target is a block around `child`, sized by it. When
/// `child` is absolutely positioned (and so has no size of its own in
/// the flow), size the target with [`ContextMenu::fill`] or
/// [`ContextMenu::target_style`].
#[track_caller]
pub fn context_menu(
    id: impl Into<ElementId>,
    child: impl IntoElement,
    items: impl Fn() -> Vec<MenuItem> + 'static,
) -> ContextMenu {
    ContextMenu {
        id: id.into(),
        child: child.into_any_element(),
        items: Rc::new(items),
        style: StyleRefinement::default(),
        key: None,
        location: std::panic::Location::caller(),
    }
}

thread_local! {
    /// Whether the right-click being handled has opened a menu.
    static TAKEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Builder returned by [`context_menu`]. Usable directly as a child element.
pub struct ContextMenu {
    id: ElementId,
    child: AnyElement,
    items: Rc<dyn Fn() -> Vec<MenuItem>>,
    style: StyleRefinement,
    key: Option<ElementId>,
    location: &'static std::panic::Location<'static>,
}

impl ContextMenu {
    /// Makes the right-click target fill its parent: for wrapping
    /// absolutely positioned content such as a full-window canvas.
    pub fn fill(mut self) -> Self {
        self.style.refine(&StyleRefinement::default().size_full());
        self
    }

    /// Styles the right-click target (size, position, flex).
    pub fn target_style(mut self, style: StyleRefinement) -> Self {
        self.style.refine(&style);
        self
    }

    /// Explicit identity, for context menus rendered in a list.
    pub fn key(mut self, key: impl Into<ElementId>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Converts the builder into a [`Component`].
    pub fn into_component(self) -> Component {
        let ContextMenu { id, child, items, style, key, location } = self;
        let props = Target { child: Rc::new(std::cell::RefCell::new(Some(child))), items, style };
        let component = Component::with_props(location, props, move |props, _, _| {
            // Those of the latest render: what is under the pointer may have changed.
            let items: Rc<dyn Fn() -> Vec<MenuItem>> = Rc::new(move || {
                let latest = props.with_untracked(|p| p.items.clone());
                latest()
            });
            let at: Signal<Option<Point<Pixels>>> = signal(None);
            let open = signal(false);
            let highlight = MenuHighlight::new();
            highlight.install_keys(open, items.clone());
            shortcut_when("escape", move || open.get(), move |_, _| open.set(false));
            // Keep `open` and `at` in step: closing from the list clears the position.
            ripplet_reactive::watch(
                move || open.get(),
                move |o, _| {
                    if !*o {
                        at.set(None)
                    }
                },
                false,
            );
            move |_: &mut Window, _: &mut App| {
                let (child, target_style) = props.with(|p| (p.child.borrow_mut().take(), p.style.clone()));
                let t = use_theme();
                let menu = at.get().map(|position| {
                    let list = list(open, highlight, items.clone(), || px(0.));
                    deferred(
                        anchored().position(position).snap_to_window_with_margin(px(8.)).child(
                            panel(&t)
                                .id(ElementId::NamedChild(std::sync::Arc::new(id.clone()), "menu".into()))
                                .on_mouse_down_out(move |e, _, _| {
                                    if !highlight.covers(e.position) {
                                        open.set(false)
                                    }
                                })
                                .child(list),
                        ),
                    )
                    .with_priority(1)
                });
                let mut target = div();
                target.style().refine(&target_style);
                target
                    .id(ElementId::NamedChild(std::sync::Arc::new(id.clone()), "target".into()))
                    .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                        // The innermost of several targets opens its menu. The
                        // click still goes on, as it may also move the focus.
                        if TAKEN.replace(true) {
                            return;
                        }
                        cx.defer(|_| TAKEN.set(false));
                        highlight.reset();
                        at.set(Some(event.position));
                        open.set(true);
                    })
                    .children(child)
                    .children(menu)
            }
        });
        match key {
            Some(key) => component.key(key),
            None => component,
        }
    }
}

impl IntoElement for ContextMenu {
    type Element = <Component as IntoElement>::Element;

    fn into_element(self) -> Self::Element {
        self.into_component().into_element()
    }
}

/// Context-menu props: the child (taken once per render) and the target's
/// style. The child can't be compared, so they always report "equal" (see
/// `Panel`): the menu re-renders with its parent anyway.
struct Target {
    child: Rc<std::cell::RefCell<Option<AnyElement>>>,
    items: Rc<dyn Fn() -> Vec<MenuItem>>,
    style: StyleRefinement,
}

impl PartialEq for Target {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// A key of an open menu, or of a menu bar with one open. It goes to the menu even with the focus in a text
/// field, which the menu may be about.
pub(crate) fn menu_key(
    keys: &str,
    open: impl Fn() -> bool + 'static,
    handler: impl Fn(&mut Window, &mut App) + 'static,
) {
    let chord = crate::shortcut::Chord::parse(keys).expect("valid");
    crate::shortcut::register_entry(
        chord,
        Some(Rc::new(open)),
        crate::shortcut::TextPolicy::Override,
        crate::here::of_scope(),
        Rc::new(handler),
    );
}

/// Where people are in an open menu: the highlighted row at each level, the
/// menu itself being level 0, and how many of those rows have their submenu
/// open. Moved by the pointer and the arrow keys.
#[derive(Clone, Copy)]
struct MenuHighlight {
    rows: Signal<Vec<usize>>,
    submenus: Signal<usize>,
    /// Counts what the pointer went to, so an earlier wait can tell it's over.
    turn: Signal<u64>,
    places: Signal<Rc<RefCell<Places>>>,
}

/// What was drawn where.
#[derive(Default)]
struct Places {
    /// Rows with a submenu, by level and index.
    rows: HashMap<(usize, usize), Bounds<Pixels>>,
    /// The panel of each open submenu, by level.
    panels: HashMap<usize, Bounds<Pixels>>,
}

/// How long the pointer rests on another row before the open submenu gives
/// way, so that crossing rows on the way into it doesn't close it.
const CROSSING: Duration = Duration::from_millis(220);

/// The items at `level` below `rows`, if that still exists.
fn items_at<'a>(items: &'a [MenuItem], rows: &[usize], level: usize) -> Option<&'a [MenuItem]> {
    rows.get(..level)?.iter().try_fold(items, |items, &row| Some(items.get(row)?.children.as_slice()))
}

impl MenuHighlight {
    fn new() -> Self {
        MenuHighlight {
            rows: signal(Vec::new()),
            submenus: signal(0),
            turn: signal(0),
            places: signal(Rc::default()),
        }
    }

    fn reset(&self) {
        self.turn.update(|t| *t += 1);
        self.go(Vec::new(), 0);
    }

    fn go(&self, rows: Vec<usize>, submenus: usize) {
        if self.submenus.get_untracked() != submenus {
            self.submenus.set(submenus);
        }
        if self.rows.with_untracked(|r| *r != rows) {
            self.rows.set(rows);
        }
    }

    /// Whether an open submenu is at this point of the window.
    fn covers(&self, at: Point<Pixels>) -> bool {
        let open = self.submenus.get_untracked();
        self.places.with_untracked(|p| {
            p.borrow().panels.iter().any(|(level, panel)| *level <= open && panel.contains(&at))
        })
    }

    /// The pointer came to row `row` of `level`.
    fn point_at(self, level: usize, row: usize, submenu: bool) {
        let turn = self.turn.get_untracked() + 1;
        self.turn.set(turn);
        let (rows, open) = (self.rows.get_untracked(), self.submenus.get_untracked());
        // Back on the row whose submenu is open: leave it and go on.
        if rows.get(level) == Some(&row) && open > level {
            return;
        }
        let mut path: Vec<usize> = rows.into_iter().take(level).collect();
        path.push(row);
        let go = move || self.go(path, level + usize::from(submenu));
        if open <= level {
            return go();
        }
        crate::spawn_local(async move {
            crate::sleep(CROSSING).await;
            if self.turn.is_alive() && self.turn.get_untracked() == turn {
                go();
            }
        })
        .detach();
    }

    fn can_enter(&self, items: &[MenuItem]) -> bool {
        let rows = self.rows.get();
        items_at(items, &rows, rows.len()).is_some_and(|c| !rows.is_empty() && !c.is_empty())
    }

    /// Opens the submenu of the highlighted row and goes to its first item.
    fn enter(&self, items: &[MenuItem]) -> bool {
        let mut rows = self.rows.get_untracked();
        let Some(children) = items_at(items, &rows, rows.len()).filter(|c| !c.is_empty()) else {
            return false;
        };
        let level = rows.len();
        rows.push(children.iter().position(MenuItem::selectable).unwrap_or(0));
        self.go(rows, level);
        true
    }

    fn install_keys(self, open: Signal<bool>, items: Rc<dyn Fn() -> Vec<MenuItem>>) {
        let list = items.clone();
        let step = move |forward: bool| {
            let all = list();
            let mut rows = self.rows.get_untracked();
            let level = rows.len().saturating_sub(1);
            let Some(list) = items_at(&all, &rows, level) else { return self.reset() };
            let n = list.len();
            if n == 0 {
                return;
            }
            let mut i = rows.pop().unwrap_or(if forward { n - 1 } else { 0 });
            for _ in 0..n {
                i = if forward { (i + 1) % n } else { (i + n - 1) % n };
                if list[i].selectable() {
                    rows.push(i);
                    return self.go(rows, level);
                }
            }
        };
        let (down, up) = (step.clone(), step);
        menu_key("down", move || open.get(), move |_, _| down(true));
        menu_key("up", move || open.get(), move |_, _| up(false));
        let list = items.clone();
        menu_key(
            // Otherwise it is for the menu bar this menu may be in.
            "right",
            {
                let list = list.clone();
                move || open.get() && self.can_enter(&list())
            },
            move |_, _| {
                self.enter(&list());
            },
        );
        menu_key(
            "left",
            move || open.get() && self.rows.with(|r| r.len() > 1),
            move |_, _| {
                let mut rows = self.rows.get_untracked();
                if rows.len() > 1 {
                    rows.pop();
                    let level = rows.len() - 1;
                    self.go(rows, level);
                }
            },
        );
        menu_key(
            "enter",
            move || open.get() && self.rows.with(|r| !r.is_empty()),
            move |window, cx| {
                let all = items();
                if self.enter(&all) {
                    return;
                }
                let rows = self.rows.get_untracked();
                let list = items_at(&all, &rows, rows.len().saturating_sub(1));
                let chosen =
                    list.zip(rows.last()).and_then(|(list, &i)| list.get(i)).filter(|i| i.selectable());
                if let Some(action) = &chosen.and_then(|i| i.action.clone()) {
                    open.set(false);
                    run_action(action, window, cx);
                }
            },
        );
        ripplet_reactive::watch(
            move || open.get(),
            move |o, _| {
                if !*o {
                    self.reset()
                }
            },
            false,
        );
    }

    /// Calls `keep` with the bounds of the element this is put in.
    fn note(self, keep: impl Fn(&mut Places, Bounds<Pixels>) + 'static) -> impl IntoElement {
        canvas(
            move |bounds, _, _| {
                if self.places.is_alive() {
                    self.places.with_untracked(|p| keep(&mut p.borrow_mut(), bounds));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }
}

fn menu_list(open: Signal<bool>, highlight: MenuHighlight, items: &[MenuItem], level: usize) -> AnyElement {
    let t = use_theme();
    let current = highlight.rows.with(|rows| rows.get(level).copied());
    let submenu = current.filter(|_| highlight.submenus.get() > level);
    div()
        .id(("ripplet-menu", level))
        .role(gpui::Role::Menu)
        .flex()
        .flex_col()
        .children(items.iter().enumerate().map(|(i, item)| {
            if item.is_separator() {
                return div().my_1().h(px(1.)).bg(t.border).into_any_element();
            }
            let active = current == Some(i) && item.selectable();
            let action = item.action.clone().filter(|_| item.selectable());
            let is_submenu = item.is_submenu();
            let fg = if item.disabled {
                t.muted.opacity(0.6)
            } else if item.danger {
                t.danger
            } else {
                t.text
            };
            let row = div()
                .id(("ripplet-menu-item", i))
                .role(gpui::Role::MenuItem)
                .aria_label(item.label.clone())
                .debug_selector({
                    let label = item.label.clone();
                    move || format!("menu-item-{label}")
                })
                .relative()
                .px_2()
                .h(use_theme().scaled(28.))
                .flex()
                .items_center()
                .justify_between()
                .gap_6()
                .rounded(t.corner(4.))
                .text_color(fg)
                .when_some_bg(active.then_some(t.border))
                .when_selectable(item.selectable(), move |d| {
                    d.cursor_pointer()
                        .hover(move |s| s.bg(t.border.opacity(0.7)))
                        .on_hover(move |hovered, _, _| {
                            if *hovered {
                                highlight.point_at(level, i, is_submenu);
                            }
                        })
                        .on_click(move |_, window, cx| {
                            // A click on one with a submenu leaves that open.
                            if is_submenu {
                                let mut rows = highlight.rows.get_untracked();
                                rows.truncate(level);
                                rows.push(i);
                                return highlight.go(rows, level + 1);
                            }
                            open.set(false);
                            if let Some(action) = &action {
                                run_action(action, window, cx);
                            }
                        })
                })
                .child(item.label.clone())
                .children(item.hint.clone().map(|h| div().text_xs().text_color(t.muted).child(h)));
            if !is_submenu {
                return row.into_any_element();
            }
            let row = row
                .child(crate::icon(crate::Icon::ChevronRight).size(px(14.)).text_color(t.muted))
                .child(highlight.note(move |places, bounds| {
                    places.rows.insert((level, i), bounds);
                }));
            if submenu != Some(i) || !item.selectable() {
                return row.into_any_element();
            }
            // Beside its row, or on the other side if there is no room.
            let place = highlight.places.with_untracked(|p| p.borrow().rows.get(&(level, i)).copied());
            let list = menu_list(open, highlight, &item.children, level + 1);
            let beside = anchored()
                .attach(place.unwrap_or_default(), Anchor::TopRight)
                .anchor(Anchor::TopLeft)
                .offset(point(px(3.), px(-5.)))
                .snap_to_window_with_margin(px(8.))
                .child(
                    panel(&t)
                        .id(("ripplet-submenu", level))
                        .debug_selector(move || format!("submenu-{}", level + 1))
                        // Arriving in it ends the wait to close it.
                        .on_hover(move |on, _, _| {
                            if *on {
                                highlight.turn.update(|t| *t += 1);
                            }
                        })
                        .child(list)
                        .child(highlight.note(move |places, bounds| {
                            places.panels.insert(level + 1, bounds);
                        })),
                );
            div().child(row).child(deferred(beside).with_priority(level + 2)).into_any_element()
        }))
        .into_any_element()
}

trait MenuRowExt: Styled + Sized {
    fn when_some_bg(self, bg: Option<gpui::Hsla>) -> Self {
        match bg {
            Some(bg) => self.bg(bg),
            None => self,
        }
    }
    fn when_selectable(self, selectable: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if selectable { f(self) } else { self }
    }
}
impl<T: Styled> MenuRowExt for T {}
