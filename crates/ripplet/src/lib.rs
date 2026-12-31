//! # Ripplet
//!
//! A reactive application framework for [GPUI](https://www.gpui.rs), the GPU
//! UI toolkit behind the Zed editor. Ripplet is to GPUI roughly what
//! Solid/React/Next are to the DOM:
//!
//! * **Fine-grained reactivity** (Solid): `signal`, `derived`/`derived_with_previous`,
//!   `effect`, `batch`, `untrack`: `Copy` handles that drop straight into
//!   GPUI event handlers. No `cx.listener`, no manual `cx.notify()`.
//! * **Components** (React/Solid): `component(|| { setup; move |_, _| render })`.
//!   Setup runs once; render re-runs when a signal it read changes. Use
//!   `.cached(style)` to let GPUI skip a subtree whose signals did not change.
//! * **Context** (React): `provide_context` / `use_context` across the tree.
//! * **Async data** (Solid `createResource` / React Query): `resource`.
//! * **Routing & layouts** (Next.js): `Router`, `link`, `use_navigator`.
//! * **App bootstrap**: `RippletApp::new("title").run(root)`.
//! * **Custom pixels**: [`paint::FrameImages`] paints CPU-rendered images,
//!   reusing unchanged ones and freeing stale GPU textures for you.
//! * **Motion**: [`animation`] springs, tweens and a frame clock.
//!
//! ```no_run
//! use ripplet::prelude::*;
//!
//! fn main() {
//!     RippletApp::new("Counter").run(|| {
//!         component(|| {
//!             let count = signal(0);
//!             move |_, _| {
//!                 ui::page().p_8().child(
//!                     ui::button("inc", format!("Clicked {} times", count.get()), Variant::Primary)
//!                         .on_click(move |_, _, _| count.update(|n| *n += 1)),
//!                 )
//!             }
//!         })
//!     });
//! }
//! ```

#![warn(missing_docs)]
pub mod animation;
mod announce;
pub(crate) mod app;
mod app_menu;
pub mod automation;
#[cfg(doctest)]
mod book;
mod boundary;
mod bridge;
pub mod clipboard;
pub mod command;
mod component;
pub mod controls;
pub mod devtools;
pub mod dialogs;
pub mod dnd;
pub mod dock;
mod exit;
mod feed;
mod field_store;
mod fit_panes;
pub mod flight_recorder;
pub mod focus;
pub mod form;
pub mod grid;
mod here;
pub mod history;
pub mod icons;
mod image;
mod input;
pub mod inspector;
mod labelled;
mod list;
mod measure;
mod menu;
mod motion;
mod notify;
mod old_names;
mod overlay;
pub mod paint;
mod palette;
#[cfg(feature = "persist")]
pub mod persist;
#[cfg(feature = "test-support")]
mod picture;
pub mod plugins;
pub mod pointer;
mod private;

pub mod crash_recovery;
#[cfg(feature = "persist")]
mod remember;
mod resource;
mod router;
mod scheduler;
mod scrollbar;
mod shortcut;
mod split;
mod store;
mod tabs;
mod task;
mod timed;
pub mod timeline;
mod tree;
pub mod ui;
pub mod unsaved;
pub mod viewport;
pub mod widgets;

pub use app::{
    NewWindow, OpeningWindow, RippletApp, app_data_dir, data_dir_for, open_window, program, window_size,
};
pub use app_menu::{AppMenu, app_menus, app_menus_once, menu_bar, menu_bar_keys};
pub use boundary::{ErrorReset, error_boundary, suspense};
pub use bridge::{Sender, channel, listen};
#[cfg(feature = "tokio")]
pub use bridge::{set_tokio_handle, spawn_tokio, tokio_handle};
pub use command::{Args, Command, CommandInfo, Param, ParamKind};
pub use component::{Component, Mounted, component, component_props, component_with};
pub use controls::{Select, checkbox, field, segmented, select, switch};
pub use dnd::DragDrop;
pub use dock::{Dock, DockLayout, DockZone, dock};
pub use feed::{Feed, feed};
pub use field_store::{FieldStore, FieldStoreOps, field_store};
pub use form::{Field, Form, form, rules};
pub use grid::{Column, DataGrid};
pub use history::UndoHistory;
pub use icons::{Icon, icon};
pub use image::{Image, ImageData, image};
pub use input::{
    SelectableText, TextArea, TextInput, first_baseline, selectable_text, text_area, text_input,
};
pub use list::{Keyed, ListHandle, ListSource, keyed, variable_list, virtual_list};
pub use measure::{Measured, measure};
pub use menu::{ContextMenu, MenuItem, context_menu, menu, popover, tooltip};
pub use motion::{reduced_motion, set_reduced_motion};
pub use notify::{Notification, dismiss_notification, notify};
pub use palette::command_palette;
#[cfg(feature = "persist")]
pub use persist::{persisted, persisted_map, persisted_with};
pub use plugins::{Plugin, Plugins, add_plugin_view, plugin_views};
pub use pointer::{DragEvent, DragPhase, drag_area};
pub use resource::{AsyncState, Resource, resource};
/// `#[derive(FieldStore)]`: a field-level store (see [`FieldStore`]).
pub use ripplet_macros::{FieldStore, Inspect};
pub use widgets::{GradientStop, color_picker, curves, gradient_editor, number_field, slider};
#[cfg(feature = "test-support")]
pub mod testing;
// Without `test-support`, only the flight recorder and devtools use it.
#[cfg_attr(not(feature = "test-support"), allow(dead_code, unused_must_use))]
mod trace;
pub use announce::announce;
pub use exit::on_exit;
#[allow(deprecated)]
pub use old_names::{
    App, ForEach, SharedPane, SharedSpace, contribute, for_each, restartable, set_app_menus, share_space,
    slot, spawn_local, task,
};
#[allow(deprecated)]
pub use ripplet_macros::Store;
#[allow(deprecated)]
pub use ripplet_reactive::{create_signal, memo};

