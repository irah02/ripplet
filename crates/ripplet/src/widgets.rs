//! Controls for creative and pro tools, bound to signals like the
//! [`controls`](crate::controls): [`slider`], [`number_field`] (drag to
//! scrub), [`color_picker`], [`curves`] and [`gradient_editor`].
//!
//! Each can record its edits in an [`UndoHistory`] with `.history(h, label)`:
//! a whole drag becomes one undo step. The history must `track` the signal
//! (as for any undoable change).
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # struct Brush {
//! #     size: Signal<f32>,
//! #     color: Signal<Hsla>,
//! # }
//! # struct Layer {
//! #     opacity: Signal<f32>,
//! # }
//! # fn main() {
//! # let brush = Brush { size: signal(100.0), color: signal(hsla(0.0, 0.0, 0.0, 1.0)) };
//! # let layer = Layer { opacity: signal(1.0) };
//! # let history = UndoHistory::new();
//! # let _ = history.track(brush.size);
//! # let _ = history.track(brush.color);
//! # let _ = history.track(layer.opacity);
//! div()
//!     .child(number_field("size", brush.size).label("Size").range(1., 500.).suffix("px"))
//!     .child(slider("opacity", layer.opacity, 0.0..=1.0).history(history, "Opacity"))
//!     .child(color_picker("color", brush.color).history(history, "Brush colour"));
//! # }
//! ```

use std::cell::Cell;
use std::ops::RangeInclusive;
use std::panic::Location;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Hsla, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, PathBuilder, Rgba,
    SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, fill, hsla, linear_color_stop,
    linear_gradient, point, px, size,
};
use ripplet_reactive::{Signal, effect, signal, untrack};

use crate::component::Component;
use crate::focus::focus_ring;
use crate::history::UndoHistory;
use crate::input::{self, text_input};
use crate::pointer::{DragEvent, DragPhase, drag_area};
use crate::ui::use_theme;

/// Where a control records its edits.
#[derive(Clone)]
pub(crate) struct Recorder(pub(crate) Option<(UndoHistory, SharedString)>);

impl Recorder {
    pub(crate) fn edit(&self, key: &str, f: impl FnOnce()) {
        match &self.0 {
            Some((h, label)) => h.transact_merging(SharedString::from(key.to_owned()), label.clone(), f),
            None => f(),
        }
    }
    pub(crate) fn end(&self) {
        if let Some((h, _)) = &self.0 {
            h.seal();
        }
    }
}

fn snap(v: f32, step: f32, range: &RangeInclusive<f32>) -> f32 {
    let v = if step > 0. { (v / step).round() * step } else { v };
    let (a, b) = (*range.start(), *range.end());
    v.clamp(a.min(b), a.max(b))
}

// ===========================================================================
// Slider
// ===========================================================================

/// A horizontal slider for `value` in `range`. Drag the track, or focus it
/// and use the arrow keys (Shift for bigger steps), Home and End.
pub fn slider(id: impl Into<SharedString>, value: Signal<f32>, range: RangeInclusive<f32>) -> Slider {
    Slider {
        id: id.into(),
        value,
        range,
        step: 0.,
        recorder: Recorder(None),
        name: None,
        spoken: None,
        theme: use_theme(),
    }
}

/// Builder returned by [`slider`].
#[derive(IntoElement)]
pub struct Slider {
    id: SharedString,
    value: Signal<f32>,
    range: RangeInclusive<f32>,
    step: f32,
    recorder: Recorder,
    name: Option<SharedString>,
    spoken: Option<SharedString>,
    /// Read when built: `render` runs later, outside the component.
    theme: crate::ui::Theme,
}

impl Slider {
    /// Rounds values to multiples of `step`.
    pub fn step(mut self, step: f32) -> Self {
        self.step = step;
        self
    }
    /// What it sets, for screen readers: "Volume". Without it, they say the
    /// label of a [`field`](crate::field) or [`labelled`](crate::labelled)
    /// around it.
    pub fn aria_label(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }
    /// The value as screen readers say it, where the bare number would not
    /// do: "50 percent", "1 minute 20".
    pub fn aria_value(mut self, value: impl Into<SharedString>) -> Self {
        self.spoken = Some(value.into());
        self
    }
    /// Records each drag (or key press) as an undo step.
    pub fn history(mut self, history: UndoHistory, label: impl Into<SharedString>) -> Self {
        self.recorder = Recorder(Some((history, label.into())));
        self
    }
}

/// Half the width of a slider's knob. The track starts and ends this far
/// inside, so the knob never covers what is beside the slider.
const KNOB: f32 = 7.;

