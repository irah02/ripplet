//! Components: Solid-style "setup once, render reactively" views on GPUI.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! fn counter(start: i32) -> Component {
//!     component(move || {
//!         let count = signal(start);                 // setup: runs once
//!         move |_window, _cx| {                      // render: re-runs when
//!             div().child(format!("{}", count.get())) // a signal it read changes
//!         }
//!     })
//! }
//! # fn main() {}
//! ```
//!
//! Each component is backed by its own GPUI entity, and a signal change
//! notifies only the components that read it. GPUI then rebuilds the path
//! from the window root to those components; mark expensive subtrees with
//! [`Component::cached`] so GPUI can skip them.

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::panic::Location;
use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext, Context, ElementId, Entity, IntoElement, Render, RenderOnce,
    StyleRefinement, Window,
};
use ripplet_reactive::{NodeId, Observer, Root, Signal, current_owner, signal};

use crate::scheduler;

type RenderFn = Box<dyn FnMut(&mut Window, &mut App) -> AnyElement>;
type SetupFn = Box<dyn FnOnce(&mut Window, &mut App) -> RenderFn>;
/// Pushes a re-render's fresh props into an already-mounted instance.
type UpdateFn = Box<dyn FnOnce(&dyn Any)>;

/// A component instance description. Cheap to create on every render: the
/// setup closure only runs the first time this component appears at its
/// position (identified by its key), the same way React keeps state for an
/// element whose type and key did not change.
#[derive(IntoElement)]
pub struct Component {
    /// The pass of rendering it was made in.
    #[cfg(debug_assertions)]
    pass: u64,
    key: ElementId,
    location: &'static Location<'static>,
    parent: Option<NodeId>,
    kind: TypeId,
    setup: SetupFn,
    cached: Option<StyleRefinement>,
    update: Option<UpdateFn>,
}

