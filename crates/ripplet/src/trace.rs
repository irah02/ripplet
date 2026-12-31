//! What a headless test makes an app do: recorded per step, by
//! [`testing::trace`](crate::testing::trace).

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::{self, Write as _};
use std::ops::Sub;
use std::panic::Location;
use std::rc::Rc;
use std::time::{Duration, Instant};

use ripplet_reactive::{NodeId, NodeKind, TraceEvent, TraceNode, set_tracer};

/// How much work was done. The same on every machine and every run, unlike a
/// time, so a test can hold a step to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct WorkCounts {
    /// Signal writes that notified (a `set` to an equal value doesn't).
    pub writes: u64,
    /// Memo runs.
    pub memos: u64,
    /// Effect runs.
    pub effects: u64,
    /// Component renders, [`wasted_renders`](Self::wasted_renders) included.
    pub renders: u64,
    /// Renders where nothing the component reads had changed. GPUI redraws a
    /// window when a button's pressed look changes, say, and with a changed
    /// component the ones around it, so most steps have some.
    pub wasted_renders: u64,
    /// Components mounted.
    pub mounts: u64,
    /// Components unmounted.
    pub unmounts: u64,
    /// Commands run.
    pub commands: u64,
}

impl WorkCounts {
    /// Renders because something the component reads had changed, or because
    /// it was new: the ones an app decides about.
    pub fn needed_renders(&self) -> u64 {
        self.renders - self.wasted_renders
    }
}

impl Sub for WorkCounts {
    type Output = WorkCounts;

    /// The work done between two readings.
    fn sub(self, earlier: WorkCounts) -> WorkCounts {
        WorkCounts {
            writes: self.writes - earlier.writes,
            memos: self.memos - earlier.memos,
            effects: self.effects - earlier.effects,
            renders: self.renders - earlier.renders,
            wasted_renders: self.wasted_renders - earlier.wasted_renders,
            mounts: self.mounts - earlier.mounts,
            unmounts: self.unmounts - earlier.unmounts,
            commands: self.commands - earlier.commands,
        }
    }
}

impl fmt::Display for WorkCounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parts: Vec<String> = [
            (self.commands, "command"),
            (self.writes, "write"),
            (self.memos, "memo"),
            (self.effects, "effect"),
            (self.mounts, "mount"),
            (self.unmounts, "unmount"),
            (self.renders, "render"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{n} {what}{}", if n == 1 { "" } else { "s" }))
        .collect();
        if parts.is_empty() {
            return f.write_str("no work");
        }
        f.write_str(&parts.join(", "))?;
        if self.wasted_renders > 0 {
            write!(f, " ({} wasted)", self.wasted_renders)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    Command,
    Write,
    Memo,
    Effect,
    Mount,
    Unmount,
    Render,
}

impl What {
    fn label(self) -> &'static str {
        match self {
            What::Command => "command",
            What::Write => "write",
            What::Memo => "memo",
            What::Effect => "effect",
            What::Mount => "mount",
            What::Unmount => "unmount",
            What::Render => "render",
        }
    }
}

#[derive(Clone, Debug)]
struct Entry {
    what: What,
    of: String,
    note: &'static str,
    depth: usize,
    time: Option<Duration>,
    /// Writes: the code that wrote.
    at: Option<String>,
    because: Because,
}

/// An entry of a recording: its step, and its place in that.
type Place = (usize, usize);

/// Why an entry happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Because {
    /// It ran inside this one, or on its own.
    Inside(Option<Place>),
    /// Something it reads had changed.
    Changed(Place),
}

/// One step of a [`Trace`]: a [`testing`](crate::testing) helper's call and
/// the work it caused. Prints as a heading and a line per piece of work, what
/// caused it above it and less indented.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TraceStep {
    /// The helper and what it acted on, such as `click(save)`.
    /// `(outside a step)` for work between two of them.
    pub name: String,
    /// The work done during the step.
    pub work: WorkCounts,
    /// How long it took; zero outside a step.
    pub time: Duration,
    entries: Vec<Entry>,
    /// How many entries were dropped to save memory.
    forgotten: usize,
}

impl TraceStep {
    fn new(name: String) -> Self {
        TraceStep {
            name,
            work: WorkCounts::default(),
            time: Duration::ZERO,
            entries: Vec::new(),
            forgotten: 0,
        }
    }
}

