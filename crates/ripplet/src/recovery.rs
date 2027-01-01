//! Unsaved work that survives a crash: open documents are backed up every
//! minute, and offered when the app starts after it ended without saving.
//!
//! To find out why the app crashed, see [`recorder`](crate::recorder).
//!
//! It builds on the documents an app gives to [`unsaved`](crate::unsaved):
//! say what to back up of one, and how to open it again.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! use ripplet::gpui::Task;
//! use ripplet::recovery::{self, Backup, Recoverable, Snapshot};
//! # use ripplet::unsaved::{self, Documents, Saved};
//! # #[derive(Clone, Copy)]
//! # struct Notes { open: SignalMap<u32, String>, changed: SignalMap<u32, bool> }
//! # impl Documents for Notes {
//! #     type Id = u32;
//! #     fn open(&self) -> Vec<u32> { self.open.keys() }
//! #     fn name(&self, id: &u32) -> String { format!("Note {id}") }
//! #     fn is_unsaved(&self, id: &u32) -> bool { self.changed.get(id).unwrap_or(false) }
//! #     fn save(&self, _: &u32) -> Task<Saved> { Task::ready(Saved::Yes) }
//! #     fn close(&self, id: &u32) { self.open.remove(id); }
//! # }
//!
//! impl Recoverable for Notes {
//!     fn snapshot(&self, id: &u32) -> Task<Option<Snapshot>> {
//!         let text = self.open.get(id).unwrap_or_default();
//!         Task::ready(Some(Snapshot::new(text.into_bytes())))
//!     }
//!     fn restore(&self, backup: Backup) -> Task<Result<u32, String>> {
//!         let id = self.open.keys().into_iter().max().unwrap_or(0) + 1;
//!         self.open.insert(id, String::from_utf8_lossy(&backup.bytes).into_owned());
//!         self.changed.insert(id, true); // it still has to be saved
//!         Task::ready(Ok(id))
//!     }
//! }
//!
//! fn root() -> Component {
//!     component_with(|window, cx| {
//!         let notes = Notes { open: signal_map(), changed: signal_map() };
//!         let guard = unsaved::guard(notes);
//!         guard.watch(window, cx);
//!         let recovery = recovery::start(notes);
//!         move |_, _| div().size_full().child(guard.dialog()).child(recovery.dialog())
//!     })
//! }
//! # fn main() {}
//! ```
//!
//! A backup is deleted when its document is saved or closed, or given up on
//! in the guard's question. Several running copies of the app keep theirs
//! apart, and one that is started doesn't offer those of one still running.
//!
//! The last one is made as the app quits, for when nobody was asked about
//! unsaved work: macOS doesn't let the app ask when it is quit from the Dock
//! or the user logs out. Only what [`snapshot`](Recoverable::snapshot) gives
//! within about 0.2 seconds is in it.
//!
//! Backups are as readable as the documents: they are in the `recovery`
//! folder of [`app_data_dir`](crate::app_data_dir), on Unix for the user
//! alone. If a document is encrypted, encrypt its [`Snapshot`] too.

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fs::{File, TryLockError};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::future::LocalBoxFuture;
use gpui::prelude::*;
use gpui::{FontWeight, Task, div, px};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ui::{Variant, button, use_theme};
use crate::unsaved::Documents;
use crate::{
    Component, Signal, batch, effect, modal, on_cleanup, signal, sleep, spawn_background, spawn_local, toast,
    untrack,
};

/// How often documents are backed up unless [`Recovery::every`] says otherwise.
const EVERY: Duration = Duration::from_secs(60);

/// A document's content, to back up.
#[derive(Clone, Debug)]
pub struct Snapshot {
    bytes: Arc<Vec<u8>>,
    note: Value,
}

impl Snapshot {
    /// The document as bytes, in whatever form [`Recoverable::restore`] reads.
    pub fn new(bytes: impl Into<Arc<Vec<u8>>>) -> Self {
        Snapshot { bytes: bytes.into(), note: Value::Null }
    }