impl gpui::RenderOnce for Slider {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let Slider { id, value, range, step, recorder, name, spoken, theme: t } = self;
        let name = name.or_else(crate::labelled::current);
        let (lo, hi) = (*range.start(), *range.end());
        let fraction = ((value.get() - lo) / (hi - lo).max(f32::EPSILON)).clamp(0., 1.);
        let key_step = if step > 0. { step } else { (hi - lo) / 100. };
        let (r1, r2) = (recorder.clone(), recorder);
        let (range1, range2) = (range.clone(), range);
        let key = id.to_string();
        let key2 = key.clone();
        // By a screen reader's own commands.
        let nudge = |by: f32| {
            let (recorder, range, key) = (r2.clone(), range2.clone(), key.clone());
            move |_: Option<&gpui::accesskit::ActionData>, _: &mut Window, _: &mut App| {
                let next = value.get_untracked() + by;
                recorder.edit(&key, || value.set(snap(next, step, &range)));
                recorder.end();
            }
        };
        let (more, less) = (nudge(key_step), nudge(-key_step));
        let selector = id.to_string();
        drag_area(gpui::ElementId::Name(id.clone()), move |e: &DragEvent, _, _| {
            if e.phase == DragPhase::End {
                r1.end();
                return;
            }
            let track = (f32::from(e.bounds.size.width) - 2. * KNOB).max(1.);
            let fx = ((f32::from(e.local.x) - KNOB) / track).clamp(0., 1.);
            r1.edit(&key, || value.set(snap(lo + fx * (hi - lo), step, &range1)));
        })
        .debug_selector(move || selector.clone())
        .focusable()
        .tab_stop(true)
        .role(gpui::Role::Slider)
        .when_some(name, |d, name| d.aria_label(name))
        .when_some(spoken, |d, spoken| d.aria_value(spoken))
        .aria_numeric_value(f64::from(value.get()))
        .aria_min_numeric_value(f64::from(lo))
        .aria_max_numeric_value(f64::from(hi))
        .aria_numeric_value_step(f64::from(key_step))
        .on_a11y_action(gpui::AccessibleAction::Increment, more)
        .on_a11y_action(gpui::AccessibleAction::Decrement, less)
        .focus_visible(move |s| focus_ring(s, &t))
        .on_key_down(move |e: &KeyDownEvent, window, cx| {
            let k = &e.keystroke;
            let big = if k.modifiers.shift { 10. } else { 1. };
            let current = value.get_untracked();
            let next = match k.key.as_str() {
                "left" | "down" => current - key_step * big,
                "right" | "up" => current + key_step * big,
                "home" => lo,
                "end" => hi,
                _ => return,
            };
            r2.edit(&key2, || value.set(snap(next, step, &range2)));
            r2.end();
            window.prevent_default();
            cx.stop_propagation();
        })
        .h(px(20.))
        .w_full()
        .px(px(KNOB))
        .flex()
        .items_center()
        .cursor_pointer()
        .child(
            div()
                .relative()
                .w_full()
                .h(px(4.))
                .rounded_full()
                .bg(t.border)
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .h_full()
                        .rounded_full()
                        .bg(t.accent)
                        .w(gpui::relative(fraction)),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(-5.))
                        .left(gpui::relative(fraction))
                        .ml(px(-KNOB))
                        .size(px(2. * KNOB))
                        .rounded_full()
                        .bg(t.text)
                        .border_2()
                        .border_color(t.accent),
                ),
        )
    }
}

// ===========================================================================
// Number field
// ===========================================================================

/// A numeric field: drag its label left/right to scrub the value (Shift ×10,
/// Alt ÷10), type into it, or use ↑/↓ while it's focused (Shift ×10).
pub fn number_field(id: impl Into<SharedString>, value: Signal<f32>) -> NumberField {
    NumberField {
        id: id.into(),
        value,
        look: NumberLook {
            range: f32::MIN..=f32::MAX,
            step: 1.,
            precision: 0,
            label: None,
            name: None,
            suffix: None,
        },
        recorder: Recorder(None),
    }
}

/// Builder returned by [`number_field`].
pub struct NumberField {
    id: SharedString,
    value: Signal<f32>,
    look: NumberLook,
    recorder: Recorder,
}

/// What a later render of the parent can change.
#[derive(Clone, PartialEq)]
struct NumberLook {
    range: RangeInclusive<f32>,
    step: f32,
    precision: usize,
    label: Option<SharedString>,
    name: Option<SharedString>,
    suffix: Option<SharedString>,
}

impl NumberLook {
    fn text(&self, v: f32) -> String {
        format!("{v:.0$}", self.precision)
    }

    fn within(&self, v: f32) -> f32 {
        v.clamp(*self.range.start(), *self.range.end())
    }
}

impl NumberField {
    /// Limits the value to `min..=max`.
    pub fn range(mut self, min: f32, max: f32) -> Self {
        self.look.range = min.min(max)..=max.max(min);
        self
    }
    /// The change per pixel dragged and per arrow key.
    pub fn step(mut self, step: f32) -> Self {
        self.look.step = step;
        self
    }
    /// Decimal places shown.
    pub fn precision(mut self, digits: usize) -> Self {
        self.look.precision = digits;
        self
    }
    /// The draggable label on the left ("W", "Size").
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.look.label = Some(label.into());
        self
    }
    /// What it sets, for screen readers, where the label is too short to
    /// say it: "Width" for "W".
    pub fn aria_label(mut self, name: impl Into<SharedString>) -> Self {
        self.look.name = Some(name.into());
        self
    }
    /// A unit shown after the value ("px", "%").
    pub fn suffix(mut self, suffix: impl Into<SharedString>) -> Self {
        self.look.suffix = Some(suffix.into());
        self
    }
    /// Makes each edit (a drag, an arrow-key run, a typed value) one step in
    /// `history`, labelled `label`.
    pub fn history(mut self, history: UndoHistory, label: impl Into<SharedString>) -> Self {
        self.recorder = Recorder(Some((history, label.into())));
        self
    }
}

impl IntoElement for NumberField {
    type Element = <Component as IntoElement>::Element;

