//! A flight recorder: keeps the last things a running app did, to save when
//! something goes wrong and replay as a test.
//!
//! It is for finding out why an app crashed. To bring back the user's unsaved
//! work after a crash, see [`recovery`](crate::recovery).
//!
//! It records the [commands](crate::command) that ran, with their arguments,
//! and the signals you name with [`track`]: each new value, and the line of
//! code that set it.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # use ripplet::recorder;
//! fn app() -> Component {
//!     component(|| {
//!         let cart = signal(Vec::<String>::new());
//!         recorder::track("cart", cart);
//!         // …
//! #       |_, _| div()
//!     })
//! }
//!
//! fn main() {
//!     App::new("Shop").flight_recorder(true).run(app);
//! }
//! ```
//!
//! A panic writes the recording to `recordings/` in the app's
//! [data folder](crate::app_data_dir), and so does the "Save recording"
//! command. Print one to read what happened, or play it to the app in a
//! test, which reports the first step that goes differently:
//!
//! ```ignore
//! #[gpui::test]
//! fn the_crash_from_tuesday(cx: &mut gpui::TestAppContext) {
//!     let cx = mount(cx, app);
//!     let recording = Recording::load("tests/crash.json").unwrap();
//!     testing::replay(cx, &recording).unwrap();
//! }
//! ```
//!
//! What it doesn't know: clicks and keys, except through the commands they
//! ran and the signals they changed, and anything in untracked signals,
//! files or the network. A result that arrives from the network in a tracked
//! signal is replayed as it was.
//!
//! **Recordings hold what the user did and typed.** The recorder is off
//! unless the app turns it on, and only ever writes to this computer. Don't
//! track passwords, and tell people what is in a file before they send it.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fmt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use ripplet_reactive::{NodeId, Root, Signal, TraceEvent, effect, on_cleanup, untrack};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::command::{self, Args, Command, CommandResult};
use crate::trace;

/// How many events are kept. Older ones are forgotten, but what they did to
/// the tracked signals is not.
const KEPT: usize = 2000;

/// A tracked signal's new value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Change {
    /// The name it is tracked under.
    pub name: String,
    /// Its value, as JSON.
    pub value: Value,
    /// The code that set it, such as `cart.rs:31`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

/// One thing that happened.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Event {
    /// Milliseconds since recording began.
    pub ms: u64,
    /// The command that ran; `None` for a change from elsewhere, such as
    /// typing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The command's arguments.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub args: Map<String, Value>,
    /// Whether the command succeeded. `None` if it never finished: it
    /// panicked, or was still running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    /// What changed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<Change>,
}

/// What the recorder kept. Save it, load it, print it, or
/// replay it with `ripplet::testing::replay`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Recording {
    /// The tracked signals' values before the first event.
    pub before: BTreeMap<String, Value>,
    /// What happened, oldest first.
    pub events: Vec<Event>,
    /// Why it was saved, if because of a panic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panic: Option<String>,
}

impl Recording {
    /// Reads a saved recording.
    pub fn load(path: impl AsRef<Path>) -> Result<Recording, String> {
        let path = path.as_ref();
        let text = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Writes it as JSON, creating the folder if needed.
    pub fn save(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        let path = path.as_ref();
        if let Some(folder) = path.parent() {
            crate::private::folder(folder)?;
        }
        // It can hold what the user typed.
        std::io::Write::write_all(&mut crate::private::create(path)?, &serde_json::to_vec_pretty(self)?)
    }
}

/// `value` on one line, cut short.
fn brief(value: &Value) -> String {
    let text = value.to_string();
    match text.char_indices().nth(80) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

impl fmt::Display for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:>8.1}s  ", self.ms as f64 / 1000.)?;
        match &self.command {
            Some(id) => {
                write!(f, "command {id}")?;
                if !self.args.is_empty() {
                    write!(f, " {}", brief(&Value::Object(self.args.clone())))?;
                }
                f.write_str(match self.ok {
                    Some(true) => "",
                    Some(false) => " (refused)",
                    None => " (didn't finish)",
                })?;
            }
            None => f.write_str("change")?,
        }
        for change in &self.changes {
            write!(f, "\n             {} = {}", change.name, brief(&change.value))?;
            if let Some(at) = &change.at {
                write!(f, "  at {at}")?;
            }
        }
        Ok(())
    }
}

impl fmt::Display for Recording {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (name, value) in &self.before {
            writeln!(f, "{name} = {}", brief(value))?;
        }
        for event in &self.events {
            writeln!(f, "{event}")?;
        }
        match &self.panic {
            Some(panic) => writeln!(f, "panicked: {panic}"),
            None => Ok(()),
        }
    }
}

type Setter = Rc<dyn Fn(&Value) -> Result<(), String>>;

/// A signal under its name.
#[derive(Clone)]
struct Tracked {
    name: Rc<str>,
    node: NodeId,
    get: Rc<dyn Fn() -> Value>,
    /// Used by `testing::replay`.
    #[cfg_attr(not(feature = "test-support"), allow(dead_code))]
    set: Setter,
}