    /// Something to remember with it, such as the path it is saved to.
    pub fn note(mut self, note: impl Into<Value>) -> Self {
        self.note = note.into();
        self
    }
}

/// A backup to open again.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Backup {
    /// What the document was called.
    pub name: String,
    /// The [`Snapshot`]'s bytes.
    pub bytes: Vec<u8>,
    /// The [`Snapshot`]'s note, or null.
    pub note: Value,
}

/// Documents that can be backed up and opened again.
pub trait Recoverable: Documents {
    /// What to back up of a document with unsaved changes. `Task::ready` if
    /// that is quick; encode a large one with
    /// [`spawn_background`], as the user is working.
    /// `None` if it can't be done just now.
    fn snapshot(&self, id: &Self::Id) -> Task<Option<Snapshot>>;

    /// Opens a backup as a document with unsaved changes. The error is shown,
    /// and the backup is kept.
    fn restore(&self, backup: Backup) -> Task<Result<Self::Id, String>>;
}

/// A backup from an earlier run, as the question lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    /// What the document was called.
    pub name: String,
    /// The [`Snapshot`]'s note, or null.
    pub note: Value,
    /// When it was backed up.
    pub at: SystemTime,
    folder: PathBuf,
    file: u64,
}

/// Backs up `documents` for as long as the running scope exists, and offers
/// what an earlier run left. See the [module docs](self).
#[track_caller]
pub fn start<D: Recoverable>(documents: D) -> Recovery<D> {
    start_at(crate::app_data_dir().map(|dir| dir.join("recovery")), documents)
}

/// [`start`] with a folder of your own for the backups.
#[track_caller]
pub fn start_in<D: Recoverable>(folder: impl Into<PathBuf>, documents: D) -> Recovery<D> {
    start_at(Some(folder.into()), documents)
}

#[track_caller]
fn start_at<D: Recoverable>(root: Option<PathBuf>, documents: D) -> Recovery<D> {
    let (claimed, offers) = root.as_deref().map(claim).unwrap_or_default();
    let recovery = Recovery {
        state: signal(Rc::new(State {
            documents,
            store: root.map(|root| Arc::new(Store::new(root))),
            kept: RefCell::default(),
            given_up: RefCell::default(),
            busy: Cell::default(),
            claimed: RefCell::new(claimed),
        })),
        every: signal(EVERY),
        open: signal(!offers.is_empty()),
        offers: signal(offers),
        restoring: signal(false),
    };
    // The guard tells of documents that are given up on as the app quits.
    let state = recovery.state.get_untracked();
    let gave_up: GaveUp = Rc::new(move |id| {
        if let Some(id) = id.downcast_ref::<D::Id>() {
            state.forget(id);
            state.given_up.borrow_mut().push(id.clone());
        }
    });
    let mine = Rc::downgrade(&gave_up);
    GAVE_UP.with_borrow_mut(|all| all.push((TypeId::of::<D>(), gave_up)));
    on_cleanup(move || {
        let _ = GAVE_UP.try_with(|all| {
            all.borrow_mut().retain(|(_, f)| !std::ptr::addr_eq(Rc::as_ptr(f), mine.as_ptr()))
        });
    });
    let state = recovery.state.get_untracked();
    let last: LastRound = Rc::new(move || state.clone().last_round());
    let mine = Rc::downgrade(&last);
    LAST_ROUNDS.with_borrow_mut(|all| all.push(last));
    on_cleanup(move || {
        let _ = LAST_ROUNDS
            .try_with(|all| all.borrow_mut().retain(|f| !std::ptr::addr_eq(Rc::as_ptr(f), mine.as_ptr())));
    });
    // Saved and closed documents lose their backup at once, if the app keeps
    // them in signals, and at the next round otherwise.
    effect(move || {
        let state = recovery.state.get_untracked();
        for id in state.documents.open() {
            state.documents.is_unsaved(&id);
        }
        untrack(|| state.forget_finished());
    });
    let task = spawn_local(async move {
        let mut failing = false;
        loop {
            sleep(recovery.every.get_untracked()).await;
            match recovery.back_up().await {
                Ok(()) => failing = false,
                // Said once, not every minute.
                Err(why) if !failing => {
                    failing = true;
                    toast::error(format!("Unsaved changes aren't being backed up: {why}"));
                }
                Err(_) => {}
            }
        }
    });
    on_cleanup(move || drop(task));
    recovery
}