    fn into_element(self) -> Self::Element {
        let NumberField { id, value, look, recorder } = self;
        let key = id.clone();
        Component::with_props(Location::caller(), look, move |look, _, _| {
            let format = move |v: f32| look.with_untracked(|l| l.text(v));
            let text = signal(format(value.get_untracked()));
            // The value the typed text stands for. It differs from the text
            // when that is out of range: "1" on the way to "12" in 5..=50.
            let typed_as = Rc::new(Cell::new(None::<f32>));
            // Shows the value once typing is over, whatever was typed.
            // What is typed next is another step to undo.
            let show = move || {
                let v = value.get_untracked();
                if text.get_untracked().trim().parse::<f32>().ok() != Some(v) {
                    text.set(format(v));
                }
            };
            let finish = {
                let recorder = recorder.clone();
                move || {
                    show();
                    recorder.end();
                }
            };
            // Typing commits valid numbers as you go...
            {
                let (recorder, id) = (recorder.clone(), id.to_string());
                let typed_as = typed_as.clone();
                effect(move || {
                    let typed = text.get();
                    // Text that only shows the value isn't an edit; committing it
                    // would round the value to the decimals shown.
                    if typed == format(value.get_untracked()) {
                        return;
                    }
                    if let Ok(v) = typed.trim().parse::<f32>()
                        && v.is_finite()
                    {
                        let v = look.with_untracked(|l| l.within(v));
                        typed_as.set(Some(v));
                        if untrack(|| value.get()) != v {
                            untrack(|| recorder.edit(&id, || value.set(v)));
                        }
                    }
                });
            }
            // ...and the text follows changes made elsewhere.
            effect(move || {
                let v = value.get();
                if typed_as.get() == Some(v) {
                    return;
                }
                typed_as.set(None);
                let shown = untrack(|| text.get());
                if shown.trim().parse::<f32>().ok() != Some(v) {
                    untrack(|| text.set(format(v)));
                }
            });
            move |_, _| {
                let t = use_theme();
                let NumberLook { step, label, name, suffix, .. } = look.get();
                let r1 = recorder.clone();
                let k1 = id.to_string();
                // The text field takes the arrows for its cursor: they are
                // caught before it. A run of them is one step to undo.
                let arrow = {
                    let (recorder, key) = (recorder.clone(), format!("{id}-arrows"));
                    Rc::new(move |by: f32, cx: &mut App| {
                        let v = look.with_untracked(|l| l.within(value.get_untracked() + by * l.step));
                        recorder.edit(&key, || value.set(v));
                        show();
                        cx.stop_propagation();
                    })
                };
                let (up, down, more, less) = (arrow.clone(), arrow.clone(), arrow.clone(), arrow);
                let scrub_selector = format!("{id}-scrub");
                let handle = drag_area(
                    gpui::ElementId::Name(format!("{id}-scrub").into()),
                    move |e: &DragEvent, _, _| match e.phase {
                        DragPhase::End => r1.end(),
                        DragPhase::Move => {
                            let mul = if e.modifiers.shift {
                                10.
                            } else if e.modifiers.alt {
                                0.1
                            } else {
                                1.
                            };
                            let v = value.get_untracked() + f32::from(e.delta.x) * step * mul;
                            r1.edit(&k1, || value.set(look.with_untracked(|l| l.within(v))));
                        }
                        _ => {}
                    },
                )
                .debug_selector(move || scrub_selector.clone())
                .cursor(gpui::CursorStyle::ResizeLeftRight)
                .px_2()
                .h_full()
                .flex()
                .items_center()
                .text_xs()
                .text_color(t.muted)
                .child(label.clone().unwrap_or_else(|| "↔".into()));
                div()
                    .id(gpui::ElementId::Name(format!("{id}-number").into()))
                    .capture_action(move |_: &input::Up, _, cx| up(1., cx))
                    .capture_action(move |_: &input::Down, _, cx| down(-1., cx))
                    .capture_action(move |_: &input::SelectUp, _, cx| more(10., cx))
                    .capture_action(move |_: &input::SelectDown, _, cx| less(-10., cx))
                    .flex()
                    .items_center()
                    .h(use_theme().scaled(36.))
                    .rounded(t.corner(6.))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.surface)
                    .overflow_hidden()
                    .child(handle)
                    .child(
                        div().flex_1().min_w_0().pl_1().child(
                            text_input(text)
                                .aria_label(name.clone().or_else(|| label.clone()).unwrap_or_default())
                                .bare()
                                .on_submit({
                                    let finish = finish.clone();
                                    move |_| finish()
                                })
                                .on_blur({
                                    let finish = finish.clone();
                                    move |_| finish()
                                }),
                        ),
                    )
                    .when_some(suffix.clone(), |d, s| {
                        d.child(div().pr_2().text_xs().text_color(t.muted).child(s))
                    })
            }
        })
        .key(gpui::ElementId::Name(key))
        .into_element()
    }
}

// ===========================================================================
// Colour
// ===========================================================================

/// HSV (all 0..=1) to GPUI's HSLA.
pub fn hsv_to_hsla(h: f32, s: f32, v: f32, a: f32) -> Hsla {
    let l = v * (1. - s / 2.);
    let sl = if l <= 0. || l >= 1. { 0. } else { (v - l) / l.min(1. - l) };
    hsla(h, sl, l, a)
}

/// GPUI's HSLA to HSV (h, s, v), all 0..=1.
pub fn hsla_to_hsv(c: Hsla) -> (f32, f32, f32) {
    let v = c.l + c.s * c.l.min(1. - c.l);
    let s = if v <= 0. { 0. } else { 2. * (1. - c.l / v) };
    (c.h, s, v)
}

/// `#rrggbb` (or `#rrggbbaa` when not opaque).
pub fn to_hex(c: Hsla) -> String {
    let Rgba { r, g, b, a } = c.to_rgb();
    let byte = |x: f32| (x.clamp(0., 1.) * 255.).round() as u8;
    if a >= 0.999 {
        format!("#{:02x}{:02x}{:02x}", byte(r), byte(g), byte(b))
    } else {
        format!("#{:02x}{:02x}{:02x}{:02x}", byte(r), byte(g), byte(b), byte(a))
    }
}

/// Parses `#rgb`, `#rrggbb` or `#rrggbbaa` (the `#` is optional).
pub fn parse_hex(text: &str) -> Option<Hsla> {
    let hex = text.trim().trim_start_matches('#');
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digits = |s: &str| u8::from_str_radix(s, 16).ok().map(|v| v as f32 / 255.);
    let (r, g, b, a) = match hex.len() {
        3 => {
            let d = |i: usize| digits(&hex[i..=i].repeat(2));
            (d(0)?, d(1)?, d(2)?, 1.)
        }
        6 | 8 => (
            digits(&hex[0..2])?,
            digits(&hex[2..4])?,
            digits(&hex[4..6])?,
            if hex.len() == 8 { digits(&hex[6..8])? } else { 1. },
        ),
        _ => return None,
    };
    Some(Rgba { r, g, b, a }.into())
}

/// A colour picker: a saturation/brightness field, hue and alpha strips, and
/// a hex field.
pub fn color_picker(id: impl Into<SharedString>, color: Signal<Hsla>) -> ColorPicker {
    ColorPicker { id: id.into(), color, alpha: true, recorder: Recorder(None) }
}

/// Builder returned by [`color_picker`].
pub struct ColorPicker {
    id: SharedString,
    color: Signal<Hsla>,
    alpha: bool,
    recorder: Recorder,
}

impl ColorPicker {
    /// Hides the alpha strip (colours stay opaque).
    pub fn no_alpha(mut self) -> Self {
        self.alpha = false;
        self
    }
    /// Makes each drag or hex edit one step in `history`, labelled `label`.
    pub fn history(mut self, history: UndoHistory, label: impl Into<SharedString>) -> Self {
        self.recorder = Recorder(Some((history, label.into())));
        self
    }
}

