//! A small set of themed primitives. Everything returns plain GPUI elements,
//! so you can keep chaining GPUI style methods (`.mt_2()`, `.w_full()`...).

use gpui::prelude::FluentBuilder as _;
use gpui::{
    BoxShadow, Div, ElementId, Hsla, InteractiveElement, ParentElement, SharedString, Stateful,
    StatefulInteractiveElement, Styled, div, hsla, linear_color_stop, linear_gradient, point, px,
};
use ripplet_reactive::use_context;

/// Colours used by the `ui` primitives. Provided by [`crate::App`]; replace
/// it for a subtree in a component:
///
/// ```no_run
/// # use ripplet::gpui::rgb;
/// # use ripplet::prelude::*;
/// # fn main() {
/// let mut theme = Theme::light();
/// theme.accent = rgb(0x1f6feb).into();
/// provide_context(theme);
/// # }
/// ```
///
/// `#[non_exhaustive]`: start from [`Theme::dark`] or [`Theme::light`] and
/// set fields, so new colours can be added without breaking you.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct Theme {
    /// The window background.
    pub background: Hsla,
    /// Panels, cards and raised controls.
    pub surface: Hsla,
    /// Dividers and control outlines.
    pub border: Hsla,
    /// Body text.
    pub text: Hsla,
    /// Secondary text: hints, captions, placeholders.
    pub muted: Hsla,
    /// The highlight colour: primary buttons, selection, focus.
    pub accent: Hsla,
    /// Text drawn on [`accent`](Self::accent).
    pub accent_text: Hsla,
    /// Destructive actions and errors.
    pub danger: Hsla,
    /// The keyboard focus ring (see [`crate::focus::focus_ring`]).
    pub focus: Hsla,
    /// How compact controls are: text and control heights are multiplied
    /// by it. 1.0 is the default; below 1 suits tools with many panels.
    pub density: f32,
    /// How round controls, menus and dialogs are: their corners are
    /// multiplied by it. 1.0 is the default, 0 is square.
    pub corners: f32,
    /// Draws primary buttons raised: a soft gradient of the accent colour,
    /// a light top edge and a faint glow. Off by default.
    pub glossy: bool,
}

impl Theme {
    /// Graphite with an amber accent.
    pub fn dark() -> Self {
        Theme {
            background: hsla(40. / 360., 0.04, 0.08, 1.),
            surface: hsla(40. / 360., 0.04, 0.11, 1.),
            border: hsla(40. / 360., 0.05, 0.19, 1.),
            text: hsla(40. / 360., 0.18, 0.91, 1.),
            muted: hsla(38. / 360., 0.05, 0.56, 1.),
            accent: hsla(38. / 360., 0.74, 0.56, 1.),
            accent_text: hsla(38. / 360., 0.6, 0.06, 1.),
            danger: hsla(9. / 360., 0.72, 0.62, 1.),
            focus: hsla(38. / 360., 0.74, 0.56, 1.),
            density: 1.,
            corners: 1.,
            glossy: false,
        }
    }

    /// Warm paper with ink.
    pub fn light() -> Self {
        Theme {
            background: hsla(42. / 360., 0.27, 0.95, 1.),
            surface: hsla(0., 0., 1., 1.),
            border: hsla(40. / 360., 0.16, 0.86, 1.),
            text: hsla(40. / 360., 0.06, 0.11, 1.),
            muted: hsla(38. / 360., 0.05, 0.45, 1.),
            accent: hsla(40. / 360., 0.06, 0.12, 1.),
            accent_text: hsla(42. / 360., 0.3, 0.96, 1.),
            danger: hsla(9. / 360., 0.68, 0.45, 1.),
            focus: hsla(212. / 360., 0.85, 0.48, 1.),
            density: 1.,
            corners: 1.,
            glossy: false,
        }
    }

    /// Neutral greys with a blue accent, for creative and pro tools where
    /// the chrome must not tint the user's colours.
    pub fn studio() -> Self {
        Theme {
            background: hsla(0., 0., 0.118, 1.),
            surface: hsla(0., 0., 0.165, 1.),
            border: hsla(0., 0., 0.235, 1.),
            text: hsla(0., 0., 0.9, 1.),
            muted: hsla(0., 0., 0.6, 1.),
            accent: hsla(217. / 360., 0.91, 0.57, 1.),
            accent_text: hsla(0., 0., 1., 1.),
            danger: hsla(4. / 360., 0.8, 0.62, 1.),
            focus: hsla(217. / 360., 0.91, 0.62, 1.),
            density: 0.86,
            corners: 1.,
            glossy: false,
        }
    }
}

impl Theme {
    /// `size` scaled by [`density`](Self::density), for text and control
    /// sizes that should follow it.
    pub fn scaled(&self, size: f32) -> gpui::Pixels {
        px((size * self.density).round())
    }

    /// A corner radius of `size` pixels, scaled by [`corners`](Self::corners).
    pub fn corner(&self, size: f32) -> gpui::Pixels {
        px(size * self.corners)
    }