type GaveUp = Rc<dyn Fn(&dyn Any)>;
type LastRound = Rc<dyn Fn() -> LocalBoxFuture<'static, ()>>;

thread_local! {
    static LAST_ROUNDS: RefCell<Vec<LastRound>> = const { RefCell::new(Vec::new()) };
}

/// The app quits, maybe without having asked: the system can end it, as from
/// the Dock on a Mac. Takes the snapshots at once, while the documents are
/// there; what is returned writes them.
#[cfg(feature = "persist")]
pub(crate) fn quit() -> impl Future<Output = ()> + 'static {
    let all = LAST_ROUNDS.with_borrow(Clone::clone);
    let rounds: Vec<_> = all
        .iter()
        // One that panics must not cost the others their backup.
        .filter_map(|f| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f())).ok())
        .collect();
    async move { _ = futures::future::join_all(rounds).await }
}

thread_local! {
    static GAVE_UP: RefCell<Vec<(TypeId, GaveUp)>> = const { RefCell::new(Vec::new()) };
}

/// The user gave up on a document of `D`: its backup goes too.
pub(crate) fn gave_up<D: Documents>(id: &D::Id) {
    let told: Vec<GaveUp> = GAVE_UP.with_borrow(|all| {
        all.iter().filter(|(of, _)| *of == TypeId::of::<D>()).map(|(_, f)| f.clone()).collect()
    });
    told.iter().for_each(|f| f(id));
}

/// Backs up documents and offers what was left; made by [`start`]. `Copy`.
pub struct Recovery<D: Recoverable> {
    state: Signal<Rc<State<D>>>,
    every: Signal<Duration>,
    open: Signal<bool>,
    offers: Signal<Vec<Offer>>,
    restoring: Signal<bool>,
}

impl<D: Recoverable> Clone for Recovery<D> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<D: Recoverable> Copy for Recovery<D> {}

impl<D: Recoverable> std::fmt::Debug for Recovery<D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recovery").finish_non_exhaustive()
    }
}

struct State<D: Recoverable> {
    documents: D,
    /// `None` without a folder to use: nothing is backed up.
    store: Option<Arc<Store>>,
    /// The documents backed up now.
    kept: RefCell<Vec<(D::Id, Kept)>>,
    /// Given up on in the question, so not to be backed up as the app quits.
    given_up: RefCell<Vec<D::Id>>,
    /// A round is running.
    busy: Cell<bool>,
    /// Earlier runs' folders, while something in them is on offer.
    claimed: RefCell<Vec<Session>>,
}

#[derive(Clone)]
struct Kept {
    file: u64,
    /// What was written last, if anything was.
    written: Option<(Description, u64)>,
}

impl<D: Recoverable> State<D> {
    fn forget(&self, id: &D::Id) {
        let kept = {
            let mut kept = self.kept.borrow_mut();
            kept.iter().position(|(k, _)| k == id).map(|i| kept.swap_remove(i).1)
        };
        if let (Some(kept), Some(store)) = (kept, &self.store) {
            store.remove(kept.file);
        }
    }

    fn is_unsaved(&self, id: &D::Id) -> bool {
        self.documents.open().contains(id) && self.documents.is_unsaved(id)
    }

    fn forget_finished(&self) {
        let ids: Vec<_> = self.kept.borrow().iter().map(|(id, _)| id.clone()).collect();
        ids.iter().filter(|id| !self.is_unsaved(id)).for_each(|id| self.forget(id));
    }

