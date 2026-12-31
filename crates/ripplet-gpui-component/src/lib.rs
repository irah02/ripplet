//! Use [gpui-component](https://crates.io/crates/gpui-component) widgets in
//! a [Ripplet](https://docs.rs/ripplet) app, bound to signals.
//!
//! gpui-component (part of GPUI Kit) is a large styled widget library for
//! GPUI: tables, date pickers, code editors, docks, charts and more. Both
//! build on the same GPUI 0.3, so its widgets render inside Ripplet
//! components. This crate does the wiring:
//!
//! - [`install`] initialises gpui-component, gives it Ripplet's theme
//!   colours, registers its icons, and wraps each window in its `Root`
//!   (which hosts its dialogs, sheets, notifications and tooltips).
//! - [`input`], [`slider`], [`select`], [`switch`] and [`checkbox`] bind a
//!   widget to a [`Signal`], both ways: the widget shows the signal's value,
//!   and edits write it back. Its other options are the widget's own.
//!
//! ```no_run
//! use ripplet::prelude::*;
//! use ripplet_gpui_component as gc;
//!
//! fn main() {
//!     gc::install(App::new("Demo")).run(|| {
//!         component(|| {
//!             let name = signal(String::new());
//!             let volume = signal(0.5f32);
//!             move |_, _| {
//!                 div()
//!                     .child(gc::input(name).placeholder("Your name"))
//!                     .child(gc::slider(volume, 0.0..=1.0).step(0.01))
//!                     .child(format!("Hello, {}", name.get()))
//!             }
//!         })
//!     });
//! }
//! ```
//!
//! Anything else from gpui-component works too: use it directly in a
//! render (`gpui_component::button::Button::new("ok")`), and create
//! stateful widgets' entities in [`ripplet::component_with`]'s setup, which gets the
//! window and app context. Re-exported as [`gpui_component`].

#![warn(missing_docs)]
use std::ops::RangeInclusive;

use gpui::{AppContext as _, Hsla, IntoElement, SharedString, Window};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::select::{SelectEvent, SelectState};
use gpui_component::slider::{SliderEvent, SliderState, SliderValue};
use gpui_component::{IndexPath, Root, ThemeMode};
use ripplet::reactive::Signal;
use ripplet::ui::Theme;
use ripplet::{App, Component, component_props};

pub use gpui_component;

/// Sets an app up for gpui-component: initialises it on start with the
/// app's theme, registers its icon assets (after the app's own), and wraps
/// every window in gpui-component's `Root`.
pub fn install(app: App) -> App {
    app.extra_assets(gpui_component_assets())
        .on_start(|theme, cx| {
            gpui_component::init(cx);
            sync_theme(theme, cx);
        })
        .wrap_windows(|view, window, cx| cx.new(|cx| Root::new(view, window, cx)).into())
}

fn gpui_component_assets() -> impl gpui::AssetSource {
    gpui_kit_assets::Assets
}

