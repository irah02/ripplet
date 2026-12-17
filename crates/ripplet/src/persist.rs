//! Signals that survive restarts, like `localStorage` / Zustand's `persist`.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # type Todo = u8;
//! # fn main() {
//! # let todo: Todo = 0;
//! let todos = persisted("todos", Vec::<Todo>::new());   // loads the saved value
//! todos.update(|t| t.push(todo));                      // saved automatically
//! # }
//! ```
//!
//! Values are stored as JSON in one file per app:
//! `$XDG_DATA_HOME/<app>/state.json` on Linux (`~/.local/share/...`),
//! `~/Library/Application Support/<app>/state.json` on macOS and
//! `%APPDATA%\<app>\state.json` on Windows. [`crate::App`] picks `<app>` from
//! its app id or title; call [`set_location`] to choose the file yourself.
//! Writes are batched (250 ms) and atomic (write + rename).

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use std::hash::Hash;

use ripplet_reactive::{Signal, SignalMap, effect, signal, untrack};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

struct Storage {
    path: Option<PathBuf>,
    values: BTreeMap<String, Value>,
    loaded: bool,
}

thread_local! {
    static STORAGE: RefCell<Storage> = const { RefCell::new(Storage { path: None, values: BTreeMap::new(), loaded: false }) };
    static SAVE_PENDING: Cell<bool> = const { Cell::new(false) };
}

/// Uses `path` as the state file (reloading it). Call before creating
/// persisted signals.
pub fn set_location(path: impl Into<PathBuf>) {
    STORAGE.with(|s| {
        let mut s = s.borrow_mut();
        s.path = Some(path.into());
        s.values.clear();
        s.loaded = false;
    });
}

/// The default state file for an app name: `state.json` in its
/// [`crate::data_dir_for`] folder.
pub fn default_location(app: &str) -> Option<PathBuf> {
    Some(crate::app::data_dir_for(app)?.join("state.json"))
}

pub(crate) fn set_default_location(app: &str) {
    let unset = STORAGE.with(|s| s.borrow().path.is_none());
    if unset && let Some(path) = default_location(app) {
        set_location(path);
    }
}

fn ensure_loaded(s: &mut Storage) {
    if s.loaded {
        return;
    }
    s.loaded = true;
    if let Some(path) = &s.path
        && let Ok(text) = std::fs::read_to_string(path)
    {
        match serde_json::from_str(&text) {
            Ok(values) => s.values = values,
            Err(e) => {
                // Start empty, but never overwrite what we couldn't read.
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                let backup = path.with_extension(format!("json.unreadable-{stamp}"));
                match std::fs::rename(path, &backup) {
                    Ok(()) => eprintln!(
                        "ripplet: state file {} is unreadable ({e}); moved it to {}",
                        path.display(),
                        backup.display()
                    ),
                    Err(io) => {
                        eprintln!(
                            "ripplet: state file {} is unreadable ({e}) and can't be moved aside ({io}); \
                             not saving to it",
                            path.display()
                        );
                        s.path = None;
                    }
                }
            }
        }
    }
}

/// A signal initialised from storage (or `default`) and saved on every change.
/// Without a storage location (see [`set_location`]) it behaves like a plain signal.
pub fn persisted<T>(key: &str, default: T) -> Signal<T>
where
    T: Serialize + DeserializeOwned + 'static,
{
    let value = signal(load(key).unwrap_or(default));
    save_on_change(key, move || value.with(|v| serde_json::to_value(v)));
    value
}

/// Like [`persisted`], for a type that isn't stored as itself: `save`
/// converts the value to a serializable form, and `load` converts it back
/// (`None` when the stored form no longer means anything, say an option that
/// was removed, which falls back to `default`).
///
/// Use it for types with borrowed data, types from other crates, or to store
/// a stable name instead of a value whose shape might change:
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # fn main() {
/// // Which panel is open, stored by name.
/// let panel: Signal<Option<&'static str>> = persisted_with(
///     "panel",
///     Some("thumbnails"),
///     |p| p.map(str::to_string),
///     |name: Option<String>| match name.as_deref() {
///         None => Some(None),
///         Some(n) => ["thumbnails", "outline"].into_iter().find(|p| *p == n).map(Some),
///     },
/// );
/// # }
/// ```
pub fn persisted_with<T, S>(
    key: &str,
    default: T,
    save: impl Fn(&T) -> S + 'static,
    load_from: impl FnOnce(S) -> Option<T>,
) -> Signal<T>
where
    T: 'static,
    S: Serialize + DeserializeOwned,
{
    let value = signal(load::<S>(key).and_then(load_from).unwrap_or(default));
    save_on_change(key, move || value.with(|v| serde_json::to_value(save(v))));
    value
}

/// A [`SignalMap`] initialised from storage and saved on every change, like
/// [`persisted`]. Stored as a list of `[key, value]` pairs, so keys needn't
/// be strings. Reading a key still tracks that key only; saving reads them
/// all, batched like every other write.
pub fn persisted_map<K, V>(key: &str) -> SignalMap<K, V>
where
    K: Clone + Eq + Hash + Serialize + DeserializeOwned + 'static,
    V: Serialize + DeserializeOwned + 'static,
{
    let map = SignalMap::from_iter_untracked(load::<Vec<(K, V)>>(key).unwrap_or_default());
    save_on_change(key, move || {
        let pairs = map
            .keys()
            .into_iter()
            .filter_map(|k| map.with(&k, |v| v.map(|v| (serde_json::to_value(&k), serde_json::to_value(v)))))
            .map(|(k, v)| Ok(Value::Array(vec![k?, v?])))
            .collect::<Result<Vec<_>, serde_json::Error>>()?;
        Ok(Value::Array(pairs))
    });
    map
}