    fn last_round(self: Rc<Self>) -> LocalBoxFuture<'static, ()> {
        let Some(store) = self.store.clone() else { return Box::pin(async {}) };
        // The round that is running is as new.
        if self.busy.get() {
            return Box::pin(async {});
        }
        let snapshots: Vec<_> = untrack(|| {
            self.forget_finished();
            let given_up = self.given_up.borrow();
            self.documents
                .open()
                .into_iter()
                .filter(|id| self.documents.is_unsaved(id) && !given_up.contains(id))
                .map(|id| {
                    let kept =
                        self.kept.borrow().iter().find(|(k, _)| *k == id).map(|(_, kept)| kept.clone());
                    let kept = kept.unwrap_or_else(|| Kept { file: store.new_file(), written: None });
                    (self.documents.name(&id), kept, self.documents.snapshot(&id))
                })
                .collect()
        });
        Box::pin(async move {
            let write = async |(name, kept, snapshot): (String, Kept, Task<Option<Snapshot>>)| {
                let Some(Snapshot { bytes, note }) = snapshot.await else { return };
                let description = Description { name: name.clone(), note, at: 0 };
                if let Err(why) = store.write(kept.file, kept.written, description, &bytes) {
                    eprintln!("{name} couldn't be backed up: {why}");
                }
            };
            // Together: a slow one must not keep the others from being written.
            futures::future::join_all(snapshots.into_iter().map(write)).await;
        })
    }

    /// Backs up one document, if it has changed since.
    async fn keep(&self, store: &Arc<Store>, id: &D::Id) -> Result<(), String> {
        if !untrack(|| self.is_unsaved(id)) {
            return Ok(());
        }
        let snapshot = untrack(|| self.documents.snapshot(id));
        let Some(Snapshot { bytes, note }) = snapshot.await else { return Ok(()) };
        // It may have been saved meanwhile.
        if !untrack(|| self.is_unsaved(id)) {
            return Ok(());
        }
        let description = Description { name: untrack(|| self.documents.name(id)), note, at: 0 };
        let kept = {
            let mut all = self.kept.borrow_mut();
            match all.iter().find(|(k, _)| k == id) {
                Some((_, kept)) => kept.clone(),
                None => {
                    let kept = Kept { file: store.new_file(), written: None };
                    all.push((id.clone(), kept.clone()));
                    kept
                }
            }
        };
        let (store, file, name) = (store.clone(), kept.file, description.name.clone());
        let written =
            spawn_background(async move { store.write(file, kept.written, description, &bytes) }).await;
        let written = written.map_err(|e| format!("{name}: {e}"))?;
        if let Some((_, kept)) = self.kept.borrow_mut().iter_mut().find(|(_, kept)| kept.file == file) {
            kept.written = Some(written);
        }
        Ok(())
    }
}

impl<D: Recoverable> Recovery<D> {
    /// How often documents are backed up. A minute, unless this is called.
    pub fn every(self, time: Duration) -> Self {
        self.every.set(time);
        self
    }

    /// Backs up every document with unsaved changes now. The error names
    /// those that couldn't be; the others are safe.
    pub fn back_up(&self) -> Task<Result<(), String>> {
        let state = self.state.get_untracked();
        spawn_local(async move {
            let Some(store) = state.store.clone() else {
                return Err("there is no folder for it".into());
            };
            // One round at a time: two would write one document twice.
            while state.busy.replace(true) {
                sleep(Duration::from_millis(20)).await;
            }
            let _done = Done(state.clone());
            // The app went on, so these are documents like any other.
            state.given_up.borrow_mut().clear();
            untrack(|| state.forget_finished());
            let mut errors = Vec::new();
            for id in untrack(|| state.documents.open()) {
                if let Err(why) = state.keep(&store, &id).await {
                    errors.push(why);
                }
            }
            if errors.is_empty() { Ok(()) } else { Err(errors.join("; ")) }
        })
    }

    /// What earlier runs left, tracked.
    pub fn offers(&self) -> Vec<Offer> {
        self.offers.get()
    }

    /// Whether the question is on screen, tracked.
    pub fn is_asking(&self) -> bool {
        self.open.get()
    }

    /// Asks again about what is on [offer](Self::offers), for a menu entry.
    pub fn ask(&self) {
        self.open.set(self.offers.with_untracked(|o| !o.is_empty()));
    }

