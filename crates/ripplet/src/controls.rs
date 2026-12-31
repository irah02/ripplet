//! Form controls bound to signals: [`checkbox`], [`switch`], [`segmented`],
//! [`select`], plus the [`field`] layout (label, control, error message).
//!
//! Like [`crate::text_input`], each takes a `Signal` and keeps it in sync,
//! so there are no change handlers to write. Every control is findable in
//! tests by its id (`debug_selector`); dropdown items as `<id>-item-<n>` and
//! segmented options as `<id>-opt-<n>`.
//!
//! Every control works from the keyboard and reports its role and state to
//! screen readers:
//!
//! | Control | Keys |
//! |---|---|
//! | `checkbox`, `switch` | Tab to reach, Space or Enter to toggle |
//! | `segmented` | One Tab stop; arrows move the selection, Home and End jump to the ends |
//! | `select` | Arrows step the value while closed; Space or Enter opens, arrows move, Space or Enter picks, Escape closes |
//!
//! A `switch` has no visible label; give it one for screen readers with
//! `.aria_label("…")`.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # #[derive(Clone, Copy, PartialEq)]
//! # enum Size {
//! #     S,
//! #     M,
//! #     L,
//! # }
//! # fn main() {
//! let agree = signal(false);
//! let size = signal(Size::M);
//! div()
//!     .child(checkbox("agree", agree, "I agree to the terms"))
//!     .child(segmented("size", size, [(Size::S, "S"), (Size::M, "M"), (Size::L, "L")]));
//! # }
//! ```

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Role, SharedString, Stateful, StatefulInteractiveElement, Styled, Toggled, Window,
    anchored, deferred, div, px,
};
use ripplet_reactive::{Signal, signal};

use crate::component::Component;
use crate::focus::focus_ring;
use crate::shortcut::shortcut_when;
use crate::ui::use_theme;

/// A checkbox with a label. Clicking the label toggles it too.
pub fn checkbox(
    id: impl Into<ElementId>,
    checked: Signal<bool>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    let t = use_theme();
    let on = checked.get();
    let id = id.into();
    let selector = id.to_string();
    let label = label.into();
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .focusable()
        .tab_stop(true)
        .role(Role::CheckBox)
        .aria_label(label.clone())
        .aria_toggled(toggled(on))
        .focus_visible(move |s| focus_ring(s, &t))
        .rounded(t.corner(4.))
        .flex()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .on_click(move |_, _, _| checked.update(|c| *c = !*c))
        .child(
            div()
                .size(px(18.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(t.corner(4.))
                .border_1()
                .border_color(if on { t.accent } else { t.border })
                .bg(if on { t.accent } else { gpui::transparent_black() })
                .text_color(t.accent_text)
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .when_some_child(on.then_some("✓")),
        )
        .child(label)
}

fn toggled(on: bool) -> Toggled {
    if on { Toggled::True } else { Toggled::False }
}

/// An on/off toggle switch.
pub fn switch(id: impl Into<ElementId>, on: Signal<bool>) -> Stateful<Div> {
    let t = use_theme();
    let value = on.get();
    let id = id.into();
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .focusable()
        .tab_stop(true)
        .role(Role::Switch)
        .aria_toggled(toggled(value))
        .focus_visible(move |s| focus_ring(s, &t))
        .w(px(38.))
        .h(px(22.))
        .p(px(2.))
        .flex()
        .when_flag(value, |d| d.justify_end())
        .rounded_full()
        .bg(if value { t.accent } else { t.border })
        .cursor_pointer()
        .on_click(move |_, _, _| on.update(|v| *v = !*v))
        .child(div().size(px(18.)).rounded_full().bg(gpui::white()))
}

/// A row of mutually exclusive options (a radio group drawn as buttons).
///
/// It is one Tab stop: the arrow keys move the selection, Home and End jump
/// to the first and last option.
pub fn segmented<T: Clone + PartialEq + 'static>(
    id: impl Into<ElementId>,
    value: Signal<T>,
    options: impl IntoIterator<Item = (T, impl Into<SharedString>)>,
) -> Stateful<Div> {
    let t = use_theme();
    let current = value.get();
    let id = id.into();
    let options: Vec<(T, SharedString)> = options.into_iter().map(|(v, l)| (v, l.into())).collect();
    let values: Vec<T> = options.iter().map(|(v, _)| v.clone()).collect();
    let count = options.len();
    let selector = id.to_string();
    div()
        .id(id.clone())
        .debug_selector(move || selector.clone())
        .focusable()
        .tab_stop(true)
        .role(Role::RadioGroup)
        .focus_visible(move |s| focus_ring(s, &t))
        .on_key_down(move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
            let at = values.iter().position(|v| *v == value.get_untracked());
            if let Some(next) = arrow_target(&event.keystroke.key, at, values.len(), false) {
                value.set(values[next].clone());
                window.prevent_default();
                cx.stop_propagation();
            }
        })
        .flex()
        .p(px(2.))
        .gap(px(2.))
        .rounded(t.corner(6.))
        .bg(t.surface)
        .border_1()
        .border_color(t.border)
        .children(options.into_iter().enumerate().map(|(i, (option, label))| {
            let selected = option == current;
            let selector = format!("{id}-opt-{i}");
            div()
                .id(ElementId::NamedChild(id.clone().into(), format!("opt-{i}").into()))
                .debug_selector(move || selector.clone())
                .role(Role::RadioButton)
                .aria_label(label.clone())
                .aria_toggled(toggled(selected))
                .aria_position_in_set(i + 1)
                .aria_size_of_set(count)
                .px_3()
                .py_1()
                .rounded(t.corner(4.))
                .text_size(use_theme().scaled(14.))
                .cursor_pointer()
                .when_flag(selected, |d| d.bg(t.accent).text_color(t.accent_text))
                .when_flag(!selected, |d| d.hover(move |s| s.bg(t.border)))
                .on_click(move |_, _, _| value.set(option.clone()))
                .child(label)
        }))
}

