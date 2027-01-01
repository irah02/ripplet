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
//! Writes are batched (250 ms), atomic (write + rename) and done on a thread of
//! their own. Several running copies of an app can share the file: each writes
//! only the values it changed, and for one that two of them changed, the later
//! write counts.
//!
//! The file as it was before this run's first change is kept beside it, as
//! `state.json.backup`. If `state.json` can't be read one day, it is moved
//! aside and the app goes on with the backup.
//!
//! * [`migrate`] brings values saved by an older version of the app up to date.
//! * [`save_profile`] and [`use_profile`] keep several sets of settings.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{OnceLock, mpsc};
use std::time::Duration;

use std::hash::Hash;

use ripplet_reactive::{Signal, SignalMap, effect, signal, untrack};
use serde::Serialize;
use serde::de::DeserializeOwned;
/// A saved value, as JSON.
pub use serde_json::Value;

struct Storage {
    path: Option<PathBuf>,
    values: BTreeMap<String, Value>,
    loaded: bool,
    /// The keys whose value the file doesn't have yet.
    changed: BTreeSet<String>,
}

thread_local! {
    static STORAGE: RefCell<Storage> = const { RefCell::new(Storage { path: None, values: BTreeMap::new(), loaded: false, changed: BTreeSet::new() }) };
    static SAVE_PENDING: Cell<bool> = const { Cell::new(false) };
}

/// Uses `path` as the state file (reloading it). Call before creating
/// persisted signals.
pub fn set_location(path: impl Into<PathBuf>) {
    flush(); // changes still waiting to be saved belong to the old file
    STORAGE.with(|s| {
        let mut s = s.borrow_mut();
        s.path = Some(path.into());
        s.values.clear();
        s.loaded = false;
        s.changed.clear();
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
    let Some(path) = &s.path else {
        #[cfg(debug_assertions)]
        if !crate::scheduler::is_installed() {
            eprintln!(
                "ripplet: persisted state was made before `App::run`, which knows where it is kept: it \
                 starts from its default every time. Make it inside the closure given to `run`"
            );
        }
        return;
    };
    match read_state(path) {
        Ok(values) => s.values = values,
        Err(e) => {
            eprintln!("ripplet: can't use state file {} ({e}); not saving to it", path.display());
            s.path = None;
        }
    }
}

/// What the state file holds; nothing if there is none. One that makes no
/// sense is moved aside first: never overwrite what we couldn't read.
fn read_state(path: &Path) -> std::io::Result<BTreeMap<String, Value>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(e),
    };
    match serde_json::from_slice(&bytes) {
        Ok(values) => Ok(values),
        Err(e) => {
            let stamp =
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let backup = path.with_extension(format!("json.unreadable-{stamp}"));
            std::fs::rename(path, &backup)?;
            eprintln!(
                "ripplet: state file {} is unreadable ({e}); moved it to {}",
                path.display(),
                backup.display()
            );
            let older = std::fs::read(beside(path, "backup")).ok();
            let values = older.and_then(|bytes| serde_json::from_slice(&bytes).ok());
            if values.is_some() {
                eprintln!("ripplet: using its backup, from before the last change of an earlier run");
            }
            Ok(values.unwrap_or_default())
        }
    }
}

/// `state.json.backup`, say, for the state file `path`.
fn beside(path: &Path, what: &str) -> PathBuf {
    path.with_extension(format!("json.{what}"))
}

thread_local! {
    /// The persisted signals there are, by key, for [`save_profile`] and
    /// [`use_profile`].
    static LIVE: RefCell<BTreeMap<String, Vec<Live>>> = const { RefCell::new(BTreeMap::new()) };
    static NEXT_LIVE: Cell<u64> = const { Cell::new(0) };
}

#[derive(Clone)]
struct Live {
    id: u64,
    read: Rc<dyn Fn() -> Option<Value>>,
    /// Takes a value over, if it fits.
    write: Rc<dyn Fn(Value) -> Result<(), String>>,
}