    /// Closes the question. What was offered is offered again next time.
    pub fn later(&self) {
        self.open.set(false);
    }

    /// Opens everything on offer. An old backup is deleted once the document
    /// it became is backed up itself, so another crash loses nothing. Those
    /// that can't be opened stay on offer.
    pub fn restore(&self) {
        if self.restoring.get_untracked() {
            return;
        }
        self.restoring.set(true);
        let (recovery, state) = (*self, self.state.get_untracked());
        spawn_local(async move {
            let (mut opened, mut failed, mut errors) = (Vec::new(), Vec::new(), Vec::new());
            for offer in recovery.offers.get_untracked() {
                let from = offer.clone();
                let bytes =
                    spawn_background(async move { std::fs::read(data(&from.folder, from.file)) }).await;
                let id = match bytes {
                    Ok(bytes) => {
                        let backup = Backup { name: offer.name.clone(), bytes, note: offer.note.clone() };
                        untrack(|| state.documents.restore(backup)).await
                    }
                    Err(e) => Err(e.to_string()),
                };
                match id {
                    Ok(id) => opened.push((offer, id)),
                    Err(why) => {
                        errors.push(format!("{}: {why}", offer.name));
                        failed.push(offer);
                    }
                }
            }
            // The window that asked may be closed by now, and its state gone.
            if !opened.is_empty()
                && recovery.offers.is_alive()
                && let Err(why) = recovery.back_up().await
            {
                toast::error(format!("The restored documents aren't backed up yet: {why}"));
            }
            for (offer, id) in opened {
                let safe = state.kept.borrow().iter().any(|(k, kept)| *k == id && kept.written.is_some());
                // Or saved already, or closed: the user has dealt with it.
                if safe || !untrack(|| state.is_unsaved(&id)) {
                    state.take_back(&offer);
                }
            }
            if !errors.is_empty() {
                toast::error(format!("Couldn't restore {}", errors.join("; ")));
            }
            if recovery.offers.is_alive() {
                batch(|| {
                    recovery.restoring.set(false);
                    recovery.open.set(!failed.is_empty());
                    recovery.offers.set(failed);
                });
            }
        })
        .detach();
    }

    /// Deletes everything on offer.
    pub fn discard(&self) {
        if self.restoring.get_untracked() {
            return;
        }
        let state = self.state.get_untracked();
        self.offers.get_untracked().iter().for_each(|offer| state.take_back(offer));
        batch(|| {
            self.open.set(false);
            self.offers.set(Vec::new());
        });
    }

    /// The question at the start, about what an earlier run left. Mount it
    /// once, at the root.
    #[track_caller]
    pub fn dialog(&self) -> Component {
        let recovery = *self;
        modal(self.open, "Restore unsaved work", move || {
            let t = use_theme();
            let restoring = recovery.restoring.get();
            let offers = recovery.offers.get();
            let list = offers.iter().enumerate().map(|(i, offer)| {
                div()
                    .id(("recovery-offer", i))
                    .role(gpui::Role::ListItem)
                    .aria_label(format!("{}, {}", offer.name, ago(offer.at)))
                    .flex()
                    .justify_between()
                    .gap_3()
                    .px_2()
                    .py_1()
                    .rounded(t.corner(6.))
                    .bg(t.background)
                    .child(
                        div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(offer.name.clone()),
                    )
                    .child(div().flex_none().text_color(t.muted).child(ago(offer.at)))
            });
            div()
                .w(px(420.))
                .flex()
                .flex_col()
                .gap_3()
                .child(div().text_color(t.muted).child(gpui::text!("The app ended before these were saved.")))
                .child(
                    div()
                        .id("recovery-list")
                        .flex()
                        .flex_col()
                        .gap_1()
                        .max_h(px(220.))
                        .overflow_y_scroll()
                        .children(list),
                )
                .child(
                    div()
                        .flex()
                        // Drawn from the right: Tab, and Enter at once, start at the answer that
                        // loses nothing.
                        .flex_row_reverse()
                        .gap_2()
                        .pt_2()
                        .child(
                            button(
                                "recovery-restore",
                                if restoring { "Restoring…" } else { "Restore" },
                                Variant::Primary,
                            )
                            .on_click(move |_, _, _| recovery.restore()),
                        )
                        .child(
                            button("recovery-later", "Later", Variant::Ghost)
                                .on_click(move |_, _, _| recovery.later()),
                        )
                        .child(
                            button("recovery-discard", "Delete them", Variant::Danger)
                                .on_click(move |_, _, _| recovery.discard()),
                        ),
                )
        })
    }
}