/// Creates a component whose setup needs no GPUI context.
#[track_caller]
pub fn component<R, E>(setup: impl FnOnce() -> R + 'static) -> Component
where
    R: FnMut(&mut Window, &mut App) -> E + 'static,
    E: IntoElement,
{
    Component::build(Location::caller(), move |_, _| setup())
}

/// Creates a component whose setup receives the window and app (to focus
/// elements, read globals, open windows...).
#[track_caller]
pub fn component_with<R, E>(setup: impl FnOnce(&mut Window, &mut App) -> R + 'static) -> Component
where
    R: FnMut(&mut Window, &mut App) -> E + 'static,
    E: IntoElement,
{
    Component::build(Location::caller(), setup)
}

thread_local! {
    /// Hands a new instance's props signal from its setup to `Mounted::new`.
    static PENDING_PROPS: RefCell<Option<Box<dyn Any>>> = const { RefCell::new(None) };
}

/// A component with props that stay fresh, like React props.
///
/// `setup` runs once per instance and receives the props as a signal. Every
/// time the parent re-renders, the new props are written into that signal;
/// if they changed (`!=`), the component re-renders with them. Read them in
/// render with `props.with(..)` / `props.get()`.
///
/// ```no_run
/// # use ripplet::prelude::*;
/// fn badge(label: String, count: u32) -> Component {
///     component_props((label, count), |props| {
///         let hovered = signal(false);             // instance state survives
///         move |_, _| {
///             let (label, count) = props.get();    // always the latest props
///             div().child(format!("{label}: {count}"))
///         }
///     })
/// }
/// # fn main() {}
/// ```
#[track_caller]
pub fn component_props<P, R, E>(props: P, setup: impl FnOnce(Signal<P>) -> R + 'static) -> Component
where
    P: PartialEq + 'static,
    R: FnMut(&mut Window, &mut App) -> E + 'static,
    E: IntoElement,
{
    Component::with_props(Location::caller(), props, move |props, _, _| setup(props))
}

impl Component {
    pub(crate) fn with_props<P, R, E>(
        location: &'static Location<'static>,
        props: P,
        setup: impl FnOnce(Signal<P>, &mut Window, &mut App) -> R + 'static,
    ) -> Self
    where
        P: PartialEq + 'static,
        R: FnMut(&mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        // Exactly one of `setup` (new instance) or `update` (existing) runs.
        let slot = Rc::new(RefCell::new(Some(props)));
        let fresh = slot.clone();
        let mut component = Component::build(location, move |window, cx| {
            let props = signal(slot.borrow_mut().take().expect("props consumed once"));
            let render = setup(props, window, cx);
            // After setup, which may itself mount components (open a window).
            PENDING_PROPS.with(|p| *p.borrow_mut() = Some(Box::new(props)));
            render
        });
        component.update = Some(Box::new(move |any: &dyn Any| {
            if let (Some(signal), Some(new)) = (any.downcast_ref::<Signal<P>>(), fresh.borrow_mut().take()) {
                // Always store the latest props; re-render only if they differ.
                signal.update_if(|old| {
                    let changed = *old != new;
                    *old = new;
                    changed
                });
            }
        }));
        component
    }

    pub(crate) fn build<R, E>(
        location: &'static Location<'static>,
        setup: impl FnOnce(&mut Window, &mut App) -> R + 'static,
    ) -> Self
    where
        R: FnMut(&mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        let kind = kind_of(&setup);
        let setup: SetupFn = Box::new(move |window, cx| {
            let mut render = setup(window, cx);
            Box::new(move |window: &mut Window, cx: &mut App| render(window, cx).into_any_element())
        });
        Component {
            #[cfg(debug_assertions)]
            pass: PASS.with(|p| p.get()),
            key: positional_key(location),
            location,
            parent: current_owner(),
            kind,
            setup,
            cached: None,
            update: None,
        }
    }

    /// Gives this component an explicit identity. Use it for items of a list
    /// (like React's `key`), or to force a fresh instance by changing it.
    pub fn key(mut self, key: impl Into<ElementId>) -> Self {
        self.key = key.into();
        self
    }

    /// Lets GPUI skip this component entirely when an ancestor re-renders,
    /// unless its own signals changed. GPUI lays a cached view out from
    /// `style` alone (it is not measured from its content), so give it a
    /// definite size, e.g. `StyleRefinement::default().size_full()`.
    ///
    /// Its content is then laid out on its own, inside that size: it is not
    /// stretched by the parent's flex layout any more. Give the content's
    /// root `size_full()` (or `w_full()`) where it should fill the slot.
    ///
    /// Without caching, GPUI re-renders every view on the path from the
    /// window root to a changed view, plus their uncached children. That is
    /// usually cheap; cache large or expensive subtrees.
    pub fn cached(mut self, style: StyleRefinement) -> Self {
        self.cached = Some(style);
        self
    }
}

impl RenderOnce for Component {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        #[cfg(debug_assertions)]
        let pass = self.pass;
        let Component { key, location, parent, kind, setup, cached, update, .. } = self;
        let entity = window.with_global_id(key, |global_id, window| {
            window.with_element_state::<MountedSlot, _>(global_id, |existing, window| {
                #[cfg(debug_assertions)]
                if let Some(slot) = &existing {
                    warn_of_twin(slot.seen, pass, location, global_id);
                }
                // Another component under the same key is not an update of the
                // one that was there.
                #[allow(unused_mut)]
                let mut slot = match existing.filter(|slot| slot.kind == kind) {
                    Some(slot) => {
                        if let Some(update) = update
                            && let Some(props) = &slot.entity.read(cx).props
                        {
                            update(props.as_ref());
                        }
                        slot
                    }
                    None => {
                        let entity = cx.new(|cx| Mounted::new(location, parent, setup, false, window, cx));
                        let guard = entity.read(cx)._root.dispose_guard();
                        MountedSlot {
                            entity,
                            kind,
                            #[cfg(debug_assertions)]
                            seen: (0, location),
                            _guard: guard,
                        }
                    }
                };
                #[cfg(debug_assertions)]
                {
                    slot.seen = (pass, location);
                }
                (slot.entity.clone(), slot)
            })
        });
        match cached {
            Some(style) => entity.cached(style).into_any_element(),
            None => entity.into_any_element(),
        }
    }
}

/// Tells components apart by their setup closure: each one written in the
/// source has a type of its own.
fn kind_of<F: 'static>(_: &F) -> TypeId {
    TypeId::of::<F>()
}

/// What a parent keeps for a child component between frames. GPUI drops
/// element state the frame a child stops being rendered; the guard then
/// disposes the child's reactive scope (effects, cleanups, channels) right
/// away, instead of when GPUI later frees the view itself.
struct MountedSlot {
    entity: Entity<Mounted>,
    kind: TypeId,
    /// The pass of rendering that last had it, and where it was made.
    #[cfg(debug_assertions)]
    seen: (u64, &'static Location<'static>),
    _guard: ripplet_reactive::DisposeGuard,
}

/// The GPUI view behind every component: its reactive scope, the observer
/// that tracks what `render` reads, and the render closure itself.
pub struct Mounted {
    render: RenderFn,
    /// Where the component was created, for devtools.
    location: &'static Location<'static>,
    /// The nearest error boundary, which catches panics in setup and render.
    boundary: Option<crate::boundary::Boundary>,
    /// The instance's props signal (`Signal<P>`), for [`component_props`].
    props: Option<Box<dyn Any>>,
    observer: Observer,
    /// Set when something `render` read changed; cleared by each render.
    /// A render without it was caused by an ancestor (devtools call it
    /// wasted).
    changed: Rc<Cell<bool>>,
    // Declared after the observer, so dropped after it, disposing all owned
    // state; and before the scopes around it, whose signals its cleanups read.
    _root: Root,
    retained: Vec<Root>,
}

impl Mounted {
    pub(crate) fn new(
        location: &'static Location<'static>,
        parent: Option<NodeId>,
        setup: SetupFn,
        standalone: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let entity_id = cx.entity_id();
        let (root, (boundary, render)) = Root::with_parent(parent, || {
            if standalone || parent.is_none() {
                crate::here::provide(window);
            }
            // Counted when the scope is disposed: that's the unmount, even
            // when GPUI drops the view itself later.
            crate::devtools::mounted(location);
            ripplet_reactive::on_cleanup(move || crate::devtools::unmounted(location));
            let boundary = crate::boundary::Boundary::current();
            let render = crate::boundary::catch(boundary, || setup(window, cx));
            (boundary, render)
        });
        // Devtools' graph shows the scope at the `component(..)` call.
        ripplet_reactive::set_debug_location(root.id(), location);
        // A failed setup renders nothing; its boundary shows the fallback.
        let render =
            render.unwrap_or_else(|| Box::new(|_: &mut Window, _: &mut App| gpui::Empty.into_any_element()));
        let props = PENDING_PROPS.with(|p| p.borrow_mut().take());
        let changed = Rc::new(Cell::new(true));
        let observer = root.run(|| {
            let changed = changed.clone();
            Observer::new(move || {
                changed.set(true);
                scheduler::invalidate(entity_id);
            })
        });
        Mounted { render, location, boundary, props, observer, changed, retained: Vec::new(), _root: root }
    }

    /// Mounts a component as a standalone GPUI view, e.g. as a window root
    /// or inside an existing GPUI app: `cx.new(|cx| Mounted::from_component(c, window, cx))`.
    pub fn from_component(component: Component, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new(component.location, component.parent, component.setup, true, window, cx)
    }

    /// Keeps an extra reactive scope alive as long as this view.
    pub fn retain(&mut self, root: Root) {
        self.retained.push(root);
    }
}

impl Render for Mounted {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wasted = !self.changed.replace(false);
        // New props marked it changed in this very draw: no need for another.
        scheduler::rendered(cx.entity_id());
        let _render_timer = crate::devtools::rendered(self.location, wasted);
        let _trace = crate::trace::render(self.location, wasted, || self.observer.cause());
        let render = &mut self.render;
        let boundary = self.boundary;
        PositionalKeys::scope(|| {
            self.observer.track(|| crate::boundary::catch(boundary, || render(window, cx)))
        })
        .unwrap_or_else(|| gpui::Empty.into_any_element())
    }
}