/// The index an arrow, Home or End key moves to, if the key is one of
/// them. `vertical` lists use only up and down.
fn arrow_target(key: &str, at: Option<usize>, len: usize, vertical: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let last = len - 1;
    match (key, at) {
        ("home", _) => Some(0),
        ("end", _) => Some(last),
        ("down", None) | ("right", None) if !vertical || key == "down" => Some(0),
        ("up", None) | ("left", None) if !vertical || key == "up" => Some(last),
        ("down", Some(i)) => Some((i + 1).min(last)),
        ("up", Some(i)) => Some(i.saturating_sub(1)),
        ("right", Some(i)) if !vertical => Some((i + 1).min(last)),
        ("left", Some(i)) if !vertical => Some(i.saturating_sub(1)),
        _ => None,
    }
}

/// A dropdown. The popup floats above everything and closes on pick,
/// outside click or Escape.
///
/// From the keyboard: while closed, the arrows (and Home and End) step the
/// value; Space or Enter opens it. While open, the arrows move the
/// highlight, Space or Enter picks it, Escape closes without picking.
///
/// Screen readers say the value. What it is a value *of* they can only know
/// from a [`field`] around it, or from [`aria_label`](Select::aria_label).
#[track_caller]
pub fn select<T: Clone + PartialEq + 'static>(
    id: impl Into<ElementId>,
    value: Signal<T>,
    options: Vec<(T, SharedString)>,
) -> Select<T> {
    let location = std::panic::Location::caller();
    Select { id: id.into(), value, options, name: SharedString::default(), location }
}

/// A dropdown, from [`select`].
pub struct Select<T: 'static> {
    id: ElementId,
    value: Signal<T>,
    options: Vec<(T, SharedString)>,
    name: SharedString,
    location: &'static std::panic::Location<'static>,
}