impl<D: Recoverable> State<D> {
    /// Deletes an earlier run's backup.
    fn take_back(&self, offer: &Offer) {
        remove(&offer.folder, offer.file);
        // The last one takes its folder along.
        self.claimed.borrow_mut().retain(|session| !session.clear());
    }
}

struct Done<D: Recoverable>(Rc<State<D>>);

impl<D: Recoverable> Drop for Done<D> {
    fn drop(&mut self) {
        self.0.busy.set(false);
    }
}

/// "5 minutes ago".
fn ago(at: SystemTime) -> String {
    let minutes = at.elapsed().unwrap_or_default().as_secs() / 60;
    let (n, unit) = match minutes {
        0 => return "just now".into(),
        1..60 => (minutes, "minute"),
        60..1440 => (minutes / 60, "hour"),
        _ => (minutes / 1440, "day"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

// ===========================================================================
// On disk
// ===========================================================================
//
// Each running app has a folder of its own, `<session>/`, and holds a lock on
// `<session>.lock` beside it: when the lock is free, that app is gone. The
// lock is there before the folder is, so a folder without one is abandoned.
// A document is `<n>.data`, and `<n>.json` that describes it, which is written
// last and deleted first: what has none is not a backup.

/// `<n>.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Description {
    name: String,
    #[serde(default)]
    note: Value,
    /// Seconds since 1970.
    at: u64,
}

fn data(folder: &Path, file: u64) -> PathBuf {
    folder.join(format!("{file}.data"))
}

fn description(folder: &Path, file: u64) -> PathBuf {
    folder.join(format!("{file}.json"))
}

fn remove(folder: &Path, file: u64) {
    let _ = std::fs::remove_file(description(folder, file));
    let _ = std::fs::remove_file(data(folder, file));
}

/// Replaces `path` in one step, and only once `bytes` are on the disk.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let new = path.with_extension("new");
    let written = crate::private::create(&new).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    let done = written.and_then(|()| std::fs::rename(&new, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

/// A folder of backups whose lock this app holds.
struct Session {
    folder: PathBuf,
    lock_path: PathBuf,
    /// Held while this exists.
    _lock: Option<File>,
}

impl Session {
    fn new(root: &Path) -> io::Result<Session> {
        crate::private::folder(root)?;
        loop {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
            let name = format!("{}-{now}", std::process::id());
            let lock_path = root.join(format!("{name}.lock"));
            let lock = match File::options().write(true).create_new(true).open(&lock_path) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                lock => lock?,
            };
            match lock.try_lock() {
                // Another copy that was starting took it for abandoned.
                Err(TryLockError::WouldBlock) => continue,
                Ok(()) if !lock_path.exists() => continue,
                // No locks on this disk: others will offer these as well.
                Ok(()) | Err(TryLockError::Error(_)) => {}
            }
            let folder = root.join(&name);
            crate::private::folder(&folder)?;
            return Ok(Session { folder, lock_path, _lock: Some(lock) });
        }
    }

    /// Takes over a folder, if the app it belonged to is gone.
    fn take_over(folder: PathBuf) -> Option<Session> {
        let lock_path = folder.with_extension("lock");
        let lock = File::options().write(true).create(true).truncate(false).open(&lock_path).ok();
        if let Some(lock) = &lock
            && matches!(lock.try_lock(), Err(TryLockError::WouldBlock))
        {
            return None;
        }
        Some(Session { folder, lock_path, _lock: lock })
    }

    fn offers(&self) -> Vec<Offer> {
        let mut offers = Vec::new();
        for entry in std::fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let Some(file) = path.file_stem().and_then(|s| s.to_str()?.parse::<u64>().ok()) else { continue };
            let is = |extension: &str| path.extension().is_some_and(|e| e == extension);
            if is("json") && data(&self.folder, file).is_file() {
                let read =
                    std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Description>(&b).ok());
                if let Some(Description { name, note, at }) = read {
                    let at = UNIX_EPOCH.checked_add(Duration::from_secs(at)).unwrap_or(UNIX_EPOCH);
                    offers.push(Offer { name, note, at, folder: self.folder.clone(), file });
                }
            } else if (is("data") || is("new")) && !description(&self.folder, file).exists() {
                // Deleted, or never finished.
                let _ = std::fs::remove_file(&path);
            }
        }
        offers.sort_by_key(|offer| offer.file);
        offers
    }

    /// Deletes the folder and its lock if nothing is left in it.
    fn clear(&self) -> bool {
        // Fails if there is.
        let empty = std::fs::remove_dir(&self.folder).is_ok() || !self.folder.exists();
        if empty {
            let _ = std::fs::remove_file(&self.lock_path);
        }
        empty
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Closing the file isn't enough: a program being started at this
        // moment briefly has it open as well, and with it the lock.
        if let Some(lock) = &self._lock {
            let _ = lock.unlock();
        }
    }
}

/// Takes over what apps that are gone left in `root`.
fn claim(root: &Path) -> (Vec<Session>, Vec<Offer>) {
    let (mut sessions, mut offers) = (Vec::new(), Vec::new());
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let mut folder = entry.path();
        // A lock without a folder is taken over as well, to delete it.
        if folder.extension().is_some_and(|e| e == "lock") {
            folder.set_extension("");
            if folder.exists() {
                continue;
            }
        } else if !folder.is_dir() {
            continue;
        }
        let Some(session) = Session::take_over(folder) else { continue };
        let found = session.offers();
        if found.is_empty() {
            session.clear();
        } else {
            offers.extend(found);
            sessions.push(session);
        }
    }
    (sessions, offers)
}