// ---------------------------------------------------------------------------
// Positional identity: the n-th `component(...)` call at a given source
// location during one parent render gets key `(location, n)`. This lets a
// helper like `fn counter() -> Component` be used several times in a row
// without explicit keys, as long as the order is stable (React's rule of
// hooks, applied to children). Lists that reorder should use `.key(...)`.
// ---------------------------------------------------------------------------

struct PositionalKeys;

/// Runs `f` in a fresh positional-key scope: the first `component(..)` at
/// each call site inside gets index 0 again. For elements built outside a
/// component's render (virtual list rows), each under its own element id.
pub(crate) fn key_scope<R>(f: impl FnOnce() -> R) -> R {
    PositionalKeys::scope(f)
}

thread_local! {
    static KEY_SCOPES: RefCell<Vec<HashMap<&'static Location<'static>, u64>>> =
        const { RefCell::new(Vec::new()) };
}

/// Warns if another component of the same pass of rendering had this place
/// already: the two share one state, or throw each other out on every frame.
#[cfg(debug_assertions)]
fn warn_of_twin(
    before: (u64, &'static Location<'static>),
    pass: u64,
    now: &'static Location<'static>,
    id: &gpui::GlobalElementId,
) {
    if pass == 0 || before.0 != pass {
        return;
    }
    let key = id.last().map(|k| k.to_string()).unwrap_or_default();
    let text = format!(
        "two components side by side have the same key `{key}`, so they get in each other's way: {} and {now}. \
         Give each a `.key(..)` of its own",
        before.1
    );
    WARNED.with_borrow_mut(|told| {
        // Once for each place, not on every frame.
        if !told.iter().any(|(place, _)| *place == now) {
            eprintln!("ripplet: {text}");
            told.push((now, text));
        }
    });
}