    /// Fills `element` with the accent colour the way a primary button is:
    /// flat, or raised when the theme is [`glossy`](Self::glossy).
    pub fn accent_fill<E: Styled>(&self, element: E) -> E {
        let element = element.text_color(self.accent_text);
        if !self.glossy {
            return element.bg(self.accent);
        }
        let (top, bottom) = (lighter(self.accent, 0.06), lighter(self.accent, -0.07));
        let layer = |color, y, blur_radius, spread_radius, inset| BoxShadow {
            color,
            offset: point(px(0.), px(y)),
            blur_radius: px(blur_radius),
            spread_radius: px(spread_radius),
            inset,
        };
        element.bg(linear_gradient(180., linear_color_stop(top, 0.), linear_color_stop(bottom, 1.))).shadow(
            vec![
                layer(gpui::white().opacity(0.32), 1., 1., 0., true),
                layer(self.accent.opacity(0.32), 3., 14., 0., false),
            ],
        )
    }
}

/// `color` made lighter (or darker, below zero) by `by`.
fn lighter(color: Hsla, by: f32) -> Hsla {
    Hsla { l: (color.l + by).clamp(0., 1.), ..color }
}

/// The closest provided theme, or [`Theme::dark`].
pub fn use_theme() -> Theme {
    use_context::<Theme>().unwrap_or_else(Theme::dark)
}

/// Full-size page container with the theme background.
pub fn page() -> Div {
    let t = use_theme();
    div().size_full().flex().flex_col().bg(t.background).text_color(t.text)
}

/// A surface with a hairline border.
pub fn card() -> Div {
    let t = use_theme();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_4()
        .rounded(t.corner(6.))
        .bg(t.surface)
        .border_1()
        .border_color(t.border)
}

/// A large, bold line of text.
pub fn heading(text: impl Into<SharedString>) -> Div {
    div().text_xl().font_weight(gpui::FontWeight::SEMIBOLD).child(text.into())
}

/// A line of text in the theme's muted colour.
pub fn muted(text: impl Into<SharedString>) -> Div {
    div().text_size(use_theme().scaled(14.)).text_color(use_theme().muted).child(text.into())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
/// A button's style.
pub enum Variant {
    /// The main action: filled with the accent colour.
    Primary,
    /// A quiet action: no fill until hovered.
    Ghost,
    /// A destructive action: outlined in the danger colour.
    Danger,
}

/// A square, icon-only ghost button, 28px. `label` is its tooltip and its
/// name for screen readers. Pass `selected` to show it pressed (a tool in a
/// toolbar).
pub fn icon_button(
    id: impl Into<ElementId>,
    icon: crate::icons::Icon,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    let t = use_theme();
    let label: SharedString = label.into();
    let id = id.into();
    let selector = id.to_string();
    let tip = label.clone();
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .focusable()
        .tab_stop(true)
        .role(gpui::Role::Button)
        .aria_label(label)
        .aria_selected(selected)
        .focus_visible(move |s| crate::focus::focus_ring(s, &t))
        .tooltip(crate::menu::tooltip(tip))
        .size(t.scaled(28.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(t.corner(5.))
        .cursor_pointer()
        .map(|d| {
            if selected {
                d.bg(t.accent.opacity(0.22)).text_color(t.accent)
            } else {
                d.text_color(t.muted).hover(move |s| s.bg(t.border.opacity(0.7)).text_color(t.text))
            }
        })
        .child(crate::icons::icon(icon))
}

/// A clickable button. Add a handler with `.on_click(move |_, _, _| ...)`.
///
/// `Primary` is solid accent, `Ghost` is text that gains a background on
/// hover, `Danger` is outlined in the danger colour.
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, variant: Variant) -> Stateful<Div> {
    let t = use_theme();
    let clear = gpui::transparent_black();
    let (bg, fg, border, hover) = match variant {
        Variant::Primary => (t.accent, t.accent_text, t.accent, t.accent.opacity(0.86)),
        Variant::Ghost => (clear, t.text, clear, t.border.opacity(0.6)),
        Variant::Danger => (clear, t.danger, t.danger.opacity(0.45), t.danger.opacity(0.1)),
    };
    let primary = t.glossy && matches!(variant, Variant::Primary);
    let label = label.into();
    let id = id.into();
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .focusable()
        .tab_stop(true)
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .focus_visible(move |s| crate::focus::focus_ring(s, &t))
        .px_3()
        .h(t.scaled(30.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(t.corner(5.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .when(primary, |d| t.accent_fill(d))
        .text_size(t.scaled(14.))
        .font_weight(gpui::FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(move |s| if primary { s.opacity(0.92) } else { s.bg(hover) })
        .active(|s| s.opacity(0.8))
        // A screen reader is told that it can be pressed, also as a menu's
        // trigger that has no handler of its own.
        .on_click(|_, _, _| {})
        .child(label)
}

/// A horizontal flex row with a small gap, items centred.
pub fn row() -> Div {
    div().flex().flex_row().items_center().gap_2()
}

/// A vertical flex column with a small gap.
pub fn column() -> Div {
    div().flex().flex_col().gap_2()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_scales_corners_and_raises_buttons_only_when_asked() {
        let mut t = Theme::studio();
        assert_eq!(t.corner(6.), px(6.));
        assert!(t.accent_fill(div()).style().box_shadow.is_none(), "flat by default");
        t.corners = 2.;
        t.glossy = true;
        assert_eq!(t.corner(6.), px(12.));
        assert_eq!(t.accent_fill(div()).style().box_shadow.as_ref().map(Vec::len), Some(2));
    }
}
