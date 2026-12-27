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
//! stateful widgets' entities in [`component_with`]'s setup, which gets the
//! window and app context. Re-exported as [`gpui_component`].

#![warn(missing_docs)]
use std::ops::RangeInclusive;

use gpui::{AppContext as _, Hsla, IntoElement, SharedString, Window};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::select::{SelectEvent, SelectState};
use gpui_component::slider::{SliderEvent, SliderState, SliderValue};
use gpui_component::{IndexPath, Root, ThemeMode};
use ripplet::reactive::{Signal, untrack};
use ripplet::ui::Theme;
use ripplet::{App, Component, component_with};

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

/// A gpui-component text input bound to `value`. See [`Input`].
pub fn input(value: Signal<String>) -> Input {
    Input { value, placeholder: None, masked: false, cleanable: false }
}

/// Builder returned by [`input`].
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
        let Input { value, placeholder, masked, cleanable } = self;
        component_with(move |window, cx| {
            let initial = value.get_untracked();
            let state = cx.new(|cx| {
                let mut s = InputState::new(window, cx).masked(masked);
                if let Some(p) = placeholder {
                    s = s.placeholder(p);
                }
                s.set_value(initial, window, cx);
                s
            });
            // Edits write the signal.
            let sub = cx.subscribe(&state, move |state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = state.read(cx).value();
                    if value.with_untracked(|v| v.as_str() != text.as_ref()) {
                        value.set(text.to_string());
                    }
                }
            });
            move |window: &mut Window, cx: &mut gpui::App| {
                let _ = &sub;
                // The signal's changes show in the field.
                let current = value.get();
                if state.read(cx).value().as_ref() != current {
                    state.update(cx, |s, cx| s.set_value(current, window, cx));
                }
                gpui_component::input::Input::new(&state).cleanable(cleanable)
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
        let Slider { value, range, step, vertical } = self;
        component_with(move |_, cx| {
            let state = cx.new(|_| {
                let mut s = SliderState::new()
                    .min(*range.start())
                    .max(*range.end())
                    .default_value(value.get_untracked());
                if let Some(step) = step {
                    s = s.step(step);
                }
                s
            });
            let sub = cx.subscribe(&state, move |_, event: &SliderEvent, _| {
                let (SliderEvent::Change(v) | SliderEvent::Release(v)) = event;
                let v = v.start();
                if untrack(|| value.get()) != v {
                    value.set(v);
                }
            });
            move |window: &mut Window, cx: &mut gpui::App| {
                let _ = &sub;
                let current = value.get();
                if state.read(cx).value() != SliderValue::Single(current) {
                    state.update(cx, |s, cx| s.set_value(current, window, cx));
                }
                let slider = gpui_component::slider::Slider::new(&state);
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
        let Select { value, options, searchable, placeholder } = self;
        component_with(move |window, cx| {
            let labels: Vec<SharedString> = options.iter().map(|(_, l)| l.clone()).collect();
            let index_of = {
                let options = options.clone();
                move |v: &T| options.iter().position(|(o, _)| o == v)
            };
            let selected = value.with_untracked(|v| index_of(v)).map(IndexPath::new);
            let state = cx.new(|cx| SelectState::new(labels, selected, window, cx).searchable(searchable));
            let sub = {
                let options = options.clone();
                cx.subscribe(&state, move |_, event: &SelectEvent<Vec<SharedString>>, _| {
                    let SelectEvent::Confirm(Some(label)) = event else { return };
                    if let Some((v, _)) = options.iter().find(|(_, l)| l == label)
                        && value.with_untracked(|cur| cur != v)
                    {
                        value.set(v.clone());
                    }
                })
            };
            move |window: &mut Window, cx: &mut gpui::App| {
                let _ = &sub;
                let want = value.with(|v| index_of(v));
                let have = state.read(cx).selected_index(cx).map(|i| i.row);
                if want != have {
                    state.update(cx, |s, cx| s.set_selected_index(want.map(IndexPath::new), window, cx));
                }
                let mut select = gpui_component::select::Select::new(&state);
                if let Some(p) = &placeholder {
                    select = select.placeholder(p.clone());
                }
                select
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
