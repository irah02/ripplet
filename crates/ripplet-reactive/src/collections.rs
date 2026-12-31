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

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::hash::Hash;
use std::marker::PhantomData;
use std::rc::Rc;

use crate::runtime::{Debug, Kind, with_runtime};
use crate::{NodeId, Root, Signal, batch, current_owner, signal, untrack};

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
    owner: Option<NodeId>,
    asked: RefCell<Asked<K>>,
}

/// Which keys somebody asked for the existence of, and the signal that
/// tells them. Made when first asked, so a map read by value has none.
struct Asked<K: 'static> {
    keys: HashMap<K, Entry<()>>,
    /// How many there may be before those nobody waits for are dropped.
    limit: usize,
}

const FEW_ASKED: usize = 64;

struct Entry<V: 'static> {
    value: Signal<V>,
    /// Disposes the signal when dropped: a scope that is the signal itself,
    /// as a large map would feel a second node for each entry.
    _root: Root,
}

impl<V: 'static> Entry<V> {
    /// Finds contexts where `owner` does, but lives until it is dropped.
    fn new(owner: Option<NodeId>, value: V) -> Self {
        let debug = Debug::of::<V>();
        let value: Box<dyn Any> = Box::new(value);
        let value = Some(Rc::new(RefCell::new(value)));
        let id = with_runtime(|rt| rt.scoped(None, owner, || rt.create(Kind::Signal, value, true, debug)));
        Entry { value: Signal { id, _ty: PhantomData }, _root: Root { id } }
    }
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
            entries: signal(Entries {
                order: Vec::new(),
                index: HashMap::new(),
                owner: current_owner(),
                asked: RefCell::new(Asked { keys: HashMap::new(), limit: FEW_ASKED }),
            }),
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

    /// For the methods that write: like a write to a signal that is gone, one
    /// to a map that is gone does nothing.
    fn find_to_write(&self, key: &K) -> Option<Signal<V>> {
        self.entries.is_alive().then(|| self.find(key)).flatten()
    }

    fn find(&self, key: &K) -> Option<Signal<V>> {
        self.entries.with_untracked(|e| e.index.get(key).map(|e| e.value))
    }

    /// Subscribes whatever is running to `key` being added or removed.
    fn track_existence(&self, key: &K) {
        if !with_runtime(|rt| rt.is_tracking()) {
            return;
        }
        let mut unused = Vec::new();
        let exists = self.entries.with_untracked(|e| {
            let mut asked = e.asked.borrow_mut();
            if let Some(exists) = asked.keys.get(key) {
                return exists.value;
            }
            if asked.keys.len() >= asked.limit {
                let waited_for = |e: &mut Entry<()>| with_runtime(|rt| rt.has_subscribers(e.value.node_id()));
                unused.extend(asked.keys.extract_if(|_, e| !waited_for(e)));
                asked.limit = (2 * asked.keys.len()).max(FEW_ASKED);
            }
            let entry = Entry::new(e.owner, ());
            let value = entry.value;
            asked.keys.insert(key.clone(), entry);
            value
        });
        drop(unused);
        exists.track();
    }

    /// The signal that tells whether `key` exists, if somebody asked.
    fn existence(&self, key: &K) -> Option<Signal<()>> {
        self.entries.with_untracked(|e| e.asked.borrow().keys.get(key).map(|e| e.value))
    }

    /// The signal holding `key`'s value: hand it to a row component so the
    /// row reads and writes its own entry. Tracks whether the key exists.
    pub fn signal(&self, key: &K) -> Option<Signal<V>> {
        self.track_existence(key);
        self.find(key)
    }

    /// Reads `key`'s value. Tracks that key only (its value and existence).
    pub fn with<R>(&self, key: &K, f: impl FnOnce(Option<&V>) -> R) -> R {
        match self.find(key) {
            // Removing the key notifies its value's readers too.
            Some(value) => value.with(|v| f(Some(v))),
            None => {
                self.track_existence(key);
                f(None)
            }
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
        if !self.entries.is_alive() {
            return false;
        }
        let (existing, owner, exists) = self.entries.with_untracked(|e| {
            let exists = e.asked.borrow().keys.get(&key).map(|e| e.value);
            (e.index.get(&key).map(|e| e.value), e.owner, exists)
        });
        if let Some(existing) = existing {
            existing.set_always(value);
            return false;
        }
        let entry = Entry::new(owner, value);
        batch(|| {
            self.entries.update(|e| {
                e.order.push(key.clone());
                e.index.insert(key, entry);
            });
            if let Some(exists) = exists {
                exists.set_always(());
            }
        });
        true
    }

    /// Updates `key`'s value in place. Returns false if the key is absent.
    pub fn update(&self, key: &K, f: impl FnOnce(&mut V)) -> bool {
        match self.find_to_write(key) {
            Some(value) => {
                value.update(f);
                true
            }
            None => false,
        }
    }

    /// Updates `key`'s value, inserting `default()` first if it's absent.
    pub fn upsert(&self, key: K, default: impl FnOnce() -> V, f: impl FnOnce(&mut V)) {
        match self.find_to_write(&key) {
            Some(value) => value.update(f),
            None if !self.entries.is_alive() => {}
            None => {
                let mut value = default();
                f(&mut value);
                self.insert(key, value);
            }
        }
    }

    /// Removes `key`. Returns true if it was present.
    pub fn remove(&self, key: &K) -> bool {
        self.remove_all(std::slice::from_ref(key))
    }

    /// Removes every entry.
    pub fn clear(&self) {
        if !self.entries.is_alive() {
            return;
        }
        self.remove_all(&self.entries.with_untracked(|e| e.order.clone()));
    }

    /// Keeps only the entries for which `keep` returns true.
    pub fn retain(&self, mut keep: impl FnMut(&K, &V) -> bool) {
        if !self.entries.is_alive() {
            return;
        }
        let doomed: Vec<K> = self.entries.with_untracked(|e| {
            e.order.iter().filter(|k| !e.index[*k].value.with_untracked(|v| keep(k, v))).cloned().collect()
        });
        self.remove_all(&doomed);
    }

    /// Removes those of `keys` that exist, in one pass over the map. Returns
    /// whether there were any.
    fn remove_all(&self, keys: &[K]) -> bool {
        if !self.entries.is_alive()
            || !self.entries.with_untracked(|e| keys.iter().any(|k| e.index.contains_key(k)))
        {
            return false;
        }
        let mut removed = Vec::new();
        batch(|| {
            self.entries.update(|e| {
                removed.extend(keys.iter().filter_map(|k| e.index.remove(k)));
                let Entries { order, index, .. } = e;
                match keys {
                    [key] => order.retain(|k| k != key),
                    _ => order.retain(|k| index.contains_key(k)),
                }
            });
            // Readers of these keys re-run and find them gone.
            for entry in &removed {
                entry.value.update(|_| {});
            }
            for exists in keys.iter().filter_map(|k| self.existence(k)) {
                exists.set_always(());
            }
        });
        // Dispose the entries' signals after their readers have run: inside a
        // batch of the caller's that is when it ends.
        with_runtime(|rt| rt.dispose_later(removed.into_iter().map(|entry| entry._root)));
        true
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
