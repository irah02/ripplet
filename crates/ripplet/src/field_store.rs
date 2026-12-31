//! Field-level stores: `#[derive(FieldStore)]` gives a struct a companion store
//! with one signal per field.
//!
//! A [`Store<T>`](crate::Store) is one signal: everything that reads it
//! re-runs when any part changes. A field store splits a struct into a
//! signal per field, so a view that reads `doc.zoom` doesn't re-render when
//! `doc.title` changes:
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # #[derive(FieldStore, Clone, PartialEq)]
//! # struct Brush {
//! #     size: f32,
//! # }
//! #[derive(FieldStore, Clone, PartialEq)]
//! struct Doc {
//!     title: String,
//!     zoom: f32,
//!     #[store(nested)]
//!     brush: Brush, // Brush derives FieldStore too: doc.brush.size is a signal
//! }
//! # fn main() {
//! # let initial = Doc { title: String::new(), zoom: 1.0, brush: Brush { size: 1.0 } };
//! # let loaded = Doc { title: String::new(), zoom: 2.0, brush: Brush { size: 1.0 } };
//! # let history = UndoHistory::new();
//! let doc = field_store(initial);      // a DocStore, Copy
//! doc.zoom.set(2.0);                   // only readers of zoom update
//! doc.brush.size.update(|s| *s += 1.0);
//! let snapshot: Doc = doc.get();       // the whole value (reads every field)
//! doc.set(loaded);                     // sets only the fields that differ
//! doc.track(&history);                 // every field in undo snapshots
//! # }
//! ```
//!
//! Plain fields need `Clone + PartialEq`. The generated store is named
//! `<Type>Store` and has the struct's visibility; its fields keep theirs.

use crate::history::UndoHistory;

/// A struct with a field-level store. Implemented by `#[derive(FieldStore)]`.
pub trait FieldStore: Sized + 'static {
    /// The generated `<Type>Store`.
    type Store: FieldStoreOps<Value = Self>;

    /// Splits the value into its store's signals.
    fn into_store(self) -> Self::Store;
}

/// What every generated store can do as a whole.
pub trait FieldStoreOps: Copy + 'static {
    /// The struct this store holds, field by field.
    type Value;

    /// The whole value, read from every field (tracked).
    fn get(&self) -> Self::Value;

    /// The whole value, without subscribing.
    fn get_untracked(&self) -> Self::Value;

    /// Replaces the value in one batch, writing only the fields that differ.
    fn set(&self, value: Self::Value);

    /// Includes every field (nested ones too) in `history`'s undo snapshots,
    /// for the lifetime of the current scope.
    fn track(&self, history: &UndoHistory);
}

/// Creates the field-level store for `value`, owned by the current scope.
pub fn field_store<T: FieldStore>(value: T) -> T::Store {
    value.into_store()
}