impl fmt::Display for TraceStep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "── {}: {}", self.name, self.work)?;
        if !self.time.is_zero() {
            write!(f, " · {:.0?}", self.time)?;
        }
        writeln!(f)?;
        if self.forgotten > 0 {
            writeln!(f, "   ({} earlier lines were dropped to save memory)", self.forgotten)?;
        }
        let mut rest = self.entries.as_slice();
        while let Some(first) = rest.first() {
            // A long list's rows would otherwise print the same line each.
            let alike = |e: &Entry| {
                (e.what, &e.of, &e.at, e.note, e.depth)
                    == (first.what, &first.of, &first.at, first.note, first.depth)
            };
            let count = rest.iter().take_while(|e| alike(e)).count();
            write!(f, "   {:indent$}{:<8}{}", "", first.what.label(), first.of, indent = first.depth * 2)?;
            if let Some(at) = &first.at {
                write!(f, " at {at}")?;
            }
            if count > 1 {
                write!(f, " ×{count}")?;
            }
            f.write_str(first.note)?;
            if first.time.is_some() {
                let time: Duration = rest[..count].iter().filter_map(|e| e.time).sum();
                write!(f, " · {time:.0?}")?;
            }
            writeln!(f)?;
            rest = &rest[count..];
        }
        Ok(())
    }
}

#[derive(Default)]
struct Recorder {
    steps: Vec<TraceStep>,
    total: WorkCounts,
    /// How many entries the steps hold together.
    held: usize,
    /// When the open step began; `None` between steps.
    started: Option<Instant>,
    /// Runs in progress: their step and entry.
    open: Vec<Place>,
    /// Where each signal was last written, and each memo last changed.
    changes: HashMap<NodeId, Place>,
    /// Print each step as it ends (`RIPPLET_TRACE`).
    echo: bool,
    /// Started by [`Trace`], not by `RIPPLET_TRACE`.
    explicit: bool,
    /// Started by the devtools panel, in a running app: why each component
    /// last redrew because of a change. The rest is forgotten now and then.
    reasons: Option<HashMap<Site, String>>,
}

type Site = &'static Location<'static>;

/// How many entries a running app's recording holds before it starts again.
const LIVE_ENTRIES: usize = 20_000;
/// And a test's, which may go on for hours: 100 MB or so.
const TEST_ENTRIES: usize = 500_000;

/// The note on a render nothing had asked for.
const WASTED: &str = " (wasted)";
const OUTSIDE: &str = "(outside a step)";

impl Recorder {
    fn new(explicit: bool) -> Self {
        Recorder { echo: env_on(), explicit, ..Default::default() }
    }

    fn begin(&mut self, name: String) {
        self.close();
        self.steps.push(TraceStep::new(name));
        self.started = Some(Instant::now());
    }

    /// Ends the open step, or the work since the last one.
    fn close(&mut self) {
        let outside = self.steps.last().is_some_and(|s| s.name == OUTSIDE);
        let time = self.started.take().map(|at| at.elapsed());
        if time.is_none() && !outside {
            return;
        }
        let Some(step) = self.steps.last_mut() else { return };
        step.time = time.unwrap_or_default();
        if self.echo {
            print!("{step}");
        }
    }

    fn count(&mut self, f: impl Fn(&mut WorkCounts)) {
        f(&mut self.total);
        if let Some(step) = self.steps.last_mut() {
            f(&mut step.work);
        }
    }

    fn add(&mut self, what: What, of: String, note: &'static str) -> Place {
        if self.started.is_none() && self.steps.last().is_none_or(|s| s.name != OUTSIDE) {
            self.steps.push(TraceStep::new(OUTSIDE.to_string()));
        }
        self.count(|w| match what {
            What::Command => w.commands += 1,
            What::Write => w.writes += 1,
            What::Memo => w.memos += 1,
            What::Effect => w.effects += 1,
            What::Mount => w.mounts += 1,
            What::Unmount => w.unmounts += 1,
            What::Render => w.renders += 1,
        });
        let depth = self.open.len();
        let because = Because::Inside(self.open.last().copied());
        let step = self.steps.len() - 1;
        let entries = &mut self.steps[step].entries;
        entries.push(Entry { what, of, note, depth, time: None, at: None, because });
        self.held += 1;
        (step, entries.len() - 1)
    }