const HUES: [f32; 7] = [0., 1. / 6., 2. / 6., 3. / 6., 4. / 6., 5. / 6., 1.];

fn close(a: Hsla, b: Hsla) -> bool {
    let (x, y) = (a.to_rgb(), b.to_rgb());
    (x.r - y.r).abs() < 0.002
        && (x.g - y.g).abs() < 0.002
        && (x.b - y.b).abs() < 0.002
        && (x.a - y.a).abs() < 0.002
}

impl IntoElement for ColorPicker {
    type Element = <Component as IntoElement>::Element;

    fn into_element(self) -> Self::Element {
        let ColorPicker { id, color, alpha, recorder } = self;
        let key = id.clone();
        Component::with_props(Location::caller(), alpha, move |alpha, _, _| {
            // HSV kept separately: hue survives grey and black.
            let (h0, s0, v0) = hsla_to_hsv(color.get_untracked());
            let hsv = signal((h0, s0, v0));
            let hex = signal(to_hex(color.get_untracked()));
            effect(move || {
                let c = color.get();
                untrack(|| {
                    let (h, s, v) = hsv.get();
                    if !close(hsv_to_hsla(h, s, v, c.a), c) {
                        let (nh, ns, nv) = hsla_to_hsv(c);
                        hsv.set((if ns < 0.001 || nv < 0.001 { h } else { nh }, ns, nv));
                    }
                    if parse_hex(&hex.get()).is_none_or(|p| !close(p, c)) {
                        hex.set(to_hex(c));
                    }
                });
            });
            let set_hex = {
                let (recorder, id) = (recorder.clone(), id.to_string());
                move || {
                    if let Some(c) = parse_hex(&hex.get_untracked()) {
                        let c = if alpha.get_untracked() { c } else { Hsla { a: 1., ..c } };
                        if !close(color.get_untracked(), c) {
                            recorder.edit(&id, || color.set(c));
                        }
                    }
                }
            };
            // Three digits are a colour too, but also the start of a longer
            // one: that they are all is known once the field is left.
            {
                let set_hex = set_hex.clone();
                effect(move || {
                    let digits = hex.with(|h| h.trim().trim_start_matches('#').len());
                    if digits >= 6 {
                        untrack(&set_hex);
                    }
                });
            }
            let leave = {
                let recorder = recorder.clone();
                Rc::new(move || {
                    set_hex();
                    recorder.end();
                    let shown = to_hex(color.get_untracked());
                    if hex.get_untracked() != shown {
                        hex.set(shown);
                    }
                })
            };
            let set_hsv = {
                let (recorder, id) = (recorder.clone(), id.to_string());
                Rc::new(move |h: f32, s: f32, v: f32| {
                    hsv.set((h, s, v));
                    let a = color.get_untracked().a;
                    recorder.edit(&id, || color.set(hsv_to_hsla(h, s, v, a)));
                })
            };
            move |_, _| {
                let t = use_theme();
                let (h, s, v) = hsv.get();
                let current = color.get();
                let pure = hsv_to_hsla(h, 1., 1., 1.);
                let (r1, r2, r3) = (recorder.clone(), recorder.clone(), recorder.clone());
                let (set1, set2) = (set_hsv.clone(), set_hsv.clone());
                let key_a = id.to_string();
                let field = drag_area(gpui::ElementId::Name(format!("{id}-sv").into()), move |e, _, _| {
                    if e.phase == DragPhase::End {
                        return r1.end();
                    }
                    let (fx, fy) = e.fraction();
                    let (h, _, _) = hsv.get_untracked();
                    set1(h, fx, 1. - fy);
                })
                .debug_selector({
                    let s = format!("{id}-sv");
                    move || s.clone()
                })
                .w_full()
                .h(px(150.))
                .rounded(t.corner(6.))
                .overflow_hidden()
                .bg(pure)
                .cursor_crosshair()
                .child(div().absolute().size_full().bg(linear_gradient(
                    90.,
                    linear_color_stop(hsla(0., 0., 1., 1.), 0.),
                    linear_color_stop(hsla(0., 0., 1., 0.), 1.),
                )))
                .child(div().absolute().size_full().bg(linear_gradient(
                    180.,
                    linear_color_stop(hsla(0., 0., 0., 0.), 0.),
                    linear_color_stop(hsla(0., 0., 0., 1.), 1.),
                )))
                .child(
                    div()
                        .absolute()
                        .left(gpui::relative(s))
                        .top(gpui::relative(1. - v))
                        .ml(px(-6.))
                        .mt(px(-6.))
                        .size(px(12.))
                        .rounded_full()
                        .border_2()
                        .border_color(hsla(0., 0., 1., 1.))
                        .shadow_sm(),
                );
                let hue = drag_area(gpui::ElementId::Name(format!("{id}-hue").into()), move |e, _, _| {
                    if e.phase == DragPhase::End {
                        return r2.end();
                    }
                    let (_, s, v) = hsv.get_untracked();
                    set2(e.fraction().0.min(0.9999), s, v);
                })
                .debug_selector({
                    let s = format!("{id}-hue");
                    move || s.clone()
                })
                .w_full()
                .h(px(12.))
                .rounded_full()
                .overflow_hidden()
                .flex()
                .children(HUES.windows(2).map(|w| {
                    div().flex_1().h_full().bg(linear_gradient(
                        90.,
                        linear_color_stop(hsla(w[0], 1., 0.5, 1.), 0.),
                        linear_color_stop(hsla(w[1] % 1., 1., 0.5, 1.), 1.),
                    ))
                }))
                .child(marker(h));
                let alpha_strip = alpha.get().then(|| {
                    drag_area(gpui::ElementId::Name(format!("{id}-alpha").into()), move |e, _, _| {
                        if e.phase == DragPhase::End {
                            return r3.end();
                        }
                        let a = e.fraction().0;
                        r3.edit(&key_a, || color.update(|c| c.a = a));
                    })
                    .w_full()
                    .h(px(12.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(checker())
                    .child(div().absolute().size_full().bg(linear_gradient(
                        90.,
                        linear_color_stop(Hsla { a: 0., ..current }, 0.),
                        linear_color_stop(Hsla { a: 1., ..current }, 1.),
                    )))
                    .child(marker(current.a))
                });
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .w(px(232.))
                    .child(field)
                    .child(hue)
                    .children(alpha_strip)
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .size(px(28.))
                                    .rounded(t.corner(6.))
                                    .border_1()
                                    .border_color(t.border)
                                    .bg(checker())
                                    .child(div().size_full().rounded(t.corner(6.)).bg(current)),
                            )
                            .child(
                                div().flex_1().child(
                                    text_input(hex)
                                        .aria_label(crate::i18n::tr("Hex colour"))
                                        .on_submit({
                                            let leave = leave.clone();
                                            move |_| leave()
                                        })
                                        .on_blur({
                                            let leave = leave.clone();
                                            move |_| leave()
                                        }),
                                ),
                            ),
                    )
            }
        })
        .key(gpui::ElementId::Name(key))
        .into_element()
    }
}