/// Gives gpui-component Ripplet's colours: its light or dark base theme
/// (by the background's lightness), with the background, text, borders,
/// accent, focus ring and danger colours taken from `theme`. [`install`]
/// calls it at start; call it again after switching Ripplet's theme.
pub fn sync_theme(theme: &Theme, cx: &mut gpui::App) {
    let dark = theme.background.l < 0.5;
    gpui_component::Theme::change(if dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
    // `update` (not `global_mut`) re-derives the component tokens from the
    // colours and passes them on to gpui-base.
    gpui_component::Theme::update(cx, |gc_theme| apply_colors(theme, dark, &mut gc_theme.colors));
    cx.refresh_windows();
}

fn apply_colors(theme: &Theme, dark: bool, c: &mut gpui_component::ThemeColor) {
    let hover = |color: Hsla| {
        let mut h = color;
        h.l = if dark { (h.l + 0.06).min(1.) } else { (h.l - 0.06).max(0.) };
        h
    };
    c.background = theme.background;
    c.foreground = theme.text;
    c.border = theme.border;
    c.input = theme.border;
    c.ring = theme.focus;
    c.muted = theme.surface;
    c.muted_foreground = theme.muted;
    c.popover = theme.surface;
    c.popover_foreground = theme.text;
    c.secondary = theme.surface;
    c.secondary_foreground = theme.text;
    c.secondary_hover = hover(theme.surface);
    c.secondary_active = hover(hover(theme.surface));
    c.accent = hover(theme.surface);
    c.accent_foreground = theme.text;
    c.primary = theme.accent;
    c.primary_foreground = theme.accent_text;
    c.primary_hover = hover(theme.accent);
    c.primary_active = hover(hover(theme.accent));
    c.button_primary = theme.accent;
    c.button_primary_foreground = theme.accent_text;
    c.button_primary_hover = hover(theme.accent);
    c.button_primary_active = hover(hover(theme.accent));
    c.danger = theme.danger;
    c.button_danger = theme.danger;
    c.slider_bar = theme.accent;
    c.slider_thumb = theme.accent;
    c.switch = theme.accent;
    c.progress_bar = theme.accent;
    c.selection = theme.accent.opacity(0.35);
    c.caret = theme.text;
    c.link = theme.accent;
    c.list = theme.background;
    c.list_hover = hover(theme.surface);
    c.list_active = theme.accent.opacity(0.2);
    c.list_active_border = theme.accent;
    c.table = theme.background;
    c.table_head = theme.surface;
    c.table_hover = hover(theme.surface);
    c.table_active = theme.accent.opacity(0.2);
    c.table_active_border = theme.accent;
    c.table_row_border = theme.border;
    c.tab_bar = theme.surface;
    c.tab = theme.surface;
    c.tab_active = theme.background;
    c.tab_foreground = theme.muted;
    c.tab_active_foreground = theme.text;
    c.title_bar = theme.surface;
    c.title_bar_border = theme.border;
    c.sidebar = theme.surface;
    c.sidebar_border = theme.border;
    c.sidebar_foreground = theme.text;
    c.status_bar = theme.surface;
    c.status_bar_border = theme.border;
    c.scrollbar_thumb = theme.border;
}

// ---------------------------------------------------------------------------
// Bound widgets
// ---------------------------------------------------------------------------

/// The signal a widget writes. None once either is gone: an event can still
/// come from a widget that was just taken away.
fn bound<P: 'static, T: 'static>(props: Signal<P>, value: impl Fn(&P) -> Signal<T>) -> Option<Signal<T>> {
    if !props.is_alive() {
        return None;
    }
    Some(props.with_untracked(value)).filter(Signal::is_alive)
}

/// A gpui-component text input bound to `value`. See [`Input`].
pub fn input(value: Signal<String>) -> Input {
    Input { value, placeholder: None, masked: false, cleanable: false }
}

/// Builder returned by [`input`].
#[derive(Clone, PartialEq)]
pub struct Input {
    value: Signal<String>,
    placeholder: Option<SharedString>,
    masked: bool,
    cleanable: bool,
}

impl Input {
    /// Grey text shown while the field is empty.
    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = Some(text.into());
        self
    }
    /// Hides the text, for passwords.
    pub fn masked(mut self) -> Self {
        self.masked = true;
        self
    }
    /// Shows a button that clears the field.
    pub fn cleanable(mut self) -> Self {
        self.cleanable = true;
        self
    }
}

impl IntoElement for Input {
    type Element = <Component as IntoElement>::Element;

