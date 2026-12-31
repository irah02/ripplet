//! Parts of an app that can be switched on and off while it runs.
//!
//! A [`Plugin`] has a `start` function that sets it up as a component's
//! setup does: it registers commands and shortcuts, creates signals and
//! effects, and adds views to places in the app ([`plugin_views`]). Switching the plugin off
//! undoes all of it at once, because everything it created belongs to one
//! scope.
//!
//! ```no_run
//! use ripplet::plugins::{Plugin, Plugins, add_plugin_view, plugin_views};
//! use ripplet::prelude::*;
//!
//! fn word_count(text: Signal<String>) -> Plugin {
//!     Plugin::new("word-count", "Word count", move || {
//!         let words = derived(move || text.with(|t| t.split_whitespace().count()));
//!         add_plugin_view("status-bar", move || div().child(format!("{} words", words.get())));
//!     })
//! }
//!
//! fn app() -> Component {
//!     component(|| {
//!         let text = signal(String::new());
//!         let plugins = Plugins::new([word_count(text)]);
//!         plugins.enable("word-count");
//!         move |_, _| div().child(text_area(text)).children(plugin_views("status-bar"))
//!     })
//! }
//! # fn main() {}
//! ```
//!
//! Plugins are compiled into the app. Those of other authors come as crates
//! with a function that returns a `Plugin`.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use gpui::{AnyElement, IntoElement, SharedString};
use ripplet_reactive::{
    NodeId, Root, Signal, current_owner, expect_context, on_cleanup, provide_context, signal, untrack,
    use_context, with_owner,
};

/// Something that can be switched on and off. See the [module docs](self).
#[derive(Clone)]
pub struct Plugin {
    id: SharedString,
    name: SharedString,
    start: Rc<dyn Fn()>,
}

impl Plugin {
    /// A plugin with a unique `id`, a `name` for people, and what to do when
    /// it is switched on.
    pub fn new(
        id: impl Into<SharedString>,
        name: impl Into<SharedString>,
        start: impl Fn() + 'static,
    ) -> Plugin {
        Plugin { id: id.into(), name: name.into(), start: Rc::new(start) }
    }
}

/// A plugin as listed by [`Plugins::list`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PluginInfo {
    /// Its unique id.
    pub id: SharedString,
    /// Its name for people.
    pub name: SharedString,
    /// Whether it is on.
    pub enabled: bool,
    /// Why it couldn't start, if it panicked the last time.
    pub error: Option<SharedString>,
}

struct Entry {
    plugin: Plugin,
    /// Everything it created. Dropping it switches the plugin off.
    running: Option<Root>,
    error: Option<SharedString>,
}

type View = Rc<dyn Fn() -> AnyElement>;

#[derive(Clone)]
struct Contribution {
    serial: u64,
    place: SharedString,
    owner: Option<NodeId>,
    view: View,
}

#[derive(Clone, Copy)]
struct Slots {
    views: Signal<Vec<Contribution>>,
    next: Signal<u64>,
}

/// The app's plugins. A cheap handle: copies share the same state.
#[derive(Clone, Copy)]
pub struct Plugins {
    entries: Signal<Vec<Entry>>,
    owner: Option<NodeId>,
}

impl Plugins {
    /// Makes `plugins` available, all switched off, and gives the current
    /// component and those inside it their [`plugin_views`]. Call it in the setup
    /// of the app's root component.
    pub fn new(plugins: impl IntoIterator<Item = Plugin>) -> Plugins {
        provide_context(Slots { views: signal(Vec::new()), next: signal(0) });
        let entries = plugins.into_iter().map(|plugin| Entry { plugin, running: None, error: None });
        let this = Plugins { entries: signal(entries.collect()), owner: current_owner() };
        // Stop them while the slots still exist.
        on_cleanup(move || this.disable_all());
        this
    }