fn marker(fraction: f32) -> gpui::Div {
    div()
        .absolute()
        .top_0()
        .left(gpui::relative(fraction))
        .ml(px(-3.))
        .w(px(6.))
        .h_full()
        .rounded_sm()
        .border_1()
        .border_color(hsla(0., 0., 0., 0.6))
        .bg(hsla(0., 0., 1., 0.9))
}

/// A neutral background that shows transparency.
fn checker() -> Hsla {
    hsla(0., 0., 0.75, 1.)
}

// ===========================================================================
// Curves
// ===========================================================================

/// Evaluates a tone curve through `points` (x and y in 0..=1, sorted by x)
/// at `x`, with monotone cubic interpolation: no overshoot between points.
/// An empty curve is the identity.
pub fn curve_eval(points: &[(f32, f32)], x: f32) -> f32 {
    let n = points.len();
    match n {
        0 => return x,
        1 => return points[0].1,
        _ => {}
    }
    if x <= points[0].0 {
        return points[0].1;
    }
    if x >= points[n - 1].0 {
        return points[n - 1].1;
    }
    // Fritsch–Carlson tangents.
    let d: Vec<f32> = points.windows(2).map(|w| (w[1].1 - w[0].1) / (w[1].0 - w[0].0).max(1e-6)).collect();
    let mut m = vec![0f32; n];
    m[0] = d[0];
    m[n - 1] = d[n - 2];
    for i in 1..n - 1 {
        m[i] = if d[i - 1] * d[i] <= 0. { 0. } else { (d[i - 1] + d[i]) / 2. };
    }
    for i in 0..n - 1 {
        if d[i] == 0. {
            m[i] = 0.;
            m[i + 1] = 0.;
        } else {
            let (a, b) = (m[i] / d[i], m[i + 1] / d[i]);
            let s = a * a + b * b;
            if s > 9. {
                let tau = 3. / s.sqrt();
                m[i] = tau * a * d[i];
                m[i + 1] = tau * b * d[i];
            }
        }
    }
    let i = points.windows(2).position(|w| x < w[1].0).unwrap_or(n - 2);
    let (x0, y0, x1, y1) = (points[i].0, points[i].1, points[i + 1].0, points[i + 1].1);
    let h = x1 - x0;
    let t = (x - x0) / h;
    let (t2, t3) = (t * t, t * t * t);
    let y = (2. * t3 - 3. * t2 + 1.) * y0
        + (t3 - 2. * t2 + t) * h * m[i]
        + (-2. * t3 + 3. * t2) * y1
        + (t3 - t2) * h * m[i + 1];
    y.clamp(0., 1.)
}

/// A tone-curve editor for points in 0..=1. Drag a point to move it; press
/// on the curve to add one; drag an inner point out of the box to remove
/// it. The end points move only vertically.
///
/// From the keyboard: ←/→ choose a point, ↑/↓ raise and lower it (Shift
/// ×10), Alt with ←/→ moves it along, Enter adds one after it and Delete
/// removes it.
pub fn curves(id: impl Into<SharedString>, points: Signal<Vec<(f32, f32)>>) -> Curves {
    Curves { id: id.into(), points, recorder: Recorder(None), color: None, histogram: None, size: 220. }
}

/// Builder returned by [`curves`].
pub struct Curves {
    id: SharedString,
    points: Signal<Vec<(f32, f32)>>,
    recorder: Recorder,
    color: Option<Hsla>,
    histogram: Option<Rc<dyn Fn() -> Vec<u32>>>,
    size: f32,
}

impl Curves {
    /// Shows a histogram behind the curve: `bins` (usually 256 counts, dark
    /// to light) is called on each render, so it can read signals.
    pub fn histogram(mut self, bins: impl Fn() -> Vec<u32> + 'static) -> Self {
        self.histogram = Some(Rc::new(bins));
        self
    }
    /// The editor's width and height in pixels (default 220).
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
    /// Makes each point drag, add or remove one step in `history`, labelled `label`.
    pub fn history(mut self, history: UndoHistory, label: impl Into<SharedString>) -> Self {
        self.recorder = Recorder(Some((history, label.into())));
        self
    }
    /// The curve's colour (e.g. red for a red-channel curve).
    pub fn color(mut self, color: impl Into<Hsla>) -> Self {
        self.color = Some(color.into());
        self
    }
}

/// Gives a curve with fewer than two points its ends, without changing it.
fn with_ends(points: &mut Vec<(f32, f32)>) {
    *points = match points[..] {
        [(_, y)] => vec![(0., y), (1., y)],
        _ => vec![(0., 0.), (1., 1.)],
    };
}

type Points = Vec<(f32, f32)>;