/// What [`warn_of_twin`] has said on this thread.
#[cfg(feature = "test-support")]
pub(crate) fn warnings() -> Vec<String> {
    #[cfg(debug_assertions)]
    return WARNED.with_borrow(|told| told.iter().map(|(_, text)| text.clone()).collect());
    #[cfg(not(debug_assertions))]
    Vec::new()
}

#[cfg(debug_assertions)]
thread_local! {
    static WARNED: RefCell<Vec<(&'static Location<'static>, String)>> = const { RefCell::new(Vec::new()) };
    /// The pass of rendering going on, 0 outside of one, and how many there were.
    static PASS: Cell<u64> = const { Cell::new(0) };
    static PASSES: Cell<u64> = const { Cell::new(0) };
}

impl PositionalKeys {
    fn scope<R>(f: impl FnOnce() -> R) -> R {
        #[cfg(debug_assertions)]
        let outer = {
            PASSES.set(PASSES.get() + 1);
            PASS.replace(PASSES.get())
        };
        KEY_SCOPES.with(|s| s.borrow_mut().push(HashMap::new()));
        struct Pop {
            #[cfg(debug_assertions)]
            outer: u64,
        }
        impl Drop for Pop {
            fn drop(&mut self) {
                #[cfg(debug_assertions)]
                PASS.set(self.outer);
                KEY_SCOPES.with(|s| s.borrow_mut().pop());
            }
        }
        let _pop = Pop {
            #[cfg(debug_assertions)]
            outer,
        };
        f()
    }
}

fn positional_key(location: &'static Location<'static>) -> ElementId {
    let index = KEY_SCOPES.with(|s| {
        s.borrow_mut().last_mut().map_or(0, |seen| {
            let n = seen.entry(location).or_insert(0);
            *n += 1;
            *n - 1
        })
    });
    ElementId::NamedInteger(
        format!("ripplet@{}:{}:{}", location.file(), location.line(), location.column()).into(),
        index,
    )
}