/// The stored value for `key`, if there is one and it fits `T`.
fn load<T: DeserializeOwned>(key: &str) -> Option<T> {
    STORAGE.with(|s| {
        let mut s = s.borrow_mut();
        ensure_loaded(&mut s);
        let stored = s.values.get(key)?.clone();
        match serde_json::from_value(stored.clone()) {
            Ok(value) => Some(value),
            Err(e) => {
                // The type changed since it was saved: keep the old value
                // in the file under another key instead of overwriting it.
                eprintln!("ripplet: stored `{key}` doesn't fit its type ({e}); kept as `{key}~unreadable`");
                s.values.insert(format!("{key}~unreadable"), stored);
                None
            }
        }
    })
}

/// Saves `to_json()` under `key` whenever what it reads changes (not on the
/// first run, so loading doesn't rewrite the file).
fn save_on_change(key: &str, to_json: impl Fn() -> Result<Value, serde_json::Error> + 'static) {
    let key = key.to_string();
    let mut first = true;
    effect(move || {
        let json = to_json();
        if std::mem::take(&mut first) {
            return;
        }
        match json {
            Ok(json) => untrack(|| store(&key, json)),
            Err(e) => eprintln!("ripplet: can't persist `{key}`: {e}"),
        }
    });
}

fn store(key: &str, json: Value) {
    STORAGE.with(|s| s.borrow_mut().values.insert(key.to_string(), json));
    if crate::scheduler::is_installed() {
        if !SAVE_PENDING.with(|p| p.replace(true)) {
            crate::scheduler::spawn_local(async {
                crate::scheduler::sleep(Duration::from_millis(250)).await;
                SAVE_PENDING.with(|p| p.set(false));
                flush();
            })
            .detach();
        }
    } else {
        flush();
    }
}

/// Writes pending changes now (also happens automatically).
pub fn flush() {
    let (path, text) = STORAGE.with(|s| {
        let s = s.borrow();
        (s.path.clone(), serde_json::to_string_pretty(&s.values).unwrap_or_default())
    });
    if let Some(path) = path
        && let Err(e) = write_atomic(&path, text.as_bytes())
    {
        eprintln!("ripplet: can't save state to {}: {e}", path.display());
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripplet_reactive::Root;

    #[test]
    fn values_round_trip_through_the_state_file() {
        let dir = std::env::temp_dir().join(format!("ripplet-persist-{}", std::process::id()));
        let file = dir.join("state.json");
        let _ = std::fs::remove_dir_all(&dir);
        set_location(&file);

        let (root, todos) = Root::new(|| persisted("todos", vec!["a".to_string()]));
        assert_eq!(todos.get(), vec!["a"]);
        assert!(!file.exists(), "loading the default doesn't write");
        todos.update(|t| t.push("b".into()));
        drop(root);
        assert!(std::fs::read_to_string(&file).unwrap().contains("\"b\""));

        set_location(&file); // simulate a restart
        let (_root, again) = Root::new(|| persisted("todos", Vec::<String>::new()));
        assert_eq!(again.get(), vec!["a", "b"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn converted_values_round_trip_and_unknown_ones_fall_back() {
        let dir = std::env::temp_dir().join(format!("ripplet-persist-with-{}", std::process::id()));
        let file = dir.join("state.json");
        let _ = std::fs::remove_dir_all(&dir);
        set_location(&file);
        const PANELS: [&str; 2] = ["thumbnails", "outline"];
        let open = || {
            persisted_with(
                "panel",
                "thumbnails",
                |p: &&'static str| p.to_string(),
                |name: String| PANELS.into_iter().find(|p| *p == name),
            )
        };

        let (root, panel) = Root::new(open);
        assert_eq!(panel.get(), "thumbnails");
        panel.set("outline");
        drop(root);
        assert!(std::fs::read_to_string(&file).unwrap().contains("\"outline\""));

        set_location(&file); // restart: the stored name comes back as the value
        let (root, panel) = Root::new(open);
        assert_eq!(panel.get(), "outline");
        drop(root);

        // A name that no longer means anything falls back to the default.
        std::fs::write(&file, r#"{"panel": "layers"}"#).unwrap();
        set_location(&file);
        let (_root, panel) = Root::new(open);
        assert_eq!(panel.get(), "thumbnails");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn maps_round_trip_with_non_string_keys() {
        let dir = std::env::temp_dir().join(format!("ripplet-persist-map-{}", std::process::id()));
        let file = dir.join("state.json");
        let _ = std::fs::remove_dir_all(&dir);
        set_location(&file);

        let (root, unread) = Root::new(|| persisted_map::<u32, Vec<String>>("unread"));
        assert!(unread.is_empty());
        unread.insert(7, vec!["hi".into()]);
        unread.update(&7, |v| v.push("there".into()));
        unread.insert(9, vec![]);
        unread.remove(&9);
        drop(root);

        set_location(&file);
        let (_root, again) = Root::new(|| persisted_map::<u32, Vec<String>>("unread"));
        assert_eq!(again.keys(), vec![7]);
        assert_eq!(again.get(&7), Some(vec!["hi".to_string(), "there".to_string()]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unreadable_state_file_is_moved_aside_not_overwritten() {
        let dir = std::env::temp_dir().join(format!("ripplet-persist-bad-{}", std::process::id()));
        let file = dir.join("state.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&file, "{ not json").unwrap();
        set_location(&file);

        let (_root, n) = Root::new(|| persisted("n", 1));
        assert_eq!(n.get(), 1);
        let backups: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains("unreadable"))
            .collect();
        assert_eq!(backups.len(), 1, "the bad file was kept");
        assert_eq!(std::fs::read_to_string(backups[0].path()).unwrap(), "{ not json");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