/// Lets profiles read and write the signal behind `key`, as long as the
/// current scope lasts.
pub(crate) fn live(
    key: &str,
    read: impl Fn() -> Result<Value, serde_json::Error> + 'static,
    write: impl Fn(Value) -> Result<(), String> + 'static,
) {
    let id = NEXT_LIVE.replace(NEXT_LIVE.get() + 1);
    let live = Live { id, read: Rc::new(move || untrack(|| read().ok())), write: Rc::new(write) };
    LIVE.with(|l| l.borrow_mut().entry(key.to_string()).or_default().push(live));
    let key = key.to_string();
    ripplet_reactive::on_cleanup(move || {
        let _ = LIVE.try_with(|l| {
            let mut l = l.borrow_mut();
            if let Some(all) = l.get_mut(&key) {
                all.retain(|live| live.id != id);
                if all.is_empty() {
                    l.remove(&key);
                }
            }
        });
    });
}

const VERSION: &str = "ripplet.version";
const PROFILES: &str = "ripplet.profiles";

/// Brings saved values up to date with this version of the app. Call it before
/// the first [`persisted`], with the number of steps there are: each step not
/// yet taken with this file gets its number, from 0, and the values by key.
///
/// ```no_run
/// # use ripplet::persist::{self, Value};
/// # fn main() -> Result<(), String> {
/// persist::migrate(2, |step, values| {
///     match step {
///         // 1.1 renamed a setting.
///         0 => {
///             if let Some(size) = values.remove("fontsize") {
///                 values.insert("text-size".into(), size);
///             }
///         }
///         // 2.0 keeps several folders, not one.
///         1 => {
///             if let Some(folder) = values.remove("folder") {
///                 values.insert("folders".into(), Value::Array(vec![folder]));
///             }
///         }
///         _ => {}
///     }
///     Ok(())
/// })?;
/// # Ok(())
/// # }
/// ```
///
/// The steps count as one: if any fails, nothing is changed, and its error is
/// returned. The file as it was is kept as `state.json.version-<n>`. A file
/// that a newer version of the app has used is left alone.
pub fn migrate(
    steps: u32,
    step: impl Fn(u32, &mut BTreeMap<String, Value>) -> Result<(), String>,
) -> Result<(), String> {
    let (old, path) = STORAGE.with(|s| {
        let mut s = s.borrow_mut();
        ensure_loaded(&mut s);
        (s.values.clone(), s.path.clone())
    });
    let done = old.get(VERSION).and_then(Value::as_u64).unwrap_or(0);
    if done >= u64::from(steps) {
        return Ok(());
    }
    let done = done as u32;
    let mut new = old.clone();
    // A new file has nothing to bring up to date.
    if old.keys().any(|key| key != VERSION) {
        for at in done..steps {
            step(at, &mut new).map_err(|e| format!("step {at}: {e}"))?;
        }
        if let Some(path) = path.filter(|p| p.exists()) {
            let kept = beside(&path, &format!("version-{done}"));
            std::fs::copy(&path, &kept).map_err(|e| format!("can't keep {}: {e}", kept.display()))?;
        }
    }
    new.insert(VERSION.into(), steps.into());
    let changed: Vec<String> =
        old.keys().chain(new.keys()).filter(|key| old.get(*key) != new.get(*key)).cloned().collect();
    STORAGE.with(|s| {
        let mut s = s.borrow_mut();
        s.values = new;
        s.changed.extend(changed);
    });
    save_soon();
    Ok(())
}

fn all_profiles() -> BTreeMap<String, BTreeMap<String, Value>> {
    load(PROFILES).unwrap_or_default()
}