impl<T: Clone + PartialEq + 'static> Select<T> {
    /// What the dropdown chooses, for screen readers: "Page size".
    pub fn aria_label(mut self, name: impl Into<SharedString>) -> Self {
        self.name = name.into();
        self
    }

    /// Turns it into a [`Component`], e.g. to give it a key or cache it.
    pub fn into_component(self) -> Component {
        // What a parent's re-render can change is a prop.
        dropdown(self.location, self.id, self.value, (self.options, self.name))
    }
}

impl<T: Clone + PartialEq + 'static> IntoElement for Select<T> {
    type Element = <Component as IntoElement>::Element;

    fn into_element(self) -> Self::Element {
        self.into_component().into_element()
    }
}

fn dropdown<T: Clone + PartialEq + 'static>(
    location: &'static std::panic::Location<'static>,
    id: ElementId,
    value: Signal<T>,
    props: (Vec<(T, SharedString)>, SharedString),
) -> Component {
    let key = id.clone();
    Component::with_props(location, props, move |props, _, _| {
        let open = signal(false);
        // The option the keyboard (or pointer) is on while the list is open.
        let highlight = signal(0usize);
        let current_index =
            move || props.with_untracked(|(o, _)| o.iter().position(|(v, _)| *v == value.get_untracked()));
        let pick = move |i: usize| {
            if let Some(v) = props.with_untracked(|(o, _)| o.get(i).map(|(v, _)| v.clone())) {
                value.set(v);
            }
            open.set(false);
        };
        shortcut_when("escape", move || open.get(), move |_, _| open.set(false));
        let press = crate::menu::Press::watch(open);
        let scroll = gpui::ScrollHandle::new();

        move |window: &mut Window, _: &mut App| {
            let t = use_theme();
            let (options, name) = props.get();
            let name = if name.is_empty() { crate::labelled::current().unwrap_or_default() } else { name };
            let current = value.get();
            let is_open = open.get();
            let lit = highlight.get();
            let label =
                options.iter().find(|(v, _)| *v == current).map(|(_, l)| l.clone()).unwrap_or_default();
            let len = options.len();
            let show = {
                let scroll = scroll.clone();
                move || {
                    let at = current_index().unwrap_or(0);
                    highlight.set(at);
                    open.set(true);
                    scroll.scroll_to_item(at);
                }
            };
            let (show_too, reach) = (show.clone(), scroll.clone());
            let mut root = press.over(div(), open).child(
                div()
                    .id(id.clone())
                    .debug_selector({
                        let selector = id.to_string();
                        move || selector.clone()
                    })
                    .focusable()
                    .tab_stop(true)
                    .role(Role::ComboBox)
                    .aria_expanded(is_open)
                    .aria_value(label.clone())
                    .when_flag(!name.is_empty(), |d| d.aria_label(name.clone()))
                    .focus_visible(move |s| focus_ring(s, &t))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .min_w(px(160.))
                    .px_3()
                    .py_1p5()
                    .rounded(t.corner(6.))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.surface)
                    .text_size(use_theme().scaled(14.))
                    .cursor_pointer()
                    .on_click(move |event: &ClickEvent, _, _| {
                        if !open.get_untracked() {
                            show();
                        } else if event.is_keyboard() {
                            pick(highlight.get_untracked());
                        } else {
                            open.set(false);
                        }
                    })
                    // Tab goes on, and the list doesn't stay behind.
                    .capture_action(move |_: &crate::focus::FocusNext, _, _| open.set(false))
                    .capture_action(move |_: &crate::focus::FocusPrev, _, _| open.set(false))
                    .on_key_down(move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                        let key = event.keystroke.key.as_str();
                        let handled = if open.get_untracked() {
                            match arrow_target(key, Some(highlight.get_untracked()), len, true) {
                                Some(i) => {
                                    highlight.set(i);
                                    reach.scroll_to_item(i);
                                    true
                                }
                                None => false,
                            }
                        } else if event.keystroke.modifiers.alt && key == "down" {
                            show_too();
                            true
                        } else {
                            match arrow_target(key, current_index(), len, false) {
                                Some(i) => {
                                    pick(i);
                                    true
                                }
                                None => false,
                            }
                        };
                        if handled {
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    })
                    .child(label)
                    .child(div().text_color(t.muted).child(if is_open { "▴" } else { "▾" })),
            );
            if is_open {
                let items = options.iter().enumerate().map(|(i, (option, label))| {
                    let selected = *option == current;
                    let selector = format!("{id}-item-{i}");
                    div()
                        .id(ElementId::NamedChild(id.clone().into(), format!("item-{i}").into()))
                        .debug_selector(move || selector.clone())
                        .role(Role::ListBoxOption)
                        .aria_label(label.clone())
                        .aria_selected(selected)
                        .aria_position_in_set(i + 1)
                        .aria_size_of_set(len)
                        .flex_none()
                        .px_3()
                        .py_1p5()
                        .rounded(t.corner(4.))
                        .text_size(use_theme().scaled(14.))
                        .cursor_pointer()
                        .when_flag(selected, |d| d.text_color(t.accent))
                        .when_flag(i == lit, |d| d.bg(t.border))
                        .on_hover(move |hovered, _, _| {
                            if *hovered {
                                highlight.set(i);
                            }
                        })
                        .on_click(move |_, _, _| pick(i))
                        .child(label.clone())
                        .into_any_element()
                });
                // Above a dialog it may be in; one too long for the window scrolls.
                let popup = deferred(
                    anchored().snap_to_window_with_margin(px(8.)).child(
                        div()
                            .id(ElementId::NamedChild(id.clone().into(), "popup".into()))
                            .role(Role::ListBox)
                            .when_flag(!name.is_empty(), |d| d.aria_label(name.clone()))
                            .occlude()
                            .mt_1()
                            .min_w(px(160.))
                            .max_h((window.viewport_size().height - px(24.)).min(px(360.)))
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .p_1()
                            .flex()
                            .flex_col()
                            .rounded(t.corner(6.))
                            .border_1()
                            .border_color(t.border)
                            .bg(t.surface)
                            .shadow_lg()
                            .on_mouse_down_out(press.outside(open, |_| false))
                            .children(items.collect::<Vec<AnyElement>>()),
                    ),
                );
                root = root.child(popup.with_priority(1));
            }
            root
        }
    })
    .key(key)
}

