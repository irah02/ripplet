//! Signals that survive restarts, like `localStorage` / Zustand's `persist`.
//!
//! ```ignore
//! let todos = persisted("todos", Vec::<Todo>::new());   // loads the saved value
//! todos.update(|t| t.push(todo));                      // saved automatically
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

use ripplet_reactive::{Signal, effect, signal, untrack};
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

/// The default state file for an app name, per platform conventions.
pub fn default_location(app: &str) -> Option<PathBuf> {
    let app: String =
        app.chars().map(|c| if c.is_alphanumeric() || "._-".contains(c) { c } else { '-' }).collect();
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(target_os = "windows") {
        env("APPDATA")
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        env("XDG_DATA_HOME").or_else(|| env("HOME").map(|h| h.join(".local/share")))
    }?;
    Some(base.join(app).join("state.json"))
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
    let initial = STORAGE.with(|s| {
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
    });
    let value = signal(initial.unwrap_or(default));
    let key = key.to_string();
    let mut first = true;
    effect(move || {
        let json = value.with(|v| serde_json::to_value(v));
        if std::mem::take(&mut first) {
            return; // don't rewrite what we just loaded
        }
        match json {
            Ok(json) => untrack(|| store(&key, json)),
            Err(e) => eprintln!("ripplet: can't persist `{key}`: {e}"),
        }
    });
    value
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
