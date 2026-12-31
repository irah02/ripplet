//! Property inspectors: a struct's fields as labelled editors.
//!
//! Derive [`Inspect`] next to [`Store`](macro@crate::Store), then show its store
//! with [`inspector`]:
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! #[derive(FieldStore, Inspect, Clone, PartialEq)]
//! struct Brush {
//!     #[inspect(min = 1.0, max = 500.0, suffix = "px")]
//!     size: f32,
//!     #[inspect(min = 0.0, max = 1.0, step = 0.01)]
//!     hardness: f32,
//!     color: Hsla,
//!     pressure: bool,
//!     #[inspect(skip)]
//!     cache: Vec<u8>,
//! }
//! # fn main() {
//! # let initial = Brush {
//! #     size: 1.0,
//! #     hardness: 0.5,
//! #     color: hsla(0.0, 0.0, 0.0, 1.0),
//! #     pressure: false,
//! #     cache: Vec::new(),
//! # };
//! let brush = field_store(initial);
//! inspector("brush", brush);   // in a render
//! # }
//! ```
//!
//! Each field's type picks its editor through [`Editable`]: numbers get a
//! number field (with a slider when they have both `min` and `max`), `bool`
//! a switch, `String` a text field, `Hsla` a swatch that opens a colour
//! picker, and enums that implement [`Choices`] a dropdown. Implement
//! `Editable` for your own types.
//!
//! Field options: `label = ".."` (default: the field name, "brush_size" →
//! "Brush size"), `min`, `max`, `step`, `suffix = ".."`, `section = ".."`
//! (groups rows under a heading), `skip`. A `#[store(nested)]` field shows
//! its own fields as a section.

use std::rc::Rc;

use gpui::{
    AnyElement, Div, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};
use ripplet_reactive::{Signal, effect, signal, untrack};

use crate::component::component;
use crate::ui::use_theme;

/// Options for one field's editor, from its `#[inspect(..)]` attribute.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct EditorOptions {
    /// The smallest value the editor accepts.
    pub min: Option<f64>,
    /// The largest value the editor accepts. With [`min`](Self::min), a number
    /// also gets a slider.
    pub max: Option<f64>,
    /// How much one step (arrow key, scrub increment) changes a number.
    pub step: Option<f64>,
    /// A unit shown after a number, such as `px` or `%`.
    pub suffix: Option<SharedString>,
}

impl EditorOptions {
    /// Sets [`min`](Self::min).
    pub fn min(mut self, v: f64) -> Self {
        self.min = Some(v);
        self
    }
    /// Sets [`max`](Self::max).
    pub fn max(mut self, v: f64) -> Self {
        self.max = Some(v);
        self
    }
    /// Sets [`step`](Self::step).
    pub fn step(mut self, v: f64) -> Self {
        self.step = Some(v);
        self
    }
    /// Sets [`suffix`](Self::suffix).
    pub fn suffix(mut self, s: impl Into<SharedString>) -> Self {
        self.suffix = Some(s.into());
        self
    }
}

/// A type with an editor for an inspector row.
pub trait Editable: Clone + PartialEq + 'static {
    /// The editor for `value`. `id` is unique within the window.
    fn editor(id: SharedString, value: Signal<Self>, options: &EditorOptions) -> AnyElement;
}

/// An enum (or any type) edited by picking one of a fixed set of values.
/// Implementing it makes the type [`Editable`] as a dropdown.
pub trait Choices: Clone + PartialEq + 'static {
    /// Every value, with its label.
    fn choices() -> Vec<(Self, SharedString)>;
}

impl<T: Choices> Editable for T {
    fn editor(id: SharedString, value: Signal<Self>, _: &EditorOptions) -> AnyElement {
        crate::controls::select(gpui::ElementId::Name(id), value, T::choices()).into_any_element()
    }
}

/// One row of an inspector.
#[derive(Clone)]
pub struct Property {
    /// The text in the row's label column.
    pub label: SharedString,
    /// The heading the row is grouped under, if any.
    pub section: Option<SharedString>,
    editor: Rc<dyn Fn() -> AnyElement>,
}