/// Lays out a labelled form field with an optional error message under it.
/// An empty label is omitted. A text field, select or slider in it is called
/// by the label for screen readers, and the error is read when it appears.
pub fn field(label: impl Into<SharedString>, control: impl IntoElement, error: Option<SharedString>) -> Div {
    let label = label.into();
    let control = crate::labelled(label.clone(), control);
    div()
        .flex()
        .flex_col()
        .gap_1()
        .when_some_child(
            (!label.is_empty()).then(|| {
                div().text_size(use_theme().scaled(14.)).font_weight(FontWeight::MEDIUM).child(label)
            }),
        )
        .child(control)
        .when_some_child(error.map(|e| {
            crate::component::component_props(e, |error| {
                move |_, _| {
                    let (t, error) = (use_theme(), error.get());
                    div()
                        .id("ripplet-field-error")
                        .role(Role::Alert)
                        .aria_label(error.clone())
                        .a11y_synthetic_children(|tree| {
                            tree.parent_node().set_live(gpui::accesskit::Live::Polite)
                        })
                        .text_xs()
                        .text_color(t.danger)
                        .child(error)
                }
            })
        }))
}

/// Small conditional-styling helpers (GPUI's `FluentBuilder` equivalents,
/// kept local so the controls read top to bottom).
trait When: Sized {
    fn when_flag(self, condition: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if condition { f(self) } else { self }
    }
}
impl<T> When for T {}

trait WhenChild: ParentElement + Sized {
    fn when_some_child(mut self, child: Option<impl IntoElement>) -> Self {
        if let Some(child) = child {
            self.extend(std::iter::once(child.into_any_element()));
        }
        self
    }
}
impl<T: ParentElement> WhenChild for T {}