/// Keeps what the [`persisted`] signals with these keys hold now as the
/// profile `name`, in place of an older one of that name.
///
/// ```no_run
/// # use ripplet::persist;
/// # fn main() -> Result<(), String> {
/// persist::save_profile("Drawing", &["theme", "panels", "ripplet.keymap"])?;
/// // Later, from a menu of `persist::profiles()`:
/// persist::use_profile("Drawing")?;
/// # Ok(())
/// # }
/// ```
///
/// `ripplet.keymap` are the shortcuts that were changed, if they are
/// [remembered](crate::keymap::remember). Fails if a key has no signal now, or
/// one of [`persisted_with`], which can't be changed from outside.
pub fn save_profile(name: &str, keys: &[&str]) -> Result<(), String> {
    let mut values = BTreeMap::new();
    for key in keys {
        let live = LIVE.with(|l| l.borrow().get(*key).and_then(|all| all.last().cloned()));
        let value = live.and_then(|live| (live.read)());
        values.insert(key.to_string(), value.ok_or_else(|| format!("`{key}` can't be part of a profile"))?);
    }
    let mut all = all_profiles();
    all.insert(name.to_string(), values);
    store(PROFILES, serde_json::to_value(all).map_err(|e| e.to_string())?);
    Ok(())
}

/// The names of the saved profiles, sorted.
pub fn profiles() -> Vec<String> {
    all_profiles().into_keys().collect()
}

/// Gives the signals of the profile `name` the values they had when it was
/// saved, all at once. One that isn't there now has it when it is next made.
pub fn use_profile(name: &str) -> Result<(), String> {
    let values = all_profiles().remove(name).ok_or_else(|| format!("no profile `{name}`"))?;
    let mut problems = Vec::new();
    ripplet_reactive::batch(|| {
        for (key, value) in values {
            // Outside the borrow: effects may run.
            let live = LIVE.with(|l| l.borrow().get(&key).cloned().unwrap_or_default());
            if live.is_empty() {
                store(&key, value);
                continue;
            }
            for live in live {
                if let Err(e) = (live.write)(value.clone()) {
                    problems.push(format!("`{key}`: {e}"));
                }
            }
        }
    });
    if problems.is_empty() { Ok(()) } else { Err(problems.join("; ")) }
}

/// Forgets the profile `name`. What it was used for stays as it is.
pub fn remove_profile(name: &str) {
    let mut all = all_profiles();
    if all.remove(name).is_some()
        && let Ok(all) = serde_json::to_value(all)
    {
        store(PROFILES, all);
    }
}

/// A signal initialised from storage (or `default`) and saved on every change.
/// Make it inside the closure given to `App::run`: before that there is no
/// storage location (see [`set_location`]), and it behaves like a plain signal.
pub fn persisted<T>(key: &str, default: T) -> Signal<T>
where
    T: Serialize + DeserializeOwned + 'static,
{
    let value = signal(load(key).unwrap_or(default));
    save_on_change(key, move || value.with(|v| serde_json::to_value(v)));
    live(
        key,
        move || value.with(|v| serde_json::to_value(v)),
        move |new| {
            if value.with_untracked(|v| serde_json::to_value(v).ok()).as_ref() != Some(&new) {
                value.set_always(serde_json::from_value(new).map_err(|e| e.to_string())?);
            }
            Ok(())
        },
    );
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
    let pairs = move || {
        let pairs = map
            .keys()
            .into_iter()
            .filter_map(|k| map.with(&k, |v| v.map(|v| (serde_json::to_value(&k), serde_json::to_value(v)))))
            .map(|(k, v)| Ok(Value::Array(vec![k?, v?])))
            .collect::<Result<Vec<_>, serde_json::Error>>()?;
        Ok(Value::Array(pairs))
    };
    save_on_change(key, pairs);
    live(key, pairs, move |new| {
        let new: Vec<(K, V)> = serde_json::from_value(new).map_err(|e| e.to_string())?;
        ripplet_reactive::batch(|| {
            map.clear();
            for (key, value) in new {
                map.insert(key, value);
            }
        });
        Ok(())
    });
    map
}