/// Renamed to [`crash_recovery`].
#[deprecated(since = "3.0.0", note = "renamed to `crash_recovery`")]
pub mod recovery {
    pub use crate::crash_recovery::*;
}

/// Renamed to [`flight_recorder`].
#[deprecated(since = "3.0.0", note = "renamed to `flight_recorder`")]
pub mod recorder {
    pub use crate::flight_recorder::*;
}
pub use fit_panes::{FitPane, PaneSpace, fit_panes};
pub use labelled::{Labelled, labelled};
pub use overlay::{Toast, ToastKind, modal, toast, toaster, wide_modal};
pub use router::{Navigator, Params, Router, link, use_navigator};
pub use scheduler::{init, sleep, spawn_background, spawn_for, spawn_ui};
pub use scrollbar::{Scrollable, scrollbar, scrollbar_x};
pub use shortcut::{shortcut, shortcut_when, shortcut_while_typing};
pub use split::{Split, split};
pub use store::{Dispatch, Store, reducer, store};
pub use tabs::{TabBar, tab_bar};
pub use task::{TaskCtx, TaskHandle, TaskSource, TaskStatus, cancellable_task, latest_task};
pub use timed::{debounced, throttled};
pub use timeline::{Clip, Timeline, timeline};
pub use tree::{TreeItem, TreeView, tree_view};
pub use viewport::{Guide, GuideAxis, Viewport, viewport};

pub use gpui;
pub use ripplet_reactive as reactive;
pub use ripplet_reactive::{
    DisposeGuard, Effect, Memo, Prop, ReadSignal, Root, Signal, SignalMap, WriteSignal, batch, derived,
    derived_with_previous, effect, expect_context, on_cleanup, provide_context, signal, signal_map,
    split_signal, untrack, use_context, watch,
};

/// Everything you usually need: Ripplet plus GPUI's element and styling traits.
pub mod prelude {
    pub use crate::command::{self, Args, Command, Param};
    pub use crate::inspector::{Choices, inspector};
    #[cfg(feature = "tokio")]
    pub use crate::spawn_tokio;
    pub use crate::ui::{self, Theme, Variant, use_theme};
    #[allow(deprecated)]
    pub use crate::{
        App, ForEach, SharedPane, contribute, for_each, memo, restartable, set_app_menus, share_space, slot,
        spawn_local, task,
    };
    pub use crate::{
        AppMenu, Notification, app_menus, app_menus_once, dismiss_notification, menu_bar, notify,
    };
    pub use crate::{
        AsyncState, Component, Memo, Navigator, Params, Prop, Resource, RippletApp, Router, Signal, TaskCtx,
        TaskHandle, TaskSource, TaskStatus, TextArea, TextInput, batch, cancellable_task, component,
        component_props, component_with, debounced, derived, derived_with_previous, effect, expect_context,
        latest_task, link, on_cleanup, on_exit, provide_context, resource, signal, sleep, spawn_background,
        spawn_for, spawn_ui, text_area, text_input, throttled, untrack, use_context, use_navigator, watch,
    };
    pub use crate::{
        Clip, Column, DataGrid, Dock, DockLayout, DragDrop, Plugin, Plugins, Timeline, Viewport,
        add_plugin_view, dock, plugin_views, scrollbar, timeline, viewport,
    };
    pub use crate::{ContextMenu, Image, ImageData, MenuItem, context_menu, image, menu, popover, tooltip};
    pub use crate::{
        Dispatch, Feed, FieldStore, FieldStoreOps, Keyed, ListHandle, SignalMap, Store, feed, field_store,
        keyed, reducer, signal_map, store, variable_list, virtual_list,
    };
    pub use crate::{
        DragEvent, DragPhase, GradientStop, color_picker, curves, drag_area, gradient_editor, number_field,
        slider,
    };
    pub use crate::{ErrorReset, UndoHistory, command_palette, error_boundary, suspense};
    pub use crate::{Field, Form, checkbox, field, form, labelled, rules, segmented, select, switch};
    pub use crate::{FitPane, fit_panes, measure};
    pub use crate::{Icon, Inspect, TabBar, TreeItem, icon, tab_bar, tree_view};
    pub use crate::{NewWindow, Sender, channel, listen, open_window, window_size};
    pub use crate::{SelectableText, selectable_text};
    pub use crate::{modal, shortcut, shortcut_when, shortcut_while_typing, split, toast, wide_modal};
    #[cfg(feature = "persist")]
    pub use crate::{persisted, persisted_map, persisted_with};
    pub use gpui::prelude::*;
    pub use gpui::{
        AnyElement, Div, ElementId, Hsla, SharedString, StyleRefinement, Window, div, hsla, px, rems,
    };
}