    fn start(&mut self, what: What, of: String, note: &'static str, cause: Option<NodeId>) {
        let place = self.add(what, of, note);
        if let Some(change) = cause.and_then(|c| self.changes.get(&c)) {
            self.steps[place.0].entries[place.1].because = Because::Changed(*change);
        }
        self.open.push(place);
    }

    fn wrote(&mut self, id: NodeId, of: String, at: String) {
        self.trim();
        let place = self.add(What::Write, of, "");
        self.steps[place.0].entries[place.1].at = Some(at);
        self.changes.insert(id, place);
    }

    fn why(&self, what: &str) -> String {
        let all = || {
            let steps = self.steps.iter().enumerate().rev();
            steps.flat_map(|(s, step)| (0..step.entries.len()).rev().map(move |e| (s, e)))
        };
        let entry = |(s, e): Place| &self.steps[s].entries[e];
        let named = |p: &Place| {
            let e = entry(*p);
            format!("{} {}", e.what.label(), e.of).contains(what)
        };
        // A redraw with the surroundings explains nothing if there's better.
        let found = all().filter(named).find(|p| entry(*p).note != WASTED).or_else(|| all().find(named));
        let Some(mut place) = found else {
            return format!("nothing matching `{what}` ran\n");
        };
        let first = entry(place);
        let mut out = format!("{} {}\n", first.what.label(), first.of);
        if first.note == WASTED {
            out.push_str("  nothing it reads had changed: it was redrawn with what is around it\n");
            return out;
        }
        let _ = writeln!(out, "{}  in {}", self.causes(&mut place), self.steps[place.0].name);
        out
    }

    /// What led to the entry at `place`, a line each. Leaves `place` at the
    /// first cause.
    fn causes(&self, place: &mut Place) -> String {
        let entry = |(s, e): Place| &self.steps[s].entries[e];
        let mut out = String::new();
        loop {
            let e = entry(*place);
            let (next, how) = match e.because {
                Because::Changed(to) => (to, "because"),
                Because::Inside(Some(to)) if e.what == What::Write => (to, "written by"),
                Because::Inside(Some(to)) => (to, "inside"),
                Because::Inside(None) => break,
            };
            let cause = entry(next);
            let _ = write!(out, "  {how} ");
            let _ = match (cause.what, &cause.at) {
                (What::Write, Some(at)) => writeln!(out, "signal {} was set at {at}", cause.of),
                (What::Memo, _) if how == "because" => writeln!(out, "memo {} changed", cause.of),
                (kind, _) => writeln!(out, "{} {}", kind.label(), cause.of),
            };
            *place = next;
        }
        out
    }

    /// Keeps why the component whose render just started is redrawn.
    fn explain(&mut self, location: Site) {
        let Some(mut place) = self.open.last().copied().filter(|_| self.reasons.is_some()) else { return };
        let changed = matches!(self.steps[place.0].entries[place.1].because, Because::Changed(_));
        let causes = if changed { self.causes(&mut place) } else { String::new() };
        if let Some(reasons) = self.reasons.as_mut().filter(|_| changed) {
            reasons.insert(location, causes);
        }
    }

    /// Forgets what happened long ago. A test's steps keep their counts.
    fn trim(&mut self) {
        let limit = if self.explicit { TEST_ENTRIES } else { LIVE_ENTRIES };
        if self.held < limit || !self.open.is_empty() {
            return;
        }
        self.held = 0;
        self.changes.clear();
        if self.explicit {
            for step in &mut self.steps {
                step.forgotten += std::mem::take(&mut step.entries).len();
            }
        } else if self.reasons.is_some() {
            self.steps.clear();
        } else {
            // `RIPPLET_TRACE` printed the steps before this one.
            self.steps.drain(..self.steps.len().saturating_sub(1));
            for step in &mut self.steps {
                step.forgotten += std::mem::take(&mut step.entries).len();
            }
        }
    }

    fn finish(&mut self, time: Duration, note: Option<&'static str>) {
        let Some((step, entry)) = self.open.pop() else { return };
        if let Some(entry) = self.steps.get_mut(step).and_then(|s| s.entries.get_mut(entry)) {
            entry.time = Some(time);
            if let Some(note) = note {
                entry.note = note;
            }
        }
        self.trim();
    }
}