/// What the keys do in a curve editor.
fn curve_keys(
    key: String,
    points: Signal<Vec<(f32, f32)>>,
    chosen: Signal<usize>,
    recorder: Recorder,
) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
    move |e, window, cx| {
        let pressed = &e.keystroke;
        let by = if pressed.modifiers.shift { 0.1 } else { 0.01 };
        let all = points.get_untracked();
        let last = all.len().max(2) - 1;
        let at = chosen.get_untracked().min(last);
        let change = |f: &mut dyn FnMut(&mut Points)| {
            recorder.edit(&key, || {
                points.update(|p| {
                    if p.len() < 2 {
                        with_ends(p);
                    }
                    f(p);
                })
            });
        };
        let choose = |i: usize| {
            recorder.end();
            chosen.set(i);
        };
        match pressed.key.as_str() {
            "up" => change(&mut |p| p[at].1 = (p[at].1 + by).min(1.)),
            "down" => change(&mut |p| p[at].1 = (p[at].1 - by).max(0.)),
            // The ends stay at the ends.
            "left" | "right" if pressed.modifiers.alt => {
                if at > 0 && at < last {
                    let by = if pressed.key == "left" { -by } else { by };
                    change(&mut |p| {
                        let (lo, hi) = (p[at - 1].0 + 0.01, p[at + 1].0 - 0.01);
                        p[at].0 = (p[at].0 + by).clamp(lo, hi.max(lo));
                    });
                }
            }
            "left" => choose(at.saturating_sub(1)),
            "right" => choose((at + 1).min(last)),
            "enter" => {
                // Between this point and the next, or the one before the end.
                let after = at.min(last - 1);
                recorder.end();
                change(&mut |p| {
                    let x = (p[after].0 + p[after + 1].0) / 2.;
                    let y = curve_eval(p, x);
                    p.insert(after + 1, (x, y));
                });
                choose(after + 1);
            }
            "delete" | "backspace" => {
                if at > 0 && at < last {
                    recorder.end();
                    change(&mut |p| _ = p.remove(at));
                    choose(at - 1);
                }
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}

impl IntoElement for Curves {
    type Element = <Component as IntoElement>::Element;

    fn into_element(self) -> Self::Element {
        let Curves { id, points, recorder, color, histogram, size: side } = self;
        let key = id.clone();
        Component::with_props(Location::caller(), (color, side), move |look, _, _| {
            let dragging = signal(None::<usize>);
            let chosen = signal(0usize);
            move |_, _| {
                let t = use_theme();
                let (color, side) = look.get();
                let name = crate::labelled::current().unwrap_or_else(|| crate::i18n::tr("Curve"));
                let stroke = color.unwrap_or(t.text);
                let pts = points.get();
                let recorder = recorder.clone();
                let key = id.to_string();
                let by_key = curve_keys(format!("{id}-keys"), points, chosen, recorder.clone());
                let area = drag_area(gpui::ElementId::Name(format!("{id}-curves").into()), move |e, _, _| {
                    let (w, h) = (f32::from(e.bounds.size.width), f32::from(e.bounds.size.height));
                    let x = f32::from(e.local.x) / w.max(1.);
                    let y = 1. - f32::from(e.local.y) / h.max(1.);
                    match e.phase {
                        DragPhase::Start => {
                            if points.with_untracked(|p| p.len() < 2) {
                                recorder.edit(&key, || points.update(with_ends));
                            }
                            let pts = points.get_untracked();
                            let near = pts.iter().position(|(px_, py)| {
                                ((px_ - x) * w).abs() < 8. && ((py - y) * h).abs() < 8.
                            });
                            let index = match near {
                                Some(i) => i,
                                None => {
                                    // Between the two ends, also when pressed on the very edge.
                                    let at = pts.iter().position(|p| p.0 > x).unwrap_or(pts.len());
                                    let at = at.clamp(1, pts.len() - 1);
                                    let (lo, hi) = (pts[at - 1].0 + 0.01, pts[at].0 - 0.01);
                                    let new = (x.clamp(lo, hi.max(lo)), y.clamp(0., 1.));
                                    recorder.edit(&key, || points.update(|p| p.insert(at, new)));
                                    at
                                }
                            };
                            dragging.set(Some(index));
                            chosen.set(index);
                        }
                        DragPhase::Move => {
                            let Some(i) = dragging.get_untracked() else { return };
                            recorder.edit(&key, || {
                                points.update(|p| {
                                    if i >= p.len() {
                                        return; // removed elsewhere during the drag
                                    }
                                    let last = p.len() - 1;
                                    let (lo, hi) = match i {
                                        0 => (0., 0.),
                                        i if i == last => (1., 1.),
                                        i => (p[i - 1].0 + 0.01, p[i + 1].0 - 0.01),
                                    };
                                    p[i] = (x.clamp(lo, hi.max(lo)), y.clamp(0., 1.));
                                })
                            });
                        }
                        DragPhase::End => {
                            if let Some(i) = dragging.get_untracked() {
                                let len = points.with_untracked(Vec::len);
                                let outside = !(-0.15..=1.15).contains(&y) || !(-0.15..=1.15).contains(&x);
                                if outside && i > 0 && i + 1 < len {
                                    recorder.edit(&key, || points.update(|p| _ = p.remove(i)));
                                }
                            }
                            dragging.set(None);
                            recorder.end();
                        }
                    }
                });
                let curve_pts = pts.clone();
                let grid = t.border;
                let bins = histogram.as_ref().map(|h| h()).unwrap_or_default();
                let bars = t.muted.opacity(0.35);
                area.debug_selector({
                    let s = format!("{id}-curves");
                    move || s.clone()
                })
                .role(gpui::Role::Slider)
                .aria_label(format!(
                    "{name}, point {} of {}",
                    chosen.get().min(pts.len()) + 1,
                    pts.len().max(1)
                ))
                .when_some(pts.get(chosen.get()), |d, (x, y)| {
                    d.aria_value(format!("{:.0}% becomes {:.0}%", x * 100., y * 100.))
                })
                .focusable()
                .tab_stop(true)
                .focus_visible(move |s| focus_ring(s, &t))
                .on_key_down(by_key)
                .size(px(side))
                .rounded(t.corner(6.))
                .bg(t.surface)
                .border_1()
                .border_color(t.border)
                .cursor_crosshair()
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| {
                            let o = bounds.origin;
                            let (w, h) = (bounds.size.width, bounds.size.height);
                            // Square root keeps small counts visible next to peaks.
                            let peak = bins.iter().copied().max().unwrap_or(0).max(1) as f32;
                            let bar_w = w / bins.len().max(1) as f32;
                            for (i, n) in bins.iter().enumerate() {
                                let bar_h = h * (*n as f32 / peak).sqrt();
                                window.paint_quad(fill(
                                    gpui::Bounds::new(
                                        point(o.x + bar_w * i as f32, o.y + h - bar_h),
                                        size(bar_w + px(0.5), bar_h),
                                    ),
                                    bars,
                                ));
                            }
                            for q in 1..4 {
                                let f = q as f32 / 4.;
                                window.paint_quad(fill(
                                    gpui::Bounds::new(point(o.x + w * f, o.y), size(px(1.), h)),
                                    grid,
                                ));
                                window.paint_quad(fill(
                                    gpui::Bounds::new(point(o.x, o.y + h * f), size(w, px(1.))),
                                    grid,
                                ));
                            }
                            let mut path = PathBuilder::stroke(px(2.));
                            let to_px = |x: f32, y: f32| point(o.x + w * x, o.y + h * (1. - y));
                            path.move_to(to_px(0., curve_eval(&curve_pts, 0.)));
                            for s in 1..=96 {
                                let x = s as f32 / 96.;
                                path.line_to(to_px(x, curve_eval(&curve_pts, x)));
                            }
                            if let Ok(path) = path.build() {
                                window.paint_path(path, stroke);
                            }
                        },
                    )
                    .absolute()
                    .size_full(),
                )
                .children(pts.iter().enumerate().map(|(i, &(x, y))| {
                    div()
                        .absolute()
                        .left(gpui::relative(x))
                        .top(gpui::relative(1. - y))
                        .ml(px(-5.))
                        .mt(px(-5.))
                        .size(px(10.))
                        .rounded_full()
                        .bg(if i == chosen.get() { stroke } else { t.surface })
                        .border_2()
                        .border_color(stroke)
                }))
            }
        })
        .key(gpui::ElementId::Name(key))
        .into_element()
    }
}