struct Log {
    since: Instant,
    /// The state before the oldest event kept.
    before: BTreeMap<String, Value>,
    /// The state now.
    now: BTreeMap<String, Value>,
    events: VecDeque<Event>,
    /// The code that last wrote each tracked signal.
    writers: HashMap<NodeId, &'static std::panic::Location<'static>>,
}

thread_local! {
    static TRACKED: RefCell<Vec<Tracked>> = const { RefCell::new(Vec::new()) };
    static LOG: RefCell<Option<Log>> = const { RefCell::new(None) };
    /// How deep in commands that run commands. The outermost is recorded.
    static DEPTH: Cell<usize> = const { Cell::new(0) };
}

/// Records `signal` under `name` until the current scope ends, whenever the
/// recorder is on. Use names that stay the same between runs. A name used
/// twice stands for the later signal.
///
/// Every change copies the whole value into the recording, so prefer small
/// signals to one that holds a whole document.
pub fn track<T>(name: impl Into<String>, signal: Signal<T>)
where
    T: Serialize + DeserializeOwned + Clone + PartialEq + 'static,
{
    let name: Rc<str> = name.into().into();
    let node = signal.node_id();
    let get = Rc::new(move || untrack(|| signal.with(|v| serde_json::to_value(v).unwrap_or(Value::Null))));
    let set = Rc::new(move |value: &Value| {
        let value = T::deserialize(value).map_err(|e| e.to_string())?;
        signal.set(value);
        Ok(())
    });
    let tracked = Tracked { name: name.clone(), node, get: get.clone(), set };
    TRACKED.with(|t| t.borrow_mut().push(tracked));
    on_cleanup(move || {
        let _ = TRACKED.try_with(|t| t.borrow_mut().retain(|t| t.node != node));
        with_log(|log| _ = log.writers.remove(&node));
    });
    effect(move || {
        signal.track();
        if is_on() {
            changed(&name, node, get());
        }
    });
}

/// Whether the recorder is on.
pub fn is_on() -> bool {
    LOG.with(|l| l.borrow().is_some())
}

/// Turns the recorder on, for this thread's app. An app does it with
/// [`App::flight_recorder`](crate::App::flight_recorder).
pub fn start() {
    if is_on() {
        return;
    }
    let now: BTreeMap<String, Value> =
        TRACKED.with(|t| t.borrow().clone()).iter().map(|t| (t.name.to_string(), (t.get)())).collect();
    LOG.with(|l| {
        *l.borrow_mut() = Some(Log {
            since: Instant::now(),
            before: now.clone(),
            now,
            events: VecDeque::new(),
            writers: HashMap::new(),
        })
    });
    trace::listen(
        trace::Listener::FlightRecorder,
        Some(Rc::new(|event| {
            if let TraceEvent::Written { node, at, .. } = event
                && TRACKED.with(|t| t.borrow().iter().any(|t| t.node == node.id))
            {
                with_log(|log| _ = log.writers.insert(node.id, at));
            }
        })),
    );
}

/// Turns the recorder off and forgets what it kept.
pub fn stop() {
    trace::listen(trace::Listener::FlightRecorder, None);
    LOG.with(|l| l.borrow_mut().take());
}

/// What was recorded so far; empty when the recorder is off.
pub fn recording() -> Recording {
    let mut recording = Recording::default();
    with_log(|log| {
        recording.before = log.before.clone();
        recording.events = log.events.iter().cloned().collect();
    });
    recording
}

/// Never panics: this also runs while a panic is reported.
fn with_log(f: impl FnOnce(&mut Log)) {
    let _ = LOG.try_with(|l| {
        if let Ok(mut log) = l.try_borrow_mut()
            && let Some(log) = log.as_mut()
        {
            f(log);
        }
    });
}

impl Log {
    fn push(&mut self, command: Option<String>, args: Map<String, Value>) {
        if self.events.len() == KEPT
            && let Some(old) = self.events.pop_front()
        {
            self.before.extend(old.changes.into_iter().map(|c| (c.name, c.value)));
        }
        let ms = self.since.elapsed().as_millis() as u64;
        self.events.push_back(Event { ms, command, args, ok: None, changes: Vec::new() });
    }
}

fn changed(name: &str, node: NodeId, value: Value) {
    let in_command = DEPTH.get() > 0;
    with_log(|log| {
        if log.now.get(name) == Some(&value) {
            return;
        }
        log.now.insert(name.to_owned(), value.clone());
        if !in_command {
            log.push(None, Map::new());
        }
        let at = log.writers.get(&node).map(|at| trace::place(at));
        if let Some(event) = log.events.back_mut() {
            event.changes.push(Change { name: name.to_owned(), value, at });
        }
    });
}

