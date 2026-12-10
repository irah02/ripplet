//! Floating UI: [`tooltip`], [`popover`], [`menu`] and [`context_menu`].
//!
//! ```ignore
//! // A hint on hover:
//! ui::button("save", "Save", Variant::Primary).tooltip(tooltip("Save (Ctrl+S)"))
//!
//! // A dropdown menu:
//! let open = signal(false);
//! menu("more", open, ui::button("more", "⋯", Variant::Ghost), move || vec![
//!     MenuItem::new("Rename", move || rename()).hint("F2"),
//!     MenuItem::separator(),
//!     MenuItem::new("Delete", move || delete()).danger(),
//! ])
//!
//! // Right-click anywhere on a row:
//! context_menu(("row", id), row_element, move || vec![MenuItem::new("Copy", copy)])
//! ```

use std::rc::Rc;

use gpui::{
    AnyElement, AnyView, App, AppContext, ElementId, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, Render, SharedString, StatefulInteractiveElement, Styled, Window, anchored,
    deferred, div, px,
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
            .rounded(px(4.))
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
        move |_: &mut Window, _: &mut App| {
            let (trigger, content) = props.with(|p| (p.trigger.borrow_mut().take(), p.content.clone()));
            let t = use_theme();
            div().flex().flex_col().children(trigger).when_open(open.get(), || {
                deferred(
                    anchored().snap_to_window_with_margin(px(8.)).child(
                        panel(&t)
                            .id(ElementId::NamedChild(std::sync::Arc::new(id.clone()), "panel".into()))
                            .mt_1()
                            .on_mouse_down_out(move |_, _, _| open.set(false))
                            .child(untrack(|| content())),
                    ),
                )
                .with_priority(1)
            })
        }
    })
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
        .rounded_md()
        .border_1()
        .border_color(t.border)
        .bg(t.surface)
        .text_color(t.text)
        .text_sm()
        .shadow_lg()
}

trait WhenOpen: ParentElement + Sized {
    fn when_open<E: IntoElement>(mut self, open: bool, f: impl FnOnce() -> E) -> Self {
        if open {
            self.extend(std::iter::once(f().into_any_element()));
        }
        self
    }
}
impl<T: ParentElement> WhenOpen for T {}

// ===========================================================================
// Menus
// ===========================================================================

/// One entry of a [`menu`] or [`context_menu`].
#[derive(Clone)]
pub struct MenuItem {
    label: SharedString,
    hint: Option<SharedString>,
    action: Option<Rc<dyn Fn()>>,
    disabled: bool,
    danger: bool,
}

impl MenuItem {
    /// An item that runs `action` and closes the menu when chosen.
    pub fn new(label: impl Into<SharedString>, action: impl Fn() + 'static) -> Self {
        MenuItem {
            label: label.into(),
            hint: None,
            action: Some(Rc::new(action)),
            disabled: false,
            danger: false,
        }
    }

    /// A divider line between groups of items.
    pub fn separator() -> Self {
        MenuItem { label: SharedString::default(), hint: None, action: None, disabled: true, danger: false }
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

    fn is_separator(&self) -> bool {
        self.action.is_none()
    }

    fn selectable(&self) -> bool {
        !self.disabled && !self.is_separator()
    }
}

/// A dropdown menu below `trigger`, open while `open` is true. Arrow keys
/// move the highlight, Enter chooses, Escape or a click outside closes.
/// `items` is called each time the menu renders, so it can depend on state.
#[track_caller]
pub fn menu<T: IntoElement>(
    id: impl Into<ElementId>,
    open: Signal<bool>,
    trigger: T,
    items: impl Fn() -> Vec<MenuItem> + 'static,
) -> Component {
    let highlight = MenuHighlight::new();
    let items: Rc<dyn Fn() -> Vec<MenuItem>> = Rc::new(items);
    highlight.install_keys(open, items.clone());
    let list = move || menu_list(open, highlight, &items());
    popover(id, open, trigger, list)
}

/// Shows a menu at the pointer when `child` is right-clicked.
#[track_caller]
pub fn context_menu(
    id: impl Into<ElementId>,
    child: impl IntoElement,
    items: impl Fn() -> Vec<MenuItem> + 'static,
) -> Component {
    let props = Panel {
        trigger: Rc::new(std::cell::RefCell::new(Some(child.into_any_element()))),
        content: Rc::new(|| div().into_any_element()),
    };
    let id = id.into();
    let items: Rc<dyn Fn() -> Vec<MenuItem>> = Rc::new(items);
    Component::with_props(std::panic::Location::caller(), props, move |props, _, _| {
        let at: Signal<Option<Point<Pixels>>> = signal(None);
        let open = signal(false);
        let highlight = MenuHighlight::new();
        highlight.install_keys(open, items.clone());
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
            let child = props.with(|p| p.trigger.borrow_mut().take());
            let t = use_theme();
            let menu = at.get().map(|position| {
                let list = untrack(|| menu_list(open, highlight, &items()));
                deferred(
                    anchored().position(position).snap_to_window_with_margin(px(8.)).child(
                        panel(&t)
                            .id(ElementId::NamedChild(std::sync::Arc::new(id.clone()), "menu".into()))
                            .on_mouse_down_out(move |_, _, _| open.set(false))
                            .child(list),
                    ),
                )
                .with_priority(1)
            });
            div()
                .id(ElementId::NamedChild(std::sync::Arc::new(id.clone()), "target".into()))
                .on_mouse_down(MouseButton::Right, move |event, _, _| {
                    highlight.reset();
                    at.set(Some(event.position));
                    open.set(true);
                })
                .children(child)
                .children(menu)
        }
    })
}