/// The stored value for `key`, if there is one and it fits `T`.
pub(crate) fn load<T: DeserializeOwned>(key: &str) -> Option<T> {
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
                let kept = format!("{key}~unreadable");
                s.values.insert(kept.clone(), stored);
                s.changed.insert(kept);
                None
            }
        }
    })
}

/// Saves `to_json()` under `key` whenever what it reads changes (not on the
/// first run, so loading doesn't rewrite the file).
pub(crate) fn save_on_change(key: &str, to_json: impl Fn() -> Result<Value, serde_json::Error> + 'static) {
    let key = key.to_string();
    let to_json = Rc::new(to_json);
    let last: Rc<RefCell<Option<Value>>> = Rc::default();
    {
        // The scope may end in a batch or an effect, before the effect below
        // has seen the last change. Registered first, this runs after the
        // app's own cleanups, which may be what changed it.
        let (key, to_json, last) = (key.clone(), to_json.clone(), last.clone());
        ripplet_reactive::on_cleanup(move || {
            if let (Ok(json), Some(last)) = (to_json(), last.take())
                && json != last
            {
                store(&key, json);
            }
        });
    }
    effect(move || match to_json() {
        Ok(json) => {
            let before = last.replace(Some(json.clone()));
            if before.is_some_and(|before| before != json) {
                untrack(|| store(&key, json));
            }
        }
        Err(e) => eprintln!("ripplet: can't persist `{key}`: {e}"),
    });
}

pub(crate) fn store(key: &str, json: Value) {
    STORAGE.with(|s| {
        let mut s = s.borrow_mut();
        s.values.insert(key.to_string(), json);
        s.changed.insert(key.to_string());
    });
    save_soon();
}

fn save_soon() {
    if crate::scheduler::is_installed() {
        if !SAVE_PENDING.with(|p| p.replace(true)) {
            crate::scheduler::spawn_local(async {
                crate::scheduler::sleep(Duration::from_millis(250)).await;
                SAVE_PENDING.with(|p| p.set(false));
                // An app's tests may look at the file right after.
                if cfg!(any(test, feature = "test-support")) {
                    flush();
                } else {
                    send(None);
                }
            })
            .detach();
        }
    } else {
        flush();
    }
}

/// Writes pending changes now (also happens automatically), and returns once
/// that is done. Does nothing when there are none.
pub fn flush() {
    let (done, wait) = mpsc::channel();
    if send(Some(done)) {
        let _ = wait.recv();
    }
}

type Changes = BTreeMap<String, Option<Value>>;

/// Values to write to a state file.
struct Write {
    path: PathBuf,
    /// The changed ones; `None` for one that is gone.
    values: Changes,
    /// Told (by being dropped) when it is written, or can't be.
    done: Option<mpsc::Sender<()>>,
}

/// Hands this thread's changes to the writer. False if there is no file.
fn send(done: Option<mpsc::Sender<()>>) -> bool {
    let write = STORAGE.with(|s| {
        let mut s = s.borrow_mut();
        let path = s.path.clone()?;
        let values = std::mem::take(&mut s.changed)
            .into_iter()
            .map(|key| (s.values.get(&key).cloned(), key))
            .map(|(value, key)| (key, value))
            .collect();
        Some(Write { path, values, done })
    });
    write.is_some_and(|write| writer().send(write).is_ok())
}