    /// Switches a plugin on. Does nothing if it is on; returns whether it is
    /// on now. A plugin that panics while starting is switched off again,
    /// with the message in [`PluginInfo::error`].
    pub fn enable(&self, id: &str) -> bool {
        let find = |all: &Vec<Entry>| {
            let entry = all.iter().find(|e| e.plugin.id == id)?;
            Some((entry.plugin.start.clone(), entry.running.is_some()))
        };
        let Some((start, running)) = self.entries.with_untracked(find) else { return false };
        if running {
            return true;
        }
        let (scope, result) =
            with_owner(self.owner, || Root::new(|| untrack(|| catch_unwind(AssertUnwindSafe(|| start())))));
        let error = result.err().map(|panic| {
            let text = panic.downcast_ref::<String>().cloned();
            let text = text.or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()));
            SharedString::from(text.unwrap_or_else(|| "it panicked".into()))
        });
        let ok = error.is_none();
        let scope = ok.then_some(scope);
        self.change(id, |entry| {
            entry.running = scope;
            entry.error = error;
        });
        ok
    }

    /// Switches a plugin off: its commands, effects, state and views go.
    pub fn disable(&self, id: &str) {
        let mut running = None;
        self.change(id, |entry| running = entry.running.take());
        // Outside the update: its cleanups may use the plugins, too.
        drop(running);
    }

    fn disable_all(&self) {
        let ids =
            self.entries.with_untracked(|all| all.iter().map(|e| e.plugin.id.clone()).collect::<Vec<_>>());
        // In reverse, as later ones may build on earlier ones.
        ids.iter().rev().for_each(|id| self.disable(id));
    }

    /// Whether a plugin is on (tracked).
    pub fn is_enabled(&self, id: &str) -> bool {
        self.entries.with(|all| all.iter().any(|e| e.plugin.id == id && e.running.is_some()))
    }

    /// All plugins, in the order given (tracked), for a settings page.
    pub fn list(&self) -> Vec<PluginInfo> {
        let info = |e: &Entry| PluginInfo {
            id: e.plugin.id.clone(),
            name: e.plugin.name.clone(),
            enabled: e.running.is_some(),
            error: e.error.clone(),
        };
        self.entries.with(|all| all.iter().map(info).collect())
    }

    fn change(&self, id: &str, f: impl FnOnce(&mut Entry)) {
        untrack(|| {
            self.entries.update_if(|all| {
                let entry = all.iter_mut().find(|e| e.plugin.id == id);
                entry.map(f).is_some()
            })
        });
    }
}

/// Adds a view to the place named `place` until the current scope ends: for
/// use in a plugin's start function, or a component's setup. Needs
/// [`Plugins`] in a component around it.
pub fn add_plugin_view<E: IntoElement>(place: impl Into<SharedString>, view: impl Fn() -> E + 'static) {
    let slots: Slots = expect_context();
    let serial = slots.next.get_untracked();
    untrack(|| {
        slots.next.set(serial + 1);
        let view: View = Rc::new(move || view().into_any_element());
        let new = Contribution { serial, place: place.into(), owner: current_owner(), view };
        slots.views.update(|v| v.push(new));
    });
    on_cleanup(move || {
        if slots.views.is_alive() {
            slots.views.update(|v| v.retain(|c| c.serial != serial));
        }
    });
}

/// The views plugins added to the place named `name`, in the order they came.
/// Call in render: `.children(plugin_views("sidebar"))`. Empty without [`Plugins`].
pub fn plugin_views(name: &str) -> Vec<AnyElement> {
    let Some(slots) = use_context::<Slots>() else { return Vec::new() };
    let views = slots.views.with(|v| v.iter().filter(|c| c.place == name).cloned().collect::<Vec<_>>());
    views
        .into_iter()
        .map(|Contribution { serial, owner, view, .. }| {
            // A component of its own, inside the plugin's scope: it sees that
            // scope's context, and what the view reads redraws only it.
            with_owner(owner, || crate::component(move || move |_, _| view()))
                .key(("ripplet-slot", serial))
                .into_any_element()
        })
        .collect()
}