thread_local! {
    static RECORDER: RefCell<Option<Recorder>> = const { RefCell::new(None) };
}

fn env_on() -> bool {
    std::env::var_os("RIPPLET_TRACE").is_some_and(|v| !v.is_empty() && v != "0")
}

fn with(f: impl FnOnce(&mut Recorder)) {
    // Views may unmount while the thread's locals are being torn down.
    let _ = RECORDER.try_with(|r| {
        if let Some(recorder) = r.borrow_mut().as_mut() {
            f(recorder);
        }
    });
}

pub(crate) fn place(location: &Location<'_>) -> String {
    let file = location.file();
    format!("{}:{}", file.rsplit_once("src/").map_or(file, |(_, f)| f), location.line())
}

fn node(node: &TraceNode) -> String {
    let name = crate::devtools::short_type(node.type_name);
    match node.location {
        Some(at) if name.is_empty() || name == "()" => place(at),
        Some(at) => format!("{name} {}", place(at)),
        None => name,
    }
}

type Tracer = Rc<dyn Fn(TraceEvent)>;

/// Who hears what the reactive graph does. It reports to one tracer; this
/// lets several listen.
#[derive(Clone, Copy)]
pub(crate) enum Listener {
    Trace,
    FlightRecorder,
}

thread_local! {
    static LISTENERS: RefCell<[Option<Tracer>; 2]> = const { RefCell::new([None, None]) };
}

/// Starts or stops telling `who`.
pub(crate) fn listen(who: Listener, tracer: Option<Tracer>) {
    let all: Vec<Tracer> = LISTENERS.with(|l| {
        l.borrow_mut()[who as usize] = tracer;
        l.borrow().iter().flatten().cloned().collect()
    });
    set_tracer(
        (!all.is_empty()).then(|| -> Tracer { Rc::new(move |event| all.iter().for_each(|t| t(event))) }),
    );
}

fn install(recorder: Recorder) {
    RECORDER.with(|r| *r.borrow_mut() = Some(recorder));
    listen(
        Listener::Trace,
        Some(Rc::new(|event| match event {
            TraceEvent::Written { node: n, at, .. } => with(|r| r.wrote(n.id, node(&n), place(at))),
            TraceEvent::Started(n) => {
                let what = if n.kind == NodeKind::Memo { What::Memo } else { What::Effect };
                with(|r| r.start(what, node(&n), "", n.cause));
            }
            TraceEvent::Finished { node, changed, duration, .. } => with(|r| {
                if node.kind == NodeKind::Memo
                    && changed
                    && let Some(place) = r.open.last().copied()
                {
                    r.changes.insert(node.id, place);
                }
                r.finish(duration, (!changed).then_some(" (unchanged)"));
            }),
            _ => {}
        })),
    );
}

fn uninstall() {
    listen(Listener::Trace, None);
    let _ = RECORDER.try_with(|r| r.borrow_mut().take());
}

/// A recording made by [`testing::trace`](crate::testing::trace); it stops
/// when dropped. Prints as all its steps.
#[must_use = "recording stops when this is dropped"]
pub struct Trace(());

impl Trace {
    pub(crate) fn start() -> Trace {
        let recording = RECORDER.with(|r| r.borrow().as_ref().is_some_and(|r| r.explicit));
        assert!(!recording, "ripplet: this thread is already being traced");
        install(Recorder::new(true));
        Trace(())
    }

    /// All the work done since the recording started. Subtract an earlier
    /// reading for the work done since then.
    pub fn work(&self) -> WorkCounts {
        let mut work = WorkCounts::default();
        with(|r| work = r.total);
        work
    }

    /// The steps so far.
    pub fn steps(&self) -> Vec<TraceStep> {
        let mut steps = Vec::new();
        with(|r| steps = r.steps.clone());
        steps
    }

    /// Why something last ran: what changed, the code that changed it, and
    /// what ran that code, back to the test's step.
    ///
    /// `what` is any part of the thing's line in the trace: a component, memo
    /// or effect by where it was created (`cart.rs:31`, or `render cart.rs`
    /// for the last component drawn from that file), or a signal or memo by
    /// its type. For example:
    ///
    /// ```text
    /// render cart.rs:31
    ///   because memo i32 cart.rs:12 changed
    ///   because signal i32 cart.rs:9 was set at cart.rs:24
    ///   written by command cart.add
    ///   in click(add-one)
    /// ```
    pub fn why(&self, what: &str) -> String {
        let mut answer = String::new();
        with(|r| answer = r.why(what));
        answer
    }
}

