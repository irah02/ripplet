//! Names for controls, from the label beside them.

use std::cell::RefCell;

use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement, LayoutId,
    Pixels, SharedString, Window,
};

thread_local! {
    static LABELS: RefCell<Vec<SharedString>> = const { RefCell::new(Vec::new()) };
}

/// Tells the text field, [`select`](crate::select) or slider in `control`
/// that `label` is what it is called, for screen readers: a label only drawn
/// beside a control is not connected to it otherwise. A control's own
/// `aria_label` wins. [`field`](crate::field) does this for you.
///
/// It changes nothing about how `control` looks or is laid out.
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # let author = signal(String::new());
/// div().flex().child("Author").child(labelled("Author", text_input(author)))
/// # ;
/// ```
pub fn labelled(label: impl Into<SharedString>, control: impl IntoElement) -> Labelled {
    Labelled { label: label.into(), control: control.into_any_element() }
}

/// A control with a name, from [`labelled`].
pub struct Labelled {
    label: SharedString,
    control: AnyElement,
}

/// The name for a control being drawn that has none of its own.
pub(crate) fn current() -> Option<SharedString> {
    LABELS.with(|l| l.borrow().last().cloned()).filter(|l| !l.is_empty())
}

impl Labelled {
    /// Controls are built while they are laid out, or when cached, prepainted.
    fn within<R>(&mut self, f: impl FnOnce(&mut AnyElement) -> R) -> R {
        struct Leave;
        impl Drop for Leave {
            fn drop(&mut self) {
                LABELS.with(|l| l.borrow_mut().pop());
            }
        }
        LABELS.with(|l| l.borrow_mut().push(self.label.clone()));
        let _leave = Leave;
        f(&mut self.control)
    }
}

impl Element for Labelled {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.within(|control| control.request_layout(window, cx)), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.within(|control| {
            control.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.control.paint(window, cx);
    }
}