// ===========================================================================
// Gradient
// ===========================================================================

/// One colour stop of a gradient, at `position` in 0..=1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientStop {
    /// Where the stop sits along the gradient, from 0 to 1.
    pub position: f32,
    /// The stop's colour.
    pub color: Hsla,
}

impl GradientStop {
    /// A stop at `position` (0 to 1) with `color`.
    pub fn new(position: f32, color: impl Into<Hsla>) -> Self {
        GradientStop { position, color: color.into() }
    }
}

/// The colour of a gradient at `t`, mixing neighbouring stops in RGB.
pub fn gradient_sample(stops: &[GradientStop], t: f32) -> Hsla {
    let mut sorted = stops.to_vec();
    sorted.sort_by(|a, b| a.position.total_cmp(&b.position));
    let Some(first) = sorted.first() else { return hsla(0., 0., 0., 0.) };
    if t <= first.position {
        return first.color;
    }
    for w in sorted.windows(2) {
        if t <= w[1].position {
            let f = (t - w[0].position) / (w[1].position - w[0].position).max(1e-6);
            let (a, b) = (w[0].color.to_rgb(), w[1].color.to_rgb());
            let lerp = |x: f32, y: f32| x + (y - x) * f;
            return Rgba { r: lerp(a.r, b.r), g: lerp(a.g, b.g), b: lerp(a.b, b.b), a: lerp(a.a, b.a) }
                .into();
        }
    }
    sorted.last().expect("non-empty").color
}

/// A gradient editor: a preview bar with a handle per stop. Drag handles
/// along the bar; press the bar to add a stop; double-click a handle to
/// remove it (two stops always stay). The chosen stop is in `selected`, so
/// you can show a [`color_picker`] for it.
///
/// From the keyboard: ←/→ choose a stop, Alt with ←/→ moves it (Shift ×10),
/// Enter adds one after it and Delete removes it.
pub fn gradient_editor(
    id: impl Into<SharedString>,
    stops: Signal<Vec<GradientStop>>,
    selected: Signal<Option<usize>>,
) -> GradientEditor {
    GradientEditor { id: id.into(), stops, selected, recorder: Recorder(None) }
}

/// Builder returned by [`gradient_editor`].
pub struct GradientEditor {
    id: SharedString,
    stops: Signal<Vec<GradientStop>>,
    selected: Signal<Option<usize>>,
    recorder: Recorder,
}

impl GradientEditor {
    /// Makes each stop drag, add or remove one step in `history`, labelled `label`.
    pub fn history(mut self, history: UndoHistory, label: impl Into<SharedString>) -> Self {
        self.recorder = Recorder(Some((history, label.into())));
        self
    }
}

