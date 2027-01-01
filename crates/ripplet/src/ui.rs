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
            muted: hsla(38. / 360., 0.05, 0.425, 1.),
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
            accent: hsla(217. / 360., 0.91, 0.53, 1.),
            accent_text: hsla(0., 0., 1., 1.),
            danger: hsla(4. / 360., 0.8, 0.65, 1.),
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

/// How well `text` can be read on `background`: from 1 (not at all) to 21
/// (black on white), by the formula of the web's accessibility rules. They ask
/// for [`READABLE`] for text. A see-through `text` is mixed with what is
/// behind it; `background` counts as solid.
///
/// ```
/// use ripplet::gpui::{black, white};
/// assert_eq!(ripplet::ui::contrast(black(), white()).round(), 21.);
/// ```
pub fn contrast(text: Hsla, background: Hsla) -> f32 {
    let (front, back) = (text.to_rgb(), background.to_rgb());
    let mix = |front: f32, back: f32| front * text.a + back * (1. - text.a);
    let brightness = |r: f32, g: f32, b: f32| {
        let linear = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    };
    let a = brightness(mix(front.r, back.r), mix(front.g, back.g), mix(front.b, back.b));
    let b = brightness(back.r, back.g, back.b);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The least [`contrast`] text should have.
pub const READABLE: f32 = 4.5;
/// The least [`contrast`] lines and marks should have, such as the focus ring.
pub const VISIBLE: f32 = 3.;

/// `color`, made as much lighter or darker as it takes for a [`contrast`] of
/// `least` on every one of `backgrounds`; as it is if it has that. Its hue
/// stays. Where nothing reaches `least`, the best there is.
///
/// For colours a user picks: a yellow label on white is nobody's fault but
/// yours.
pub fn readable(color: Hsla, backgrounds: &[Hsla], least: f32) -> Hsla {
    let worst = |l: f32| {
        let changed = Hsla { l, ..color };
        backgrounds.iter().map(|b| contrast(changed, *b)).fold(f32::INFINITY, f32::min)
    };
    if worst(color.l) >= least {
        return color;
    }
    // The nearest lightness that is enough, looking both ways.
    const STEPS: u16 = 256;
    let near = (0..=STEPS)
        .map(|i| f32::from(i) / f32::from(STEPS))
        .filter(|l| worst(*l) >= least)
        .min_by(|a, b| (a - color.l).abs().total_cmp(&(b - color.l).abs()));
    let l = near.unwrap_or_else(|| if worst(1.) > worst(0.) { 1. } else { 0. });
    Hsla { l, ..color }
}

/// Two colours of a [`Theme`] that are too much alike, from
/// [`Theme::contrast_problems`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ContrastProblem {
    /// What can't be seen well: `"muted"`.
    pub color: &'static str,
    /// What it is drawn on: `"surface"`.
    pub on: &'static str,
    /// The [`contrast`] they have.
    pub contrast: f32,
    /// What it should be at least.
    pub least: f32,
}

impl std::fmt::Display for ContrastProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { color, on, contrast, least } = self;
        write!(f, "`{color}` on `{on}` has a contrast of {contrast:.1}, not {least}")
    }
}

impl Theme {
    /// This theme with another accent, such as one the user picked. The text on
    /// it turns dark or light to be [`readable`], and the focus ring follows it.
    ///
    /// ```
    /// # use ripplet::gpui::rgb;
    /// # use ripplet::ui::Theme;
    /// let yellow = Theme::dark().with_accent(rgb(0xffe14d));
    /// assert!(yellow.contrast_problems().is_empty());
    /// ```
    pub fn with_accent(mut self, accent: impl Into<Hsla>) -> Self {
        self.accent = accent.into();
        let light = gpui::white();
        // Where white can't be read, black can.
        self.accent_text = if contrast(light, self.accent) >= READABLE {
            light
        } else {
            readable(hsla(self.accent.h, 0.3, 0.06, 1.), &[self.accent], READABLE)
        };
        self.focus = readable(self.accent, &[self.background, self.surface], VISIBLE);
        self
    }