    #[track_caller]
    fn into_element(self) -> Self::Element {
        component_props(self, |props| {
            // Made in the first render, which has the window.
            let mut made = None;
            let mut shown = None;
            move |window: &mut Window, cx: &mut gpui::App| {
                let Input { value, placeholder, masked, cleanable } = props.get();
                let current = value.get();
                let (state, _) = made.get_or_insert_with(|| {
                    let state = cx.new(|cx| InputState::new(window, cx));
                    // Edits write the signal.
                    let sub = cx.subscribe(&state, move |state, event: &InputEvent, cx| {
                        let Some(value) = bound(props, |p| p.value) else { return };
                        if matches!(event, InputEvent::Change) {
                            let text = state.read(cx).value();
                            if value.with_untracked(|v| v.as_str() != text.as_ref()) {
                                value.set(text.to_string());
                            }
                        }
                    });
                    (state, sub)
                });
                // The signal's changes show in the field, and so do new options.
                let options = Some((placeholder.unwrap_or_default(), masked));
                if shown != options {
                    let (placeholder, masked) = options.clone().unwrap_or_default();
                    state.update(cx, |s, cx| {
                        s.set_placeholder(placeholder, window, cx);
                        s.set_masked(masked, window, cx);
                    });
                    shown = options;
                }
                if state.read(cx).value().as_ref() != current {
                    state.update(cx, |s, cx| s.set_value(current, window, cx));
                }
                gpui_component::input::Input::new(state).cleanable(cleanable)
            }
        })
        .into_element()
    }
}

/// A gpui-component slider bound to `value`, over `range`. See [`Slider`].
pub fn slider(value: Signal<f32>, range: RangeInclusive<f32>) -> Slider {
    Slider { value, range, step: None, vertical: false }
}

/// Builder returned by [`slider`].
#[derive(Clone, PartialEq)]
pub struct Slider {
    value: Signal<f32>,
    range: RangeInclusive<f32>,
    step: Option<f32>,
    vertical: bool,
}

impl Slider {
    /// Snaps the value to multiples of `step`.
    pub fn step(mut self, step: f32) -> Self {
        self.step = Some(step);
        self
    }
    /// Lays the slider out top to bottom instead of left to right.
    pub fn vertical(mut self) -> Self {
        self.vertical = true;
        self
    }
}

impl IntoElement for Slider {
    type Element = <Component as IntoElement>::Element;

    #[track_caller]
    fn into_element(self) -> Self::Element {
        component_props(self, |props| {
            let mut made = None;
            let mut shown = None;
            move |window: &mut Window, cx: &mut gpui::App| {
                let Slider { value, range, step, vertical } = props.get();
                let current = value.get();
                let (state, _) = made.get_or_insert_with(|| {
                    let state = cx.new(|_| SliderState::new().default_value(*range.start()));
                    let sub = cx.subscribe(&state, move |_, event: &SliderEvent, _| {
                        let Some(value) = bound(props, |p| p.value) else { return };
                        let (SliderEvent::Change(v) | SliderEvent::Release(v)) = event;
                        value.set(v.start());
                    });
                    (state, sub)
                });
                // gpui-component's own default step is 1, whatever the range.
                let step = step.unwrap_or_else(|| (range.end() - range.start()).abs() / 100.);
                let options = Some((range, step));
                if shown != options {
                    if let Some((range, step)) = options.clone() {
                        state.update(cx, |s, cx| {
                            s.set_min(*range.start(), window, cx);
                            s.set_max(*range.end(), window, cx);
                            s.set_step(step, window, cx);
                        });
                    }
                    shown = options;
                }
                // NaN has no place on the slider, and never equals what it shows.
                if current.is_finite() && state.read(cx).value() != SliderValue::Single(current) {
                    state.update(cx, |s, cx| s.set_value(current, window, cx));
                }
                let slider = gpui_component::slider::Slider::new(state);
                if vertical { slider.vertical() } else { slider.horizontal() }
            }
        })
        .into_element()
    }
}

/// A gpui-component dropdown choosing `value` among `options` (value,
/// label). Labels must be unique. See [`Select`].
pub fn select<T: Clone + PartialEq + 'static>(
    value: Signal<T>,
    options: Vec<(T, SharedString)>,
) -> Select<T> {
    Select { value, options, searchable: false, placeholder: None }
}