/// The highlighted row of an open menu, driven by the arrow keys.
#[derive(Clone, Copy)]
struct MenuHighlight(Signal<Option<usize>>);

impl MenuHighlight {
    fn new() -> Self {
        MenuHighlight(signal(None))
    }

    fn reset(&self) {
        self.0.set(None);
    }

    fn install_keys(self, open: Signal<bool>, items: Rc<dyn Fn() -> Vec<MenuItem>>) {
        let list = items.clone();
        let step = move |forward: bool| {
            let list = list();
            let n = list.len();
            if n == 0 {
                return;
            }
            let mut i = self.0.get_untracked().unwrap_or(if forward { n - 1 } else { 0 });
            for _ in 0..n {
                i = if forward { (i + 1) % n } else { (i + n - 1) % n };
                if list[i].selectable() {
                    self.0.set(Some(i));
                    return;
                }
            }
        };
        let (down, up) = (step.clone(), step);
        shortcut_when("down", move || open.get(), move |_, _| down(true));
        shortcut_when("up", move || open.get(), move |_, _| up(false));
        shortcut_when(
            "enter",
            move || open.get() && self.0.get_untracked().is_some(),
            move |_, _| {
                let list = items();
                let chosen = self.0.get_untracked().and_then(|i| list.get(i)).filter(|i| i.selectable());
                if let Some(action) = chosen.and_then(|i| i.action.clone()) {
                    open.set(false);
                    action();
                }
            },
        );
        ripplet_reactive::watch(
            move || open.get(),
            move |o, _| {
                if !*o {
                    self.0.set(None)
                }
            },
            false,
        );
    }
}

fn menu_list(open: Signal<bool>, highlight: MenuHighlight, items: &[MenuItem]) -> AnyElement {
    let t = use_theme();
    let current = highlight.0.get();
    div()
        .id("ripplet-menu")
        .role(gpui::Role::Menu)
        .flex()
        .flex_col()
        .children(items.iter().enumerate().map(|(i, item)| {
            if item.is_separator() {
                return div().my_1().h(px(1.)).bg(t.border).into_any_element();
            }
            let active = current == Some(i) && item.selectable();
            let action = item.action.clone().filter(|_| item.selectable());
            let fg = if item.disabled {
                t.muted.opacity(0.6)
            } else if item.danger {
                t.danger
            } else {
                t.text
            };
            div()
                .id(("ripplet-menu-item", i))
                .role(gpui::Role::MenuItem)
                .aria_label(item.label.clone())
                .debug_selector({
                    let label = item.label.clone();
                    move || format!("menu-item-{label}")
                })
                .px_2()
                .h(px(28.))
                .flex()
                .items_center()
                .justify_between()
                .gap_6()
                .rounded(px(4.))
                .text_color(fg)
                .when_some_bg(active.then_some(t.border))
                .when_selectable(item.selectable(), move |d| {
                    d.cursor_pointer()
                        .hover(move |s| s.bg(t.border.opacity(0.7)))
                        .on_hover(move |hovered, _, _| {
                            if *hovered {
                                highlight.0.set(Some(i));
                            }
                        })
                        .on_click(move |_, _, _| {
                            open.set(false);
                            if let Some(action) = &action {
                                action();
                            }
                        })
                })
                .child(item.label.clone())
                .children(item.hint.clone().map(|h| div().text_xs().text_color(t.muted).child(h)))
                .into_any_element()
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