    /// What the eye can hardly tell apart in this theme: text, muted text,
    /// errors and the text on the accent need a [`contrast`] of [`READABLE`],
    /// the focus ring one of [`VISIBLE`]. Check your own theme in a test:
    ///
    /// ```
    /// # use ripplet::ui::Theme;
    /// # let my_theme = Theme::light();
    /// assert_eq!(my_theme.contrast_problems(), []);
    /// ```
    pub fn contrast_problems(&self) -> Vec<ContrastProblem> {
        let on_both = [("background", self.background), ("surface", self.surface)];
        let on_accent = [("accent", self.accent)];
        type Named = (&'static str, Hsla);
        let pairs: [(Named, &[Named], f32); 5] = [
            (("text", self.text), &on_both, READABLE),
            (("muted", self.muted), &on_both, READABLE),
            (("danger", self.danger), &on_both, READABLE),
            (("accent_text", self.accent_text), &on_accent, READABLE),
            (("focus", self.focus), &on_both, VISIBLE),
        ];
        let all = pairs.iter().flat_map(|((color, value), on, least)| {
            on.iter().map(move |(name, back)| ContrastProblem {
                color,
                on: name,
                contrast: contrast(*value, *back),
                least: *least,
            })
        });
        all.filter(|p| p.contrast < p.least).collect()
    }

    /// This theme with each of its [`contrast_problems`](Self::contrast_problems)
    /// mended, by making the colour in front lighter or darker.
    pub fn with_readable_colors(mut self) -> Self {
        let on = [self.background, self.surface];
        self.text = readable(self.text, &on, READABLE);
        self.muted = readable(self.muted, &on, READABLE);
        self.danger = readable(self.danger, &on, READABLE);
        self.focus = readable(self.focus, &on, VISIBLE);
        self.accent_text = readable(self.accent_text, &[self.accent], READABLE);
        self
    }
}

/// The closest provided theme, or [`Theme::dark`].
pub fn use_theme() -> Theme {
    use_context::<Theme>().unwrap_or_else(Theme::dark)
}

/// Full-size page container with the theme background. Its text is at the
/// right in a language written from there (see [`crate::i18n`]).
pub fn page() -> Div {
    let t = use_theme();
    let page = div().size_full().flex().flex_col().bg(t.background).text_color(t.text);
    if crate::i18n::is_rtl() { page.text_right() } else { page }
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

/// A horizontal flex row with a small gap, items centred. It runs from the
/// right in a language written from there (see [`crate::i18n`]).
pub fn row() -> Div {
    let row = div().flex().items_center().gap_2();
    if crate::i18n::is_rtl() { row.flex_row_reverse() } else { row.flex_row() }
}

/// A vertical flex column with a small gap.
pub fn column() -> Div {
    div().flex().flex_col().gap_2()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_theme_can_be_read_with_any_accent() {
        for theme in [Theme::dark(), Theme::light(), Theme::studio()] {
            assert_eq!(theme.contrast_problems(), [], "{theme:?}");
            for (h, l) in (0..24).flat_map(|h| (0..=10).map(move |l| (h, l))) {
                for s in [0., 0.5, 1.] {
                    let accent = hsla(h as f32 / 24., s, l as f32 / 10., 1.);
                    assert_eq!(theme.with_accent(accent).contrast_problems(), [], "{accent:?}");
                }
            }
        }
    }

    #[test]
    fn colors_are_changed_only_as_far_as_needed() {
        let (white, black) = (gpui::white(), gpui::black());
        assert!((contrast(white, black) - 21.).abs() < 0.01 && contrast(white, white) == 1.);
        // The grey the web's rules name as the lightest that will do on white.
        let grey: Hsla = gpui::rgb(0x767676).into();
        assert!((4.5..4.6).contains(&contrast(grey, white)));
        assert_eq!(readable(grey, &[white], READABLE), grey);
        let yellow: Hsla = gpui::rgb(0xffe14d).into();
        let darker = readable(yellow, &[white], READABLE);
        assert!((4.5..5.).contains(&contrast(darker, white)) && darker.h == yellow.h, "{darker:?}");
        // Half see-through black is grey.
        assert!(contrast(black.opacity(0.5), white) < 5.);
        // Nothing can be read on both.
        let best = readable(grey, &[white, black], 15.);
        assert!(best.l == 0. || best.l == 1.);

        let mut theme = Theme::light();
        (theme.muted, theme.danger) = (hsla(0., 0., 0.8, 1.), yellow);
        let what: Vec<_> = theme.contrast_problems().iter().map(|p| p.color).collect();
        assert_eq!(what, ["muted", "muted", "danger", "danger"]);
        assert_eq!(theme.with_readable_colors().contrast_problems(), []);
    }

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