impl Property {
    /// A row with a custom editor, built on each render.
    pub fn new(label: impl Into<SharedString>, editor: impl Fn() -> AnyElement + 'static) -> Self {
        Property { label: label.into(), section: None, editor: Rc::new(editor) }
    }
    /// Puts the row under a section heading.
    pub fn section(mut self, section: impl Into<SharedString>) -> Self {
        self.section = Some(section.into());
        self
    }
    /// Puts the row in `section` unless it already has one.
    pub fn or_section(mut self, section: impl Into<SharedString>) -> Self {
        if self.section.is_none() {
            self.section = Some(section.into());
        }
        self
    }
}

/// A row editing `value` with its type's [`Editable`] editor.
pub fn property<T: Editable>(
    label: impl Into<SharedString>,
    id: impl Into<SharedString>,
    value: Signal<T>,
    options: EditorOptions,
) -> Property {
    let id = id.into();
    Property::new(label, move || T::editor(id.clone(), value, &options))
}

/// Something an [`inspector`] can show: implemented by `#[derive(Inspect)]`
/// for the generated store.
pub trait Inspect: Copy + 'static {
    /// The rows, with editor ids starting with `id`.
    fn properties(&self, id: &str) -> Vec<Property>;
}

/// Shows `target`'s properties as a two-column list of label and editor,
/// grouped by section.
pub fn inspector(id: impl Into<SharedString>, target: impl Inspect) -> Div {
    rows(target.properties(&id.into()))
}

/// Shows a list of properties as an inspector (for hand-built lists).
pub fn rows(properties: Vec<Property>) -> Div {
    let t = use_theme();
    let mut out = div().flex().flex_col().gap_2().text_size(t.scaled(14.));
    let mut section: Option<SharedString> = None;
    for p in properties {
        if p.section != section {
            if let Some(s) = &p.section {
                out = out.child(
                    div()
                        .pt_2()
                        .pb_1()
                        .border_b_1()
                        .border_color(t.border)
                        .font_weight(FontWeight::MEDIUM)
                        .child(s.clone()),
                );
            }
            section = p.section.clone();
        }
        out = out.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_h(t.scaled(30.))
                .child(div().w(px(96.)).flex_none().truncate().text_color(t.muted).child(p.label.clone()))
                .child(div().flex_1().min_w_0().child((p.editor)())),
        );
    }
    out
}

/// "brush_size" → "Brush size".
pub fn humanize(name: &str) -> String {
    let words = name.trim_start_matches("r#").replace('_', " ");
    let mut chars = words.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

// ---------------------------------------------------------------------------
// Editors
// ---------------------------------------------------------------------------

/// The decimals it takes to show every step.
fn digits_of(step: f32) -> usize {
    let whole = |digits: &usize| {
        let scaled = f64::from(step) * 10f64.powi(*digits as i32);
        (scaled - scaled.round()).abs() < 1e-3 * scaled.abs().max(1e-3)
    };
    (0..6).find(whole).unwrap_or(6)
}

fn number_editor(id: SharedString, value: Signal<f32>, options: &EditorOptions, integer: bool) -> AnyElement {
    let step = options.step.map(|s| s as f32).unwrap_or(if integer { 1. } else { 0.01 });
    let digits = if integer { 0 } else { digits_of(step) };
    let mut field = crate::widgets::number_field(SharedString::from(format!("{id}-n")), value)
        .step(step)
        .precision(digits);
    if let Some(s) = &options.suffix {
        field = field.suffix(s.clone());
    }
    let (min, max) = (options.min.map(|v| v as f32), options.max.map(|v| v as f32));
    if let (Some(lo), Some(hi)) = (min, max) {
        field = field.range(lo, hi);
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().child(crate::widgets::slider(id, value, lo..=hi).step(step)))
            .child(div().w(px(84.)).flex_none().child(field))
            .into_any_element()
    } else {
        field.range(min.unwrap_or(f32::MIN), max.unwrap_or(f32::MAX)).into_any_element()
    }
}