/// This app's own backups. Documents are written in the background, so it is
/// locked only for short steps, never while one is.
struct Store {
    root: PathBuf,
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    session: Option<Session>,
    files: u64,
    /// Deleted while they were perhaps being written.
    gone: HashSet<u64>,
}

impl Store {
    fn new(root: PathBuf) -> Self {
        Store { root, inner: Mutex::default() }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn new_file(&self) -> u64 {
        let mut inner = self.lock();
        inner.files += 1;
        inner.files
    }

    /// Writes a backup, unless it is what was `written` before.
    fn write(
        &self,
        file: u64,
        written: Option<(Description, u64)>,
        mut new: Description,
        bytes: &[u8],
    ) -> io::Result<(Description, u64)> {
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        let hash = hasher.finish();
        let folder = {
            let mut inner = self.lock();
            if inner.session.is_none() {
                inner.session = Some(Session::new(&self.root)?);
            }
            inner.session.as_ref().expect("just made").folder.clone()
        };
        if let Some((old, old_hash)) = written
            && old_hash == hash
            && (&old.name, &old.note) == (&new.name, &new.note)
            && description(&folder, file).is_file()
            && data(&folder, file).is_file()
        {
            return Ok((old, hash));
        }
        // Something may have cleaned it up.
        crate::private::folder(&folder)?;
        replace(&data(&folder, file), bytes)?;
        new.at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let json = serde_json::to_vec(&new)?;
        let mut inner = self.lock();
        if inner.gone.remove(&file) {
            remove(&folder, file);
        } else {
            replace(&description(&folder, file), &json)?;
        }
        Ok((new, hash))
    }

    /// Deletes a backup. One that is being written is deleted when it's done.
    fn remove(&self, file: u64) {
        let mut inner = self.lock();
        inner.gone.insert(file);
        if let Some(session) = &inner.session {
            remove(&session.folder, file);
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(session) = &self.session {
            session.clear();
        }
    }
}
