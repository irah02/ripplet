//! Form controls bound to signals: [`checkbox`], [`switch`], [`segmented`],
//! [`select`], plus the [`field`] layout (label, control, error message).
//!
//! Like [`crate::text_input`], each takes a `Signal` and keeps it in sync,
//! so there are no change handlers to write. Every control is findable in
//! tests by its id (`debug_selector`); dropdown items as `<id>-item-<n>` and
//! segmented options as `<id>-opt-<n>`.
//!
//!
//! ```ignore
//! let agree = signal(false);
//! let size = signal(Size::M);
//! div()
//!     .child(checkbox("agree", agree, "I agree to the terms"))
//!     .child(segmented("size", size, [(Size::S, "S"), (Size::M, "M"), (Size::L, "L")]))
//! ```

use gpui::{
    AnyElement, App, Div, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, anchored, deferred, div, px,
};
use ripplet_reactive::{Signal, signal};

use crate::component::Component;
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
    div()
        .id(id)
        .debug_selector(move || selector.clone())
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
                .rounded_sm()
                .border_1()
                .border_color(if on { t.accent } else { t.border })
                .bg(if on { t.accent } else { gpui::transparent_black() })
                .text_color(t.accent_text)
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .when_some_child(on.then_some("✓")),
        )
        .child(label.into())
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

/// A row of mutually exclusive options (a radio group as buttons).
pub fn segmented<T: Clone + PartialEq + 'static>(
    id: impl Into<ElementId>,
    value: Signal<T>,
    options: impl IntoIterator<Item = (T, impl Into<SharedString>)>,
) -> Stateful<Div> {
    let t = use_theme();
    let current = value.get();
    let id = id.into();
    div()
        .id(id.clone())
        .flex()
        .p(px(2.))
        .gap(px(2.))
        .rounded_md()
        .bg(t.surface)
        .border_1()
        .border_color(t.border)
        .children(options.into_iter().enumerate().map(|(i, (option, label))| {
            let selected = option == current;
            let selector = format!("{id}-opt-{i}");
            div()
                .id(ElementId::NamedChild(id.clone().into(), format!("opt-{i}").into()))
                .debug_selector(move || selector.clone())
                .px_3()
                .py_1()
                .rounded_sm()
                .text_sm()
                .cursor_pointer()
                .when_flag(selected, |d| d.bg(t.accent).text_color(t.accent_text))
                .when_flag(!selected, |d| d.hover(move |s| s.bg(t.border)))
                .on_click(move |_, _, _| value.set(option.clone()))
                .child(label.into())
        }))
}

/// A dropdown. The popup floats above everything and closes on pick or
/// outside click.
#[track_caller]
pub fn select<T: Clone + PartialEq + 'static>(
    id: impl Into<ElementId>,
    value: Signal<T>,
    options: Vec<(T, SharedString)>,
) -> Component {
    let id = id.into();
    let key = id.clone();
    // Options are props: a parent re-render with a new list updates the dropdown.
    Component::with_props(std::panic::Location::caller(), options, move |options, _, _| {
        let open = signal(false);
        shortcut_when("escape", move || open.get(), move |_, _| open.set(false));
        move |_: &mut Window, _: &mut App| {
            let t = use_theme();
            let options = options.get();
            let current = value.get();
            let label =
                options.iter().find(|(v, _)| *v == current).map(|(_, l)| l.clone()).unwrap_or_default();
            let mut root = div().relative().child(
                div()
                    .id(id.clone())
                    .debug_selector({
                        let selector = id.to_string();
                        move || selector.clone()
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .min_w(px(160.))
                    .px_3()
                    .py_1p5()
                    .rounded_md()
                    .border_1()
                    .border_color(t.border)
                    .bg(t.surface)
                    .text_sm()
                    .cursor_pointer()
                    .on_click(move |_, _, _| open.update(|o| *o = !*o))
                    .child(label)
                    .child(div().text_color(t.muted).child(if open.get() { "▴" } else { "▾" })),
            );
            if open.get() {
                let items = options.iter().enumerate().map(|(i, (option, label))| {
                    let option = option.clone();
                    let selected = option == current;
                    let selector = format!("{id}-item-{i}");
                    div()
                        .id(ElementId::NamedChild(id.clone().into(), format!("item-{i}").into()))
                        .debug_selector(move || selector.clone())
                        .px_3()
                        .py_1p5()
                        .rounded_sm()
                        .text_sm()
                        .cursor_pointer()
                        .when_flag(selected, |d| d.text_color(t.accent))
                        .hover(move |s| s.bg(t.border))
                        .on_click(move |_, _, _| {
                            value.set(option.clone());
                            open.set(false);
                        })
                        .child(label.clone())
                        .into_any_element()
                });
                root = root.child(deferred(
                    anchored().child(
                        div()
                            .id(ElementId::NamedChild(id.clone().into(), "popup".into()))
                            .occlude()
                            .mt_1()
                            .min_w(px(160.))
                            .p_1()
                            .flex()
                            .flex_col()
                            .rounded_md()
                            .border_1()
                            .border_color(t.border)
                            .bg(t.surface)
                            .shadow_lg()
                            .on_mouse_down_out(move |_, _, _| open.set(false))
                            .children(items.collect::<Vec<AnyElement>>()),
                    ),
                ));
            }
            root
        }
    })
    .key(key)
}

/// Lays out a labelled form field with an optional error message under it.
/// An empty label is omitted.
pub fn field(label: impl Into<SharedString>, control: impl IntoElement, error: Option<SharedString>) -> Div {
    let t = use_theme();
    let label = label.into();
    div()
        .flex()
        .flex_col()
        .gap_1()
        .when_some_child(
            (!label.is_empty()).then(|| div().text_sm().font_weight(FontWeight::MEDIUM).child(label)),
        )
        .child(control)
        .when_some_child(error.map(|e| div().text_xs().text_color(t.danger).child(e)))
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