/// The thread that writes state files, one change after the other: waiting for
/// the disk, or for another copy of the app, would make the window stutter.
fn writer() -> &'static mpsc::Sender<Write> {
    static WRITER: OnceLock<mpsc::Sender<Write>> = OnceLock::new();
    WRITER.get_or_init(|| {
        let (sender, writes) = mpsc::channel::<Write>();
        let run = move || {
            // What couldn't be written: the next change, or quitting, tries again.
            let mut waiting: HashMap<PathBuf, Changes> = HashMap::new();
            // Whose backup is from before this run.
            let mut backed_up = HashSet::new();
            for Write { path, values, done } in writes {
                let mut all = waiting.remove(&path).unwrap_or_default();
                all.extend(values);
                if !all.is_empty() {
                    match merge(&path, &all, !backed_up.contains(&path)) {
                        Ok(()) => _ = backed_up.insert(path),
                        Err(e) => {
                            eprintln!("ripplet: can't save state to {}: {e}", path.display());
                            waiting.insert(path, all);
                        }
                    }
                }
                drop(done);
            }
        };
        std::thread::Builder::new().name("ripplet-state".into()).spawn(run).expect("spawn state writer");
        sender
    })
}

/// Puts `changes` into the state file, keeping everything else in it: another
/// copy of the app may have written that. `back_up` keeps the file as it was.
fn merge(path: &Path, changes: &Changes, back_up: bool) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        crate::private::folder(dir)?;
    }
    let lock = lock(path)?;
    let mut values = read_state(path)?;
    if back_up
        && path.exists()
        && !values.is_empty()
        && let Err(e) = back_up_file(path)
    {
        // No reason not to save.
        eprintln!("ripplet: can't back up {}: {e}", path.display());
    }
    for (key, value) in changes {
        match value {
            Some(value) => _ = values.insert(key.clone(), value.clone()),
            None => _ = values.remove(key),
        }
    }
    let text = serde_json::to_string_pretty(&values).map_err(std::io::Error::other)?;
    // Without the lock, another copy may be writing its own.
    let tmp = path.with_extension(match &lock {
        Some(_) => "json.tmp".to_string(),
        None => format!("json.tmp-{}", std::process::id()),
    });
    let written = crate::private::create(&tmp).and_then(|mut file| {
        std::io::Write::write_all(&mut file, text.as_bytes())?;
        // On the disk before it takes the old one's place: a power cut
        // must not leave an empty file.
        file.sync_all()
    });
    let written = written.and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// Replaces the backup in one step: a power cut leaves the old one or the new.
fn back_up_file(path: &Path) -> std::io::Result<()> {
    let new = beside(path, "backup-new");
    std::fs::copy(path, &new)?;
    std::fs::File::options().write(true).open(&new)?.sync_all()?;
    std::fs::rename(new, beside(path, "backup"))
}

