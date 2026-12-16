//! Keyboard focus: Tab order, focus rings and focus traps.
//!
//! Ripplet binds Tab and Shift-Tab to [`FocusNext`] and [`FocusPrev`]. The
//! window created by [`crate::App`] moves focus over every Tab stop in the
//! order they're drawn; every Ripplet control is a Tab stop. An element can
//! take Tab for itself (a code editor, say) by handling the actions with
//! `.on_action(..)`: the innermost handler wins.
//!
//! When embedding Ripplet in your own GPUI window, add the handlers to your
//! root element with [`tab_navigation`].

use gpui::{
    App, BoxShadow, FocusHandle, InteractiveElement, KeyBinding, StyleRefinement, Styled, Window, actions,
    point, px,
};

use crate::ui::Theme;

actions!(
    ripplet,
    [
        /// Move focus to the next Tab stop (Tab).
        FocusNext,
        /// Move focus to the previous Tab stop (Shift-Tab).
        FocusPrev
    ]
);

pub(crate) fn install(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("tab", FocusNext, None), KeyBinding::new("shift-tab", FocusPrev, None)]);
}

/// Handles Tab and Shift-Tab on `element`, moving focus through the window's
/// Tab stops. [`crate::App`] already does this for its windows.
pub fn tab_navigation<E: InteractiveElement>(element: E) -> E {
    element
        .on_action(|_: &FocusNext, window: &mut Window, cx: &mut App| window.focus_next(cx))
        .on_action(|_: &FocusPrev, window: &mut Window, cx: &mut App| window.focus_prev(cx))
}

/// The focus ring: an outline drawn outside the element's bounds, separated
/// from it by a gap in the background colour. It doesn't affect layout.
/// Use it with `.focus_visible(..)` so it shows for keyboard focus only:
///
/// ```no_run
/// # use ripplet::focus::focus_ring;
/// # use ripplet::prelude::*;
/// # fn main() {
/// # let theme = Theme::dark();
/// div().id("x").focusable().tab_stop(true).focus_visible(move |s| focus_ring(s, &theme));
/// # }
/// ```
pub fn focus_ring(style: StyleRefinement, theme: &Theme) -> StyleRefinement {
    let ring = |color, spread: f32| BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(spread),
        inset: false,
    };
    style.shadow(vec![ring(theme.focus, 4.), ring(theme.background, 2.)])
}

/// Keeps Tab and Shift-Tab inside the element tracked by `container`,
/// wrapping at either end. Used by [`crate::modal`].
pub fn trap_focus<E: InteractiveElement>(element: E, container: FocusHandle) -> E {
    let forward = container.clone();
    element
        .on_action(move |_: &FocusNext, window: &mut Window, cx: &mut App| {
            window.focus_next(cx);
            if !forward.contains_focused(window, cx) {
                focus_first_in(&forward, window, cx);
            }
        })
        .on_action(move |_: &FocusPrev, window: &mut Window, cx: &mut App| {
            window.focus_prev(cx);
            if !container.contains_focused(window, cx) || container.is_focused(window) {
                focus_last_in(&container, window, cx);
            }
        })
}

/// Focuses the first Tab stop inside `container`, or the container itself
/// if it has none.
pub fn focus_first_in(container: &FocusHandle, window: &mut Window, cx: &mut App) {
    window.focus(container, cx);
    window.focus_next(cx);
    if !container.contains_focused(window, cx) {
        window.focus(container, cx);
    }
}

/// Focuses the last Tab stop inside `container`, or the container itself
/// if it has none.
pub fn focus_last_in(container: &FocusHandle, window: &mut Window, cx: &mut App) {
    window.focus(container, cx);
    let mut last = None;
    // Walk forward through the container's stops; bounded in case of a cycle.
    for _ in 0..1024 {
        window.focus_next(cx);
        let now = window.focused(cx);
        if !container.contains_focused(window, cx) || container.is_focused(window) || now == last {
            break;
        }
        last = now;
    }
    match last {
        Some(handle) => window.focus(&handle, cx),
        None => window.focus(container, cx),
    }
}
