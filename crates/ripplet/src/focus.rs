//! Keyboard focus: Tab order, focus rings and focus traps.
//!
//! Ripplet binds Tab and Shift-Tab to [`FocusNext`] and [`FocusPrev`]. The
//! window created by [`crate::RippletApp`] moves focus over every Tab stop in the
//! order they're drawn; every Ripplet control is a Tab stop. An element can
//! take Tab for itself (a code editor, say) by handling the actions with
//! `.on_action(..)`: the innermost handler wins.
//!
//! When embedding Ripplet in your own GPUI window, add the handlers to your
//! root element with [`tab_navigation`].

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyWindowHandle, App, BoxShadow, FocusHandle, InteractiveElement, KeyBinding, StyleRefinement, Styled,
    WeakFocusHandle, Window, actions, point, px,
};
use ripplet_reactive::NodeId;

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
    // Once the focused element is gone (a closed document, a removed row),
    // keys no longer pass through the window's root and `tab_navigation`.
    cx.on_action(|_: &FocusNext, cx| in_active_window(cx, |window, cx| window.focus_next(cx)));
    cx.on_action(|_: &FocusPrev, cx| in_active_window(cx, |window, cx| window.focus_prev(cx)));
}

fn in_active_window(cx: &mut App, f: impl FnOnce(&mut Window, &mut App) + 'static) {
    cx.defer(move |cx| {
        if let Some(window) = cx.active_window() {
            let _ = window.update(cx, |_, window, cx| f(window, cx));
        }
    });
}

/// Handles Tab and Shift-Tab on `element`, moving focus through the window's
/// Tab stops. [`crate::RippletApp`] already does this for its windows.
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

pub(crate) type OnCancel = Rc<dyn Fn(&mut Window, &mut App)>;

/// A text field in a window.
#[derive(Clone)]
struct Editor {
    /// The signal it edits.
    value: NodeId,
    handle: FocusHandle,
    window: AnyWindowHandle,
    on_cancel: Option<OnCancel>,
}

thread_local! {
    static EDITORS: RefCell<Vec<Editor>> = const { RefCell::new(Vec::new()) };
}

/// Remembers that `handle` is the text field editing the signal `value`,
/// until the current scope ends.
pub(crate) fn register_editor(
    value: NodeId,
    handle: &FocusHandle,
    on_cancel: Option<OnCancel>,
    window: &Window,
) {
    let editor = Editor { value, handle: handle.clone(), window: window.window_handle(), on_cancel };
    EDITORS.with(|e| e.borrow_mut().push(editor));
    let handle = handle.clone();
    ripplet_reactive::on_cleanup(move || {
        let _ = EDITORS.try_with(|e| e.borrow_mut().retain(|e| e.handle != handle));
    });
}

/// Focuses the text field that edits the signal `value`, if one is shown.
pub(crate) fn focus_editor(value: NodeId) {
    let found = EDITORS.with(|e| e.borrow().iter().find(|e| e.value == value).cloned());
    if let Some(Editor { handle, window, .. }) = found {
        crate::scheduler::with_app_later(move |cx| {
            let _ = window.update(cx, |_, window, cx| window.focus(&handle, cx));
        });
    }
}

/// Escape was pressed: calls `on_cancel` of the text field with the focus.
/// `false` if there is none.
pub(crate) fn cancel_editor(window: &mut Window, cx: &mut App) -> bool {
    let found = EDITORS.with(|e| {
        let editors = e.borrow();
        editors.iter().find(|e| e.handle.is_focused(window)).and_then(|e| e.on_cancel.clone())
    });
    let Some(on_cancel) = found else { return false };
    on_cancel(window, cx);
    true
}

/// Gives the focus back to what had it before, if an element disappears with
/// it. Otherwise the keys would go nowhere.
#[derive(Clone)]
pub(crate) struct GiveBack {
    to: Rc<RefCell<Option<WeakFocusHandle>>>,
    handle: FocusHandle,
}

impl GiveBack {
    /// For the element with `handle`, which disappears when the current
    /// scope ends.
    pub(crate) fn new(handle: &FocusHandle, window: &Window) -> Self {
        let this = GiveBack { to: Rc::default(), handle: handle.clone() };
        let (GiveBack { to, handle }, window) = (this.clone(), window.window_handle());
        ripplet_reactive::on_cleanup(move || {
            let Some(to) = to.take() else { return };
            crate::scheduler::with_app_later(move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    // Unless something has taken it meanwhile.
                    if handle.is_focused(window)
                        && let Some(to) = to.upgrade()
                    {
                        window.focus(&to, cx);
                    }
                });
            });
        });
        this
    }

    /// Call it just before the element takes the focus.
    pub(crate) fn remember(&self, window: &Window, cx: &App) {
        if !self.handle.is_focused(window) {
            *self.to.borrow_mut() = window.focused(cx).map(|f| f.downgrade());
        }
    }
}

/// Gives the focus back to `previous` as `closing`, a dialog, goes away.
/// Unless something else has it, or takes it in the same frame: a search
/// field or another dialog that opens as this one closes.
pub(crate) fn hand_back(closing: &FocusHandle, previous: FocusHandle, window: &mut Window, cx: &mut App) {
    let now = window.focused(cx);
    if now.is_some() && !closing.contains_focused(window, cx) {
        return;
    }
    window.defer(cx, move |window, cx| {
        if window.focused(cx) == now {
            window.focus(&previous, cx);
        }
    });
}