/// Held while the state file is read and replaced. `None` if the file system
/// has no locks; an error if another copy keeps it for long.
fn lock(path: &Path) -> std::io::Result<Option<std::fs::File>> {
    let mut options = std::fs::File::options();
    // Not `append`: Windows refuses to lock such a file.
    options.create(true).write(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let Ok(file) = options.open(path.with_extension("json.lock")) else { return Ok(None) };
    for _ in 0..200 {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(std::fs::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
            Err(std::fs::TryLockError::Error(_)) => return Ok(None),
        }
    }
    Err(std::io::Error::other("another copy of the app is writing to it"))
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

    /// A plugin switched off by an event, say, which is handled in a batch.
    #[test]
    fn a_scope_that_ends_in_a_batch_saves_its_last_change() {
        let dir = std::env::temp_dir().join(format!("ripplet-persist-batch-{}", std::process::id()));
        let file = dir.join("state.json");
        let _ = std::fs::remove_dir_all(&dir);
        set_location(&file);
        let (root, _) = Root::new(|| {
            let note = persisted("plugin.note", "old".to_string());
            crate::exit::on_exit(move || note.set("last words".into()));
        });
        ripplet_reactive::batch(|| drop(root));
        assert!(std::fs::read_to_string(&file).unwrap().contains("last words"));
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

    /// Each thread has a store of its own, as each running copy of an app does.
    #[test]
    fn copies_of_an_app_keep_each_others_changes() {
        let dir = std::env::temp_dir().join(format!("ripplet-persist-two-{}", std::process::id()));
        let file = dir.join("state.json");
        let _ = std::fs::remove_dir_all(&dir);
        let start = std::sync::Barrier::new(4);
        std::thread::scope(|threads| {
            for copy in 0..4 {
                let (file, start) = (&file, &start);
                threads.spawn(move || {
                    set_location(file);
                    let (_root, n) = Root::new(|| persisted(&format!("copy-{copy}"), 0));
                    // All have read the file, still empty, before any writes.
                    start.wait();
                    (1..=5).for_each(|i| n.set(i));
                });
            }
        });
        let saved = read_state(&file).unwrap();
        assert_eq!(saved.len(), 4, "{saved:?}");
        assert!(saved.values().all(|v| *v == 5), "{saved:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_another_copy_keeps_locked_is_not_written() {
        let dir = std::env::temp_dir().join(format!("ripplet-persist-locked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("state.json");
        let held = lock(&file).unwrap();
        assert!(held.is_some());
        let change = BTreeMap::from([("a".to_string(), Some(Value::from(1)))]);
        assert!(merge(&file, &change, true).is_err() && !file.exists());
        drop(held);
        merge(&file, &change, true).unwrap();
        assert_eq!(read_state(&file).unwrap()["a"], 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_could_not_be_saved_is_saved_later() {
        let dir = std::env::temp_dir().join(format!("ripplet-persist-later-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // A file where the folder should be.
        std::fs::write(&dir, "").unwrap();
        let file = dir.join("state.json");
        STORAGE.with(|s| {
            let mut s = s.borrow_mut();
            (s.path, s.loaded) = (Some(file.clone()), true);
        });
        store("a", 1.into());
        assert!(!file.exists());
        std::fs::remove_file(&dir).unwrap();
        flush();
        assert_eq!(read_state(&file).unwrap()["a"], 1);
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

    #[test]
    fn flushing_never_replaces_a_file_nothing_was_loaded_from() {
        let dir = std::env::temp_dir().join(format!("ripplet-persist-flush-{}", std::process::id()));
        let file = dir.join("state.json");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&file, r#"{"kept": 1}"#).unwrap();
        set_location(&file);
        // The app quits before showing the page with the persisted signal.
        flush();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), r#"{"kept": 1}"#);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_state_file_that_is_not_text_is_moved_aside_too() {
        let dir = std::env::temp_dir().join(format!("ripplet-persist-bytes-{}", std::process::id()));
        let file = dir.join("state.json");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&file, [0xff, 0xfe, 0x00]).unwrap();
        set_location(&file);
        let (_root, n) = Root::new(|| persisted("n", 1));
        n.set(2);
        let kept = std::fs::read_dir(&dir).unwrap().filter_map(|e| std::fs::read(e.ok()?.path()).ok());
        assert!(kept.into_iter().any(|bytes| bytes == [0xff, 0xfe, 0x00]), "the original bytes survive");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A new folder, and the state file in it (not made).
    fn place(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("ripplet-persist-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("state.json");
        (dir, file)
    }

    #[test]
    fn a_broken_file_is_replaced_by_its_backup() {
        let (dir, file) = place("backup");
        std::fs::write(&file, r#"{"n": 1, "other": "kept"}"#).unwrap();
        set_location(&file);
        let (root, n) = Root::new(|| persisted("n", 0));
        n.set(2);
        n.set(3);
        drop(root);
        // From before this run, not before the last change.
        let backup = std::fs::read_to_string(beside(&file, "backup")).unwrap();
        assert_eq!(backup, r#"{"n": 1, "other": "kept"}"#);

        std::fs::write(&file, "{ half a fi").unwrap();
        set_location(&file);
        let (_root, (n, other)) = Root::new(|| (persisted("n", 0), persisted("other", String::new())));
        assert_eq!((n.get(), other.get().as_str()), (1, "kept"));
        n.set(4);
        assert_eq!(read_state(&file).unwrap()["n"], 4);
        // One that is broken too is no help, and no harm.
        std::fs::write(&file, "{").unwrap();
        std::fs::write(beside(&file, "backup"), "{").unwrap();
        assert!(read_state(&file).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_values_are_brought_up_to_date_once() {
        let (dir, file) = place("migrate");
        std::fs::write(&file, r#"{"fontsize": 14, "folder": "/a"}"#).unwrap();
        let taken = RefCell::new(Vec::new());
        let step = |at: u32, values: &mut BTreeMap<String, Value>| {
            taken.borrow_mut().push(at);
            match at {
                0 => {
                    let size = values.remove("fontsize").ok_or("no size")?;
                    values.insert("text-size".into(), size);
                }
                1 => {
                    let folder = values.remove("folder").ok_or("no folder")?;
                    values.insert("folders".into(), Value::Array(vec![folder]));
                }
                _ => return Err("not today".into()),
            }
            Ok(())
        };
        set_location(&file);
        // All or nothing.
        assert!(migrate(3, step).unwrap_err().contains("not today"));
        assert_eq!(read_state(&file).unwrap()["fontsize"], 14);
        taken.take();

        migrate(1, step).unwrap();
        set_location(&file);
        migrate(2, step).unwrap();
        set_location(&file);
        migrate(2, step).unwrap();
        assert_eq!(taken.take(), [0, 1]);
        let (_root, (size, folders)) =
            Root::new(|| (persisted("text-size", 0), persisted("folders", Vec::<String>::new())));
        assert_eq!((size.get(), folders.get()), (14, vec!["/a".to_string()]));
        let saved = read_state(&file).unwrap();
        assert!(!saved.contains_key("fontsize") && !saved.contains_key("folder"), "{saved:?}");
        assert!(std::fs::read_to_string(beside(&file, "version-0")).unwrap().contains("fontsize"));

        // Used by a newer version: left alone.
        migrate(1, |_, _| panic!("no step")).unwrap();
        assert_eq!(read_state(&file).unwrap()[VERSION], 2);
        // A new file has nothing old in it.
        let new = dir.join("new.json");
        set_location(&new);
        migrate(5, |_, _| panic!("no step")).unwrap();
        assert_eq!(read_state(&new).unwrap()[VERSION], 5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn profiles_bring_several_settings_back_at_once() {
        let (dir, file) = place("profiles");
        set_location(&file);
        let (root, (size, open)) =
            Root::new(|| (persisted("size", 10), persisted_map::<String, bool>("open")));
        // A default that was never saved counts too.
        open.insert("layers".into(), true);
        save_profile("Drawing", &["size", "open"]).unwrap();
        size.set(20);
        open.insert("history".into(), true);
        open.remove(&"layers".into());
        save_profile("Writing", &["size"]).unwrap();
        assert_eq!(profiles(), ["Drawing", "Writing"]);

        use_profile("Drawing").unwrap();
        assert_eq!((size.get(), open.keys()), (10, vec!["layers".to_string()]));
        use_profile("Writing").unwrap();
        assert_eq!((size.get(), open.keys().len()), (20, 1));
        assert!(use_profile("Nope").is_err() && save_profile("X", &["nope"]).is_err());

        // Without the signals, and after a restart.
        drop(root);
        set_location(&file);
        use_profile("Drawing").unwrap();
        let (_root, size) = Root::new(|| persisted("size", 0));
        assert_eq!(size.get(), 10);
        remove_profile("Drawing");
        assert_eq!((profiles(), size.get()), (vec!["Writing".to_string()], 10));
        // What doesn't fit changes nothing.
        store(PROFILES, serde_json::json!({ "Odd": { "size": "big" } }));
        assert!(use_profile("Odd").unwrap_err().contains("size") && size.get() == 10);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