impl Editable for f32 {
    fn editor(id: SharedString, value: Signal<Self>, options: &EditorOptions) -> AnyElement {
        number_editor(id, value, options, false)
    }
}

/// Edits a number of another type through an `f32` signal kept in sync.
fn proxied<T: Clone + PartialEq + 'static>(
    id: SharedString,
    value: Signal<T>,
    options: &EditorOptions,
    integer: bool,
    to: fn(&T) -> f32,
    from: fn(f32) -> T,
) -> AnyElement {
    let options = options.clone();
    let key = id.clone();
    component(move || {
        let proxy = signal(value.with_untracked(to));
        effect(move || {
            let v = value.with(to);
            untrack(|| {
                if proxy.get() != v {
                    proxy.set(v);
                }
            });
        });
        effect(move || {
            let p = proxy.get();
            untrack(|| {
                // Only for an edit: the proxy is an `f32`, so writing back what
                // it merely shows would round an `f64` or a large integer.
                if !p.is_nan() && value.with(to) != p {
                    value.set(from(p));
                    // What the type can't hold (-1 in a `u8`) must not go on
                    // being shown.
                    let held = value.with(to);
                    if held != p {
                        proxy.set(held);
                    }
                }
            });
        });
        let id = id.clone();
        let options = options.clone();
        move |_, _| number_editor(id.clone(), proxy, &options, integer)
    })
    .key(SharedString::from(format!("proxy-{key}")))
    .into_any_element()
}

macro_rules! editable_number {
    ($($t:ty => $integer:expr),* $(,)?) => {$(
        impl Editable for $t {
            fn editor(id: SharedString, value: Signal<Self>, options: &EditorOptions) -> AnyElement {
                proxied(id, value, options, $integer, |v| *v as f32, |f| {
                    if $integer { f.round() as $t } else { f as $t }
                })
            }
        }
    )*};
}
editable_number!(f64 => false, i8 => true, i16 => true, i32 => true, i64 => true, u8 => true, u16 => true, u32 => true, u64 => true, usize => true);

impl Editable for bool {
    fn editor(id: SharedString, value: Signal<Self>, _: &EditorOptions) -> AnyElement {
        crate::controls::switch(gpui::ElementId::Name(id), value).into_any_element()
    }
}

impl Editable for String {
    fn editor(_id: SharedString, value: Signal<Self>, _: &EditorOptions) -> AnyElement {
        crate::input::text_input(value).into_any_element()
    }
}

impl Editable for Hsla {
    fn editor(id: SharedString, value: Signal<Self>, _: &EditorOptions) -> AnyElement {
        let key = id.clone();
        component(move || {
            let open = signal(false);
            let id = id.clone();
            move |_, _| {
                let t = use_theme();
                let c = value.get();
                let trigger = div()
                    .id(gpui::ElementId::Name(SharedString::from(format!("{id}-swatch"))))
                    .debug_selector({
                        let s = format!("{id}-swatch");
                        move || s.clone()
                    })
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .on_click(move |_, _, _| open.update(|o| *o = !*o))
                    .child(div().w(px(36.)).h(px(18.)).rounded_sm().border_1().border_color(t.border).bg(c))
                    .child(div().text_color(t.muted).child(crate::widgets::to_hex(c)));
                let picker_id = SharedString::from(format!("{id}-picker"));
                crate::menu::popover(SharedString::from(format!("{id}-pop")), open, trigger, move || {
                    div().p_2().child(crate::widgets::color_picker(picker_id.clone(), value))
                })
                .into_any_element()
            }
        })
        .key(SharedString::from(format!("color-{key}")))
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::digits_of;

    #[test]
    fn a_number_shows_every_step() {
        for (step, digits) in
            [(1., 0), (5., 0), (0.5, 1), (0.1, 1), (0.25, 2), (0.01, 2), (0.001, 3), (1.5, 1)]
        {
            assert_eq!(digits_of(step), digits, "{step}");
        }
    }
}