/// Builder returned by [`select`].
#[derive(Clone, PartialEq)]
pub struct Select<T: 'static> {
    value: Signal<T>,
    options: Vec<(T, SharedString)>,
    searchable: bool,
    placeholder: Option<SharedString>,
}

impl<T: Clone + PartialEq + 'static> Select<T> {
    /// Adds a search field to the menu.
    pub fn searchable(mut self) -> Self {
        self.searchable = true;
        self
    }
    /// Text shown while nothing is selected.
    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = Some(text.into());
        self
    }
}

impl<T: Clone + PartialEq + 'static> IntoElement for Select<T> {
    type Element = <Component as IntoElement>::Element;

    #[track_caller]
    fn into_element(self) -> Self::Element {
        component_props(self, |props| {
            let mut made = None;
            let mut shown = Vec::new();
            move |window: &mut Window, cx: &mut gpui::App| {
                let Select { value, options, searchable, placeholder } = props.get();
                let want = value.with(|v| options.iter().position(|(o, _)| o == v));
                let labels: Vec<SharedString> = options.into_iter().map(|(_, l)| l).collect();
                // The search field can't be added or taken away later.
                if made.as_ref().is_some_and(|(_, _, had)| *had != searchable) {
                    made = None;
                }
                let (state, _, _) = made.get_or_insert_with(|| {
                    let selected = want.map(IndexPath::new);
                    let state = cx.new(|cx| {
                        SelectState::new(labels.clone(), selected, window, cx).searchable(searchable)
                    });
                    let sub = cx.subscribe(&state, move |_, event: &SelectEvent<Vec<SharedString>>, _| {
                        let SelectEvent::Confirm(Some(label)) = event else { return };
                        let Some(value) = bound(props, |p| p.value) else { return };
                        let chosen = props.with_untracked(|p| {
                            p.options.iter().find(|(_, l)| l == label).map(|(v, _)| v.clone())
                        });
                        if let Some(chosen) = chosen {
                            value.set(chosen);
                        }
                    });
                    shown.clone_from(&labels);
                    (state, sub, searchable)
                });
                let relabelled = shown != labels;
                if relabelled {
                    shown.clone_from(&labels);
                    state.update(cx, |s, cx| s.set_items(labels, window, cx));
                }
                // What was chosen, not `selected_index`: that is the open menu's
                // highlight, which the arrow keys move.
                let chosen = state.read(cx).selected_value();
                if relabelled || chosen != want.and_then(|i| shown.get(i)) {
                    state.update(cx, |s, cx| s.set_selected_index(want.map(IndexPath::new), window, cx));
                }
                let select = gpui_component::select::Select::new(state);
                match placeholder {
                    Some(text) => select.placeholder(text),
                    None => select,
                }
            }
        })
        .into_element()
    }
}

/// A gpui-component switch bound to `on`. Call it in a render; chain the
/// switch's own options (`.label(..)`, `.tooltip(..)`).
pub fn switch(id: impl Into<gpui::ElementId>, on: Signal<bool>) -> gpui_component::switch::Switch {
    gpui_component::switch::Switch::new(id).checked(on.get()).on_click(move |checked, _, _| on.set(*checked))
}

/// A gpui-component checkbox bound to `checked`. Call it in a render;
/// chain the checkbox's own options (`.label(..)`).
pub fn checkbox(id: impl Into<gpui::ElementId>, checked: Signal<bool>) -> gpui_component::checkbox::Checkbox {
    gpui_component::checkbox::Checkbox::new(id)
        .checked(checked.get())
        .on_click(move |value, _, _| checked.set(*value))
}

/// The code in the book, compiled as doc tests.
#[cfg(doctest)]
#[doc = include_str!("../../../docs/book/src/gpui-component.md")]
mod book {}