impl fmt::Display for Trace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.steps().iter().try_for_each(|step| step.fmt(f))
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        with(Recorder::close);
        uninstall();
    }
}

/// Ends its step when dropped.
pub(crate) struct Step(());

impl Drop for Step {
    fn drop(&mut self) {
        with(Recorder::close);
    }
}

/// Starts the step that opens the app, and with it the recording that
/// `RIPPLET_TRACE` asks for.
pub(crate) fn open_step(name: &str) -> Step {
    let recording = RECORDER.with(|r| r.borrow().as_ref().is_some_and(|r| r.explicit));
    if !recording && env_on() {
        install(Recorder::new(false));
    }
    step(|| name.to_string())
}

pub(crate) fn step(name: impl FnOnce() -> String) -> Step {
    with(|r| r.begin(name()));
    Step(())
}

/// Explains redraws (see [`reason`]) from now on, or stops. A test's own
/// recording goes on as it is.
pub(crate) fn explain_redraws(on: bool) {
    let recording = RECORDER.with(|r| r.borrow().is_some());
    let live = RECORDER.with(|r| r.borrow().as_ref().is_some_and(|r| r.reasons.is_some()));
    if on && !recording {
        install(Recorder { reasons: Some(HashMap::new()), ..Default::default() });
    } else if !on && live {
        uninstall();
    }
}

/// What made the component created at `location` last redraw, a line per
/// cause, if it did because of a change since [`explain_redraws`].
pub(crate) fn reason(location: Site) -> Option<String> {
    let mut reason = None;
    with(|r| reason = r.reasons.as_ref().and_then(|all| all.get(location).cloned()));
    reason
}

/// Times a run until dropped, if a recording is on.
pub(crate) struct Run(Option<Instant>);

impl Drop for Run {
    fn drop(&mut self) {
        if let Some(started) = self.0 {
            with(|r| r.finish(started.elapsed(), None));
        }
    }
}

fn run(
    what: What,
    of: impl FnOnce() -> String,
    note: &'static str,
    cause: impl FnOnce() -> Option<NodeId>,
) -> Run {
    let mut started = None;
    with(|r| {
        r.start(what, of(), note, cause());
        started = Some(Instant::now());
    });
    Run(started)
}

pub(crate) fn command(id: &str) -> Run {
    run(What::Command, || id.to_string(), "", || None)
}

pub(crate) fn render(
    location: &'static Location<'static>,
    wasted: bool,
    cause: impl FnOnce() -> Option<NodeId>,
) -> Run {
    let run = run(
        What::Render,
        || place(location),
        if wasted { WASTED } else { "" },
        || if wasted { None } else { cause() },
    );
    with(|r| {
        if wasted {
            r.count(|w| w.wasted_renders += 1);
        } else {
            r.explain(location);
        }
    });
    run
}

pub(crate) fn mounted(location: &'static Location<'static>) {
    with(|r| _ = r.add(What::Mount, place(location), ""));
}

pub(crate) fn unmounted(location: &'static Location<'static>) {
    with(|r| _ = r.add(What::Unmount, place(location), ""));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_recording_keeps_its_counts_but_not_every_line() {
        for (explicit, limit, steps) in [(true, TEST_ENTRIES, 3), (false, LIVE_ENTRIES, 2)] {
            let mut r = Recorder { explicit, ..Default::default() };
            let work = 2 * limit + 5;
            for name in ["one", "two", "three"] {
                r.begin(name.to_string());
                if name == "two" {
                    for _ in 0..work {
                        r.start(What::Effect, "x".into(), "", None);
                        r.finish(Duration::ZERO, None);
                    }
                }
            }
            assert_eq!((r.total.effects, r.steps.len(), r.held), (work as u64, steps, 5));
            let two = &r.steps[steps - 2];
            assert_eq!((two.work.effects, two.entries.len(), two.forgotten), (work as u64, 5, 2 * limit));
            assert!(two.to_string().contains("earlier lines were dropped"));
            assert!(r.why("effect x").contains("in two"));
        }
    }
}