/// Records a command while `run` runs it.
pub(crate) fn around(id: &str, args: &Args, run: impl FnOnce() -> CommandResult) -> CommandResult {
    // Leaves the count right when the command panics.
    struct Leave;
    impl Drop for Leave {
        fn drop(&mut self) {
            DEPTH.set(DEPTH.get() - 1);
        }
    }
    let outer = DEPTH.get() == 0;
    // Saving isn't part of what happened.
    if outer && id != SAVE {
        with_log(|log| log.push(Some(id.to_owned()), args.as_map().clone()));
    }
    DEPTH.set(DEPTH.get() + 1);
    let _leave = Leave;
    let result = run();
    if outer && id != SAVE {
        with_log(|log| {
            if let Some(event) = log.events.back_mut() {
                event.ok = Some(result.is_ok());
            }
        });
    }
    result
}

const SAVE: &str = "recording.save";

fn folder() -> Option<PathBuf> {
    Some(crate::app_data_dir()?.join("recordings"))
}

fn file(what: &str) -> Option<PathBuf> {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    Some(folder()?.join(format!("{what}-{seconds}.json")))
}

/// Turns the recorder on for a running app: saves on a panic, and on command.
pub(crate) fn install() {
    start();
    // One file per run, so that a panic that is caught and comes back again
    // and again doesn't fill the disk.
    let crash = file("crash");
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Only the app's thread has a log.
        let mut recording = recording();
        if let Some(path) = &crash
            && !(recording.events.is_empty() && recording.before.is_empty())
        {
            recording.panic = Some(info.to_string());
            match recording.save(path) {
                Ok(()) => eprintln!("ripplet: what led to this panic is in {}", path.display()),
                Err(e) => eprintln!("ripplet: couldn't save the recording: {e}"),
            }
        }
        previous(info);
    }));
    let (root, ()) = Root::new(|| {
        command::register(
            Command::new(SAVE, "Save recording")
                .category("Devtools")
                .description("Write the last things this app did to a file, to replay as a test.")
                .run_with(|_| {
                    let path = file("recording").ok_or("no data folder")?;
                    recording().save(&path).map_err(|e| e.to_string())?;
                    crate::toast::success(format!("Saved {}", path.display()));
                    Ok(Value::String(path.display().to_string()))
                }),
        );
    });
    std::mem::forget(root); // for as long as the app runs
}

/// The values of the tracked signals that `changes` names and that differ.
#[cfg(feature = "test-support")]
fn differences(changes: &[Change]) -> Vec<String> {
    let last: BTreeMap<&str, &Value> = changes.iter().map(|c| (c.name.as_str(), &c.value)).collect();
    let find = |name: &str| TRACKED.with(|t| t.borrow().iter().rev().find(|t| *t.name == *name).cloned());
    let compare = |(name, was): (&str, &Value)| match find(name) {
        None => Some(format!("`{name}` isn't tracked")),
        Some(t) => {
            let is = (t.get)();
            (is != *was).then(|| format!("`{name}` is {}, but was {}", brief(&is), brief(was)))
        }
    };
    last.into_iter().filter_map(compare).collect()
}

/// Sets tracked signals to recorded values.
#[cfg(feature = "test-support")]
fn restore<'a>(values: impl Iterator<Item = (&'a String, &'a Value)>) -> Result<(), String> {
    for (name, value) in values {
        let tracked = TRACKED.with(|t| t.borrow().iter().rev().find(|t| *t.name == **name).cloned());
        let Some(tracked) = tracked else { return Err(format!("`{name}` isn't tracked")) };
        (tracked.set)(value).map_err(|e| format!("`{name}` can't be set: {e}"))?;
    }
    Ok(())
}

/// See [`testing::replay`](crate::testing::replay).
#[cfg(feature = "test-support")]
pub(crate) fn replay(recording: &Recording, mut settle: impl FnMut(&str)) -> Result<(), String> {
    restore(recording.before.iter())?;
    settle("start");
    for (i, event) in recording.events.iter().enumerate() {
        let failed = |why: String| format!("step {} went differently: {why}\n{event}", i + 1);
        match &event.command {
            Some(id) => {
                let args = Args::from_value(Value::Object(event.args.clone())).map_err(failed)?;
                let result = command::run(id, args);
                settle(id);
                if let (Some(ok), Err(e)) = (event.ok, &result)
                    && ok
                {
                    return Err(failed(format!("the command was refused: {e}")));
                }
                if event.ok == Some(false) && result.is_ok() {
                    return Err(failed("the command was refused then, and ran now".into()));
                }
            }
            None => {
                restore(event.changes.iter().map(|c| (&c.name, &c.value))).map_err(failed)?;
                settle("change");
            }
        }
        // A command that never finished has no result to compare.
        let finished = event.command.is_none() || event.ok.is_some();
        let different = if finished { differences(&event.changes) } else { Vec::new() };
        if !different.is_empty() {
            return Err(failed(different.join("; ")));
        }
    }
    Ok(())
}
