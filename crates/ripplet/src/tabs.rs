//! Tab bars: panel groups ("Layers · Channels · History") and document
//! tabs with close buttons.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # use ripplet::ui::column;
//! # #[derive(Clone, Copy, PartialEq)]
//! # enum Panel {
//! #     Layers,
//! #     History,
//! # }
//! # struct Doc {
//! #     id: u32,
//! #     title: String,
//! # }
//! # fn layers() -> Div {
//! #     div()
//! # }
//! # fn history() -> Div {
//! #     div()
//! # }
//! # fn close(_: u32) {}
//! # fn main() {
//! # let docs = vec![Doc { id: 0, title: String::new() }];
//! # let current = signal(0u32);
//! let panel = signal(Panel::Layers);
//! column()
//!     .child(tab_bar("right", panel, [(Panel::Layers, "Layers"), (Panel::History, "History")]))
//!     .child(match panel.get() { Panel::Layers => layers(), Panel::History => history() });
//!
//! tab_bar("docs", current, docs.iter().map(|d| (d.id, d.title.clone())))
//!     .document()
//!     .on_close(move |id| close(id));
//! # }
//! ```
//!
//! Tabs are findable in tests as `<id>-tab-<n>` (and their close buttons as
//! `<id>-close-<n>`). The bar is one Tab stop; arrow keys move between tabs, Delete closes one.

use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    Role, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use ripplet_reactive::Signal;

use crate::focus::focus_ring;
use crate::icons::{Icon, icon};
use crate::ui::use_theme;

/// A row of tabs selecting `value`.
pub fn tab_bar<T: Clone + PartialEq + 'static>(
    id: impl Into<SharedString>,
    value: Signal<T>,
    tabs: impl IntoIterator<Item = (T, impl Into<SharedString>)>,
) -> TabBar<T> {
    TabBar {
        id: id.into(),
        value,
        tabs: tabs.into_iter().map(|(v, l)| (v, l.into())).collect(),
        document: false,
        on_close: None,
        trailing: None,
        theme: use_theme(),
    }
}

/// Builder returned by [`tab_bar`].
#[derive(IntoElement)]
pub struct TabBar<T: Clone + PartialEq + 'static> {
    id: SharedString,
    value: Signal<T>,
    tabs: Vec<(T, SharedString)>,
    document: bool,
    on_close: Option<Rc<dyn Fn(T)>>,
    trailing: Option<AnyElement>,
    /// Read when built: `render` runs later, outside the component.
    theme: crate::ui::Theme,
}

impl<T: Clone + PartialEq + 'static> TabBar<T> {
    /// Document style: taller tabs with a close button, the selected one
    /// joined to the content below.
    pub fn document(mut self) -> Self {
        self.document = true;
        self
    }
    /// Shows a close button on each tab (and closes on middle-click).
    pub fn on_close(mut self, close: impl Fn(T) + 'static) -> Self {
        self.on_close = Some(Rc::new(close));
        self
    }
    /// Content at the end of the bar, such as a panel menu button.
    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing = Some(element.into_any_element());
        self
    }
}

impl<T: Clone + PartialEq + 'static> gpui::RenderOnce for TabBar<T> {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let TabBar { id, value, tabs, document, on_close, trailing, theme: t } = self;
        let current = value.get();
        let values: Vec<T> = tabs.iter().map(|(v, _)| v.clone()).collect();
        let selector = id.to_string();
        let close_key = on_close.clone();
        div()
            .id(ElementId::Name(id.clone()))
            .debug_selector(move || selector.clone())
            .role(Role::TabList)
            .focusable()
            .tab_stop(true)
            .focus_visible(move |s| focus_ring(s, &t))
            .on_key_down(move |e: &KeyDownEvent, window, cx| {
                let at = values.iter().position(|v| *v == value.get_untracked());
                let next = match (e.keystroke.key.as_str(), at) {
                    ("right", Some(i)) => (i + 1) % values.len(),
                    ("left", Some(i)) => (i + values.len() - 1) % values.len(),
                    ("home", _) => 0,
                    ("end", _) => values.len().saturating_sub(1),
                    ("delete", Some(i)) => {
                        let Some(close) = &close_key else { return };
                        close(values[i].clone());
                        window.prevent_default();
                        cx.stop_propagation();
                        return;
                    }
                    _ => return,
                };
                if let Some(v) = values.get(next) {
                    value.set(v.clone());
                }
                window.prevent_default();
                cx.stop_propagation();
            })
            .flex()
            .items_end()
            .flex_none()
            .h(t.scaled(if document { 34. } else { 32. }))
            .border_b_1()
            .border_color(t.border)
            .when(document, |d| d.bg(t.background))
            .children(tabs.into_iter().enumerate().map(|(i, (tab, label))| {
                let on = tab == current;
                let selector = format!("{id}-tab-{i}");
                let close = on_close.clone().map(|close| {
                    let tab = tab.clone();
                    let selector = format!("{id}-close-{i}");
                    let name = crate::i18n::tr_with("Close {name}", &[("name", &label)]);
                    div()
                        .id(ElementId::NamedChild(
                            ElementId::Name(id.clone()).into(),
                            format!("close-{i}").into(),
                        ))
                        .debug_selector(move || selector.clone())
                        .role(Role::Button)
                        .aria_label(name)
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(18.))
                        .rounded(t.corner(4.))
                        .text_color(t.muted)
                        .hover(move |s| s.bg(t.border).text_color(t.text))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            close(tab.clone());
                        })
                        .child(icon(Icon::X).size(px(12.)))
                });
                let middle_close = on_close.clone();
                let middle_tab = tab.clone();
                let pick = tab.clone();
                div()
                    .id(ElementId::NamedChild(ElementId::Name(id.clone()).into(), format!("tab-{i}").into()))
                    .debug_selector(move || selector.clone())
                    .role(Role::Tab)
                    .aria_label(label.clone())
                    .aria_selected(on)
                    .flex()
                    .items_center()
                    .gap_2()
                    .h_full()
                    .px_3()
                    .cursor_pointer()
                    .text_sm()
                    .when(on, |d| d.text_color(t.text).font_weight(FontWeight::MEDIUM))
                    .when(!on, |d| d.text_color(t.muted).hover(move |s| s.text_color(t.text)))
                    .when(document, |d| {
                        d.border_r_1()
                            .border_color(t.border)
                            .when(on, |d| d.bg(t.surface).border_t_2().border_color(t.accent))
                    })
                    .when(!document && on, |d| d.border_b_2().border_color(t.accent))
                    .on_click(move |_, _, _| value.set(pick.clone()))
                    .on_mouse_down(gpui::MouseButton::Middle, move |_, _, cx| {
                        if let Some(close) = &middle_close {
                            cx.stop_propagation();
                            close(middle_tab.clone());
                        }
                    })
                    .child(div().truncate().max_w(px(220.)).child(label))
                    .children(close)
            }))
            .child(div().flex_1())
            .children(trailing.map(|el| div().h_full().flex().items_center().px_2().child(el)))
    }
}
