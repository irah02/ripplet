//! [`SignalMap`]: a reactive map where each key is its own signal.
//!
//! With a plain `Signal<HashMap<K, V>>`, changing one value notifies
//! everything that read the map. A `SignalMap` tracks finer:
//!
//! * reading a key ([`SignalMap::get`], [`SignalMap::with`]) subscribes to
//!   that key's value only, plus whether it exists;
//! * reading the key set ([`SignalMap::keys`], [`SignalMap::len`])
//!   subscribes to inserts and removals, not to value changes.
//!
//! Updating `messages["chat-42"]` re-renders the views showing chat 42, not
//! the chat list and not other chats.

use std::collections::HashMap;
use std::fmt;
use std::hash::Hash;

use crate::{Root, Signal, batch, current_owner, signal, untrack};

/// See the [module docs](self). A `Copy` handle, like [`Signal`].
pub struct SignalMap<K: 'static, V: 'static> {
    entries: Signal<Entries<K, V>>,
}

impl<K, V> Clone for SignalMap<K, V> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<K, V> Copy for SignalMap<K, V> {}

impl<K, V> fmt::Debug for SignalMap<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignalMap").finish_non_exhaustive()
    }
}

struct Entries<K: 'static, V: 'static> {
    /// Keys in insertion order.
    order: Vec<K>,
    index: HashMap<K, Entry<V>>,
    /// The scope new entries' signals are created under (for context).
    owner: Option<crate::NodeId>,
}

struct Entry<V: 'static> {
    value: Signal<V>,
    // Dropping the root disposes the value signal.
    _root: Root,
}

/// Creates an empty [`SignalMap`].
pub fn signal_map<K, V>() -> SignalMap<K, V>
where
    K: Clone + Eq + Hash + 'static,
    V: 'static,
{
    SignalMap::new()
}

impl<K, V> SignalMap<K, V>
where
    K: Clone + Eq + Hash + 'static,
    V: 'static,
{
    /// An empty map, owned by the current scope (entries are freed with it).
    pub fn new() -> Self {
        SignalMap {
            entries: signal(Entries { order: Vec::new(), index: HashMap::new(), owner: current_owner() }),
        }
    }

    /// Creates a map with `items`.
    pub fn from_iter_untracked(items: impl IntoIterator<Item = (K, V)>) -> Self {
        let map = Self::new();
        untrack(|| {
            for (k, v) in items {
                map.insert(k, v);
            }
        });
        map
    }

    /// The signal holding `key`'s value: hand it to a row component so the
    /// row reads and writes its own entry. Tracks whether the key exists.
    pub fn signal(&self, key: &K) -> Option<Signal<V>> {
        self.entries.with(|e| e.index.get(key).map(|e| e.value))
    }

    /// Reads `key`'s value. Tracks that key only (its value and existence).
    pub fn with<R>(&self, key: &K, f: impl FnOnce(Option<&V>) -> R) -> R {
        match self.signal(key) {
            Some(value) => value.with(|v| f(Some(v))),
            None => f(None),
        }
    }

    /// Whether `key` is present. Tracks the key's existence.
    pub fn contains_key(&self, key: &K) -> bool {
        self.signal(key).is_some()
    }

    /// The keys, in insertion order. Tracks inserts and removals only.
    pub fn keys(&self) -> Vec<K> {
        self.entries.with(|e| e.order.clone())
    }

    /// Number of entries. Tracks inserts and removals only.
    pub fn len(&self) -> usize {
        self.entries.with(|e| e.order.len())
    }

    /// `true` when the map has no entries (tracked, like [`len`](Self::len)).
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Sets `key` to `value`. Returns true if the key is new. Replacing an
    /// existing value notifies that key's readers only.
    pub fn insert(&self, key: K, value: V) -> bool {
        if let Some(existing) = self.entries.with_untracked(|e| e.index.get(&key).map(|e| e.value)) {
            existing.set_always(value);
            return false;
        }
        let owner = self.entries.with_untracked(|e| e.owner);
        let (root, value) = Root::with_parent(owner, move || signal(value));
        self.entries.update(|e| {
            e.order.push(key.clone());
            e.index.insert(key, Entry { value, _root: root });
        });
        true
    }

    /// Updates `key`'s value in place. Returns false if the key is absent.
    pub fn update(&self, key: &K, f: impl FnOnce(&mut V)) -> bool {
        match self.entries.with_untracked(|e| e.index.get(key).map(|e| e.value)) {
            Some(value) => {
                value.update(f);
                true
            }
            None => false,
        }
    }

    /// Updates `key`'s value, inserting `default()` first if it's absent.
    pub fn upsert(&self, key: K, default: impl FnOnce() -> V, f: impl FnOnce(&mut V)) {
        match self.entries.with_untracked(|e| e.index.get(&key).map(|e| e.value)) {
            Some(value) => value.update(f),
            None => {
                let mut value = default();
                f(&mut value);
                self.insert(key, value);
            }
        }
    }

    /// Removes `key`. Returns true if it was present.
    pub fn remove(&self, key: &K) -> bool {
        let Some(value) = self.entries.with_untracked(|e| e.index.get(key).map(|e| e.value)) else {
            return false;
        };
        let mut removed = None;
        batch(|| {
            // Readers of this key re-run and find it gone.
            value.update(|_| {});
            self.entries.update(|e| {
                e.order.retain(|k| k != key);
                removed = e.index.remove(key);
            });
        });
        // Dispose the entry's signal after its readers were notified.
        drop(removed);
        true
    }

    /// Removes every entry.
    pub fn clear(&self) {
        let mut removed = Vec::new();
        batch(|| {
            self.entries.with_untracked(|e| e.index.values().for_each(|entry| entry.value.update(|_| {})));
            self.entries.update(|e| {
                e.order.clear();
                removed.extend(e.index.drain().map(|(_, v)| v));
            });
        });
        drop(removed);
    }

    /// Keeps only the entries for which `keep` returns true.
    pub fn retain(&self, mut keep: impl FnMut(&K, &V) -> bool) {
        let doomed: Vec<K> = self.entries.with_untracked(|e| {
            e.order.iter().filter(|k| !e.index[*k].value.with_untracked(|v| keep(k, v))).cloned().collect()
        });
        batch(|| {
            for k in &doomed {
                self.remove(k);
            }
        });
    }
}

impl<K, V> SignalMap<K, V>
where
    K: Clone + Eq + Hash + 'static,
    V: Clone + 'static,
{
    /// `key`'s value, cloned. Tracks that key only.
    pub fn get(&self, key: &K) -> Option<V> {
        self.with(key, |v| v.cloned())
    }

    /// `key`'s value without tracking.
    pub fn get_untracked(&self, key: &K) -> Option<V> {
        untrack(|| self.get(key))
    }

    /// All entries in insertion order. Tracks everything: prefer
    /// [`SignalMap::keys`] plus per-key reads in rows.
    pub fn entries(&self) -> Vec<(K, V)> {
        self.keys().into_iter().filter_map(|k| self.get(&k).map(|v| (k, v))).collect()
    }
}

impl<K, V> Default for SignalMap<K, V>
where
    K: Clone + Eq + Hash + 'static,
    V: 'static,
{
    fn default() -> Self {
        Self::new()
    }
}