/// What the keys do in a gradient editor.
fn gradient_keys(
    key: String,
    stops: Signal<Vec<GradientStop>>,
    selected: Signal<Option<usize>>,
    recorder: Recorder,
) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
    move |e, window, cx| {
        let pressed = &e.keystroke;
        let all = stops.get_untracked();
        // From left to right, whatever their order in the list.
        let mut order: Vec<usize> = (0..all.len()).collect();
        order.sort_by(|a, b| all[*a].position.total_cmp(&all[*b].position));
        let Some(last) = order.len().checked_sub(1) else { return };
        let place = selected.get_untracked().and_then(|s| order.iter().position(|i| *i == s));
        let choose = |place: usize| {
            recorder.end();
            selected.set(Some(order[place]));
        };
        match (pressed.key.as_str(), place) {
            ("left" | "right", Some(p)) if pressed.modifiers.alt => {
                let by = if pressed.modifiers.shift { 0.1 } else { 0.01 };
                let by = if pressed.key == "left" { -by } else { by };
                let i = order[p];
                recorder.edit(&key, || {
                    stops.update(|s| s[i].position = (s[i].position + by).clamp(0., 1.));
                });
            }
            ("left" | "right", None) => choose(0),
            ("left", Some(p)) => choose(p.saturating_sub(1)),
            ("right", Some(p)) => choose((p + 1).min(last)),
            ("enter", _) => {
                let p = place.unwrap_or(0).min(last.saturating_sub(1));
                let (from, to) = (all[order[p]].position, order.get(p + 1).map_or(1., |i| all[*i].position));
                let x = (from + to) / 2.;
                let color = gradient_sample(&all, x);
                recorder.end();
                recorder.edit(&key, || stops.update(|s| s.push(GradientStop::new(x, color))));
                recorder.end();
                selected.set(Some(all.len()));
            }
            ("delete" | "backspace", Some(p)) if all.len() > 2 => {
                let i = order[p];
                recorder.end();
                recorder.edit(&key, || stops.update(|s| _ = s.remove(i)));
                recorder.end();
                let next = order[if p == last { p - 1 } else { p + 1 }];
                selected.set(Some(if next > i { next - 1 } else { next }));
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}

impl IntoElement for GradientEditor {
    type Element = AnyElement;

    fn into_element(self) -> AnyElement {
        let GradientEditor { id, stops, selected, recorder } = self;
        let t = use_theme();
        let mut sorted = stops.get();
        sorted.sort_by(|a, b| a.position.total_cmp(&b.position));
        let current = selected.get();
        let key = id.to_string();
        let mut segments: Vec<AnyElement> = Vec::new();
        let mut edges = vec![GradientStop::new(0., sorted.first().map_or(t.text, |s| s.color))];
        edges.extend(sorted.iter().copied());
        edges.push(GradientStop::new(1., sorted.last().map_or(t.text, |s| s.color)));
        for w in edges.windows(2) {
            let width = (w[1].position - w[0].position).max(0.);
            segments.push(
                div()
                    .h_full()
                    .w(gpui::relative(width))
                    .bg(linear_gradient(
                        90.,
                        linear_color_stop(w[0].color, 0.),
                        linear_color_stop(w[1].color, 1.),
                    ))
                    .into_any_element(),
            );
        }
        let stops_now = stops.get();
        let by_key = gradient_keys(format!("{id}-keys"), stops, selected, recorder.clone());
        let name = crate::labelled::current().unwrap_or_else(|| crate::i18n::tr("Gradient"));
        let place = current.and_then(|i| {
            let stop = stops_now.get(i)?;
            Some(format!("stop at {:.0}%, {}", stop.position * 100., to_hex(stop.color)))
        });
        drag_area(gpui::ElementId::Name(id.clone()), move |e, _, _| {
            let w = f32::from(e.bounds.size.width).max(1.);
            let x = (f32::from(e.local.x) / w).clamp(0., 1.);
            match e.phase {
                DragPhase::Start => {
                    let all = stops.get_untracked();
                    let hit = all.iter().position(|s| ((s.position - x) * w).abs() < 7.);
                    match hit {
                        Some(i) if e.click_count >= 2 && all.len() > 2 => {
                            recorder.edit(&key, || stops.update(|s| _ = s.remove(i)));
                            recorder.end();
                            selected.set(None);
                        }
                        Some(i) => selected.set(Some(i)),
                        None => {
                            let color = gradient_sample(&all, x);
                            recorder.edit(&key, || stops.update(|s| s.push(GradientStop::new(x, color))));
                            recorder.end();
                            selected.set(Some(all.len()));
                        }
                    }
                }
                DragPhase::Move => {
                    if let Some(i) = selected.get_untracked() {
                        recorder.edit(&key, || {
                            stops.update(|s| {
                                if let Some(stop) = s.get_mut(i) {
                                    stop.position = x;
                                }
                            })
                        });
                    }
                }
                DragPhase::End => recorder.end(),
            }
        })
        .debug_selector({
            let s = id.to_string();
            move || s.clone()
        })
        .role(gpui::Role::Slider)
        .aria_label(name)
        .aria_value(place.unwrap_or_else(|| format!("{} stops", stops_now.len())))
        .focusable()
        .tab_stop(true)
        .focus_visible(move |s| focus_ring(s, &t))
        .on_key_down(by_key)
        .w_full()
        .h(px(34.))
        .child(
            div()
                .absolute()
                .top_0()
                .w_full()
                .h(px(20.))
                .rounded(t.corner(6.))
                .overflow_hidden()
                .border_1()
                .border_color(t.border)
                .flex()
                .children(segments),
        )
        .children(stops_now.iter().enumerate().map(|(i, s)| {
            div()
                .absolute()
                .top(px(16.))
                .left(gpui::relative(s.position))
                .ml(px(-6.))
                .size(px(12.))
                .rounded(t.corner(4.))
                .bg(s.color)
                .border_2()
                .border_color(if current == Some(i) { t.accent } else { t.text })
        }))
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_conversions_round_trip() {
        for (h, s, v) in [(0.0, 1.0, 1.0), (0.33, 0.5, 0.8), (0.9, 0.2, 0.3), (0.5, 0.0, 0.5)] {
            let (h2, s2, v2) = hsla_to_hsv(hsv_to_hsla(h, s, v, 1.));
            assert!((s - s2).abs() < 1e-4 && (v - v2).abs() < 1e-4, "{s},{v} -> {s2},{v2}");
            if s > 0. {
                assert!((h - h2).abs() < 1e-4);
            }
        }
        assert_eq!(to_hex(parse_hex("#ff8000").unwrap()), "#ff8000");
        assert_eq!(to_hex(parse_hex("0f0").unwrap()), "#00ff00");
        assert_eq!(to_hex(parse_hex("#00000080").unwrap()), "#00000080");
        assert!(parse_hex("#12").is_none() && parse_hex("#zzzzzz").is_none());
    }

    #[test]
    fn curves_are_monotone_and_pass_through_points() {
        let identity = [(0., 0.), (1., 1.)];
        assert!((curve_eval(&identity, 0.37) - 0.37).abs() < 1e-5);
        let s_curve = [(0., 0.), (0.25, 0.15), (0.75, 0.85), (1., 1.)];
        assert!((curve_eval(&s_curve, 0.25) - 0.15).abs() < 1e-5);
        let mut last = 0.;
        for i in 0..=100 {
            let y = curve_eval(&s_curve, i as f32 / 100.);
            assert!(y >= last - 1e-6, "monotone");
            last = y;
        }
        assert_eq!(curve_eval(&[], 0.4), 0.4);
    }

    #[test]
    fn gradients_mix_between_stops() {
        let black = hsla(0., 0., 0., 1.);
        let white = hsla(0., 0., 1., 1.);
        let stops = [GradientStop::new(1., white), GradientStop::new(0., black)];
        let mid = gradient_sample(&stops, 0.5).to_rgb();
        assert!((mid.r - 0.5).abs() < 1e-3);
        assert_eq!(gradient_sample(&stops, -1.), black);
        assert_eq!(gradient_sample(&stops, 2.), white);
    }
}
