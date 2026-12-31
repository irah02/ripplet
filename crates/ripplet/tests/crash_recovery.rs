//! `crash_recovery`: unsaved work survives the app ending without saving.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{Task, TestAppContext};
use ripplet::crash_recovery::{Backup, Recoverable, Recovery, Snapshot, start_in};
use ripplet::prelude::*;
use ripplet::reactive::Root;
use ripplet::testing::{click, exists, mount, press, settle};
use ripplet::unsaved::{Documents, Guard, Saved, guard};

#[derive(Clone, Copy)]
struct Notes {
    open: Signal<Vec<(u32, String)>>,
    unsaved: Signal<Vec<u32>>,
    /// Snapshots wait while this is set.
    slow: Signal<bool>,
}

impl Notes {
    fn new() -> Self {
        Notes { open: signal(Vec::new()), unsaved: signal(Vec::new()), slow: signal(false) }
    }
    fn write(&self, id: u32, text: &str) {
        self.open.update(|o| {
            o.retain(|(i, _)| *i != id);
            o.push((id, text.to_string()));
        });
        self.unsaved.update(|u| {
            u.retain(|i| *i != id);
            u.push(id);
        });
    }
    fn saved(&self, id: u32) {
        self.unsaved.update(|u| u.retain(|i| *i != id));
    }
    fn text(&self, id: u32) -> Option<String> {
        self.open.get_untracked().into_iter().find(|(i, _)| *i == id).map(|(_, t)| t)
    }
}

impl Documents for Notes {
    type Id = u32;
    fn open(&self) -> Vec<u32> {
        self.open.get().into_iter().map(|(id, _)| id).collect()
    }
    fn name(&self, id: &u32) -> String {
        format!("note {id}")
    }
    fn is_unsaved(&self, id: &u32) -> bool {
        self.unsaved.get().contains(id)
    }
    fn save(&self, id: &u32) -> Task<Saved> {
        self.saved(*id);
        Task::ready(Saved::Yes)
    }
    fn close(&self, id: &u32) {
        self.open.update(|o| o.retain(|(i, _)| i != id));
    }
}

impl Recoverable for Notes {
    fn snapshot(&self, id: &u32) -> Task<Option<Snapshot>> {
        let (slow, text) = (self.slow, self.text(*id).unwrap());
        let snapshot = Snapshot::new(text.into_bytes()).note(format!("/tmp/{id}"));
        if !slow.get_untracked() {
            return Task::ready(Some(snapshot));
        }
        spawn_ui(async move {
            while slow.get_untracked() {
                sleep(Duration::from_millis(5)).await;
            }
            Some(snapshot)
        })
    }
    fn restore(&self, backup: Backup) -> Task<Result<u32, String>> {
        let text = String::from_utf8(backup.bytes).unwrap();
        if text == "bad" {
            return Task::ready(Err("not a note".into()));
        }
        assert!(backup.note.as_str().unwrap().starts_with("/tmp/"));
        let id = 100 + self.open.get_untracked().len() as u32;
        self.write(id, &text);
        Task::ready(Ok(id))
    }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ripplet-recovery-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// The app starts. Dropping the root ends it, saving nothing.
fn run(dir: &Path) -> (Root, Notes, Recovery<Notes>) {
    let (root, (notes, recovery)) = Root::new(|| {
        let notes = Notes::new();
        (notes, start_in(dir, notes))
    });
    (root, notes, recovery)
}

fn pass(cx: &mut TestAppContext, time: Duration) {
    cx.executor().advance_clock(time);
    cx.run_until_parked();
}

fn minute(cx: &mut TestAppContext) {
    pass(cx, Duration::from_secs(61));
}

/// What is in the backups under `dir`.
fn backups(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for session in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        for file in std::fs::read_dir(session.path()).into_iter().flatten().flatten() {
            let path = file.path();
            if path.extension().is_some_and(|e| e == "json") {
                found.push(std::fs::read_to_string(path.with_extension("data")).unwrap());
            }
        }
    }
    found.sort();
    found
}

fn offered(recovery: Recovery<Notes>) -> Vec<String> {
    recovery.offers().into_iter().map(|o| o.name).collect()
}

fn is_empty(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_none())
}

#[gpui::test]
fn work_survives_one_crash_after_another(cx: &mut TestAppContext) {
    cx.update(ripplet::init);
    let dir = folder("crash");
    let (root, notes, recovery) = run(&dir);
    assert!(!recovery.is_asking(), "nothing was left");
    notes.write(1, "one");
    notes.write(2, "two");
    notes.open.update(|o| o.push((3, "unchanged".into())));
    minute(cx);
    assert_eq!(backups(&dir), ["one", "two"]);
    notes.write(1, "one more");
    minute(cx);
    assert_eq!(backups(&dir), ["one more", "two"]);
    drop(root);

    let (root, notes, recovery) = run(&dir);
    assert!(recovery.is_asking());
    let mut names = offered(recovery);
    names.sort();
    assert_eq!(names, ["note 1", "note 2"]);
    recovery.restore();
    cx.run_until_parked();
    let texts = notes.open.get_untracked().into_iter().map(|(_, t)| t).collect::<Vec<_>>();
    assert!(texts.contains(&"one more".into()) && texts.contains(&"two".into()), "{texts:?}");
    assert!(!recovery.is_asking() && offered(recovery).is_empty());
    assert_eq!(backups(&dir), ["one more", "two"], "backed up anew, and the old ones are gone");
    drop(root);

    let (root, _, recovery) = run(&dir);
    assert_eq!(offered(recovery).len(), 2, "crashed again at once");
    recovery.later();
    assert!(!recovery.is_asking());
    drop(root);
    let (root, _, recovery) = run(&dir);
    assert_eq!(offered(recovery).len(), 2, "put off, not lost");
    recovery.discard();
    assert!(!recovery.is_asking() && backups(&dir).is_empty());
    drop(root);
    assert!(is_empty(&dir), "nothing stays behind");
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn saved_and_closed_documents_lose_their_backup_at_once(cx: &mut TestAppContext) {
    cx.update(ripplet::init);
    let dir = folder("saved");
    let (root, notes, _recovery) = run(&dir);
    notes.write(1, "one");
    notes.write(2, "two");
    minute(cx);
    notes.saved(1);
    assert_eq!(backups(&dir), ["two"]);
    notes.close(&2);
    assert!(backups(&dir).is_empty());

    // Saved while its backup is being made.
    notes.slow.set(true);
    notes.write(3, "three");
    minute(cx);
    notes.saved(3);
    notes.slow.set(false);
    pass(cx, Duration::from_secs(1));
    assert!(backups(&dir).is_empty());
    drop(root);
    assert!(is_empty(&dir));
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn a_running_copys_backups_are_not_offered(cx: &mut TestAppContext) {
    cx.update(ripplet::init);
    let dir = folder("copies");
    let (first, notes, _) = run(&dir);
    notes.write(1, "first");
    minute(cx);
    let (second, notes, recovery) = run(&dir);
    assert!(offered(recovery).is_empty(), "the first still runs");
    notes.write(1, "second");
    minute(cx);
    assert_eq!(backups(&dir), ["first", "second"]);
    drop(first);
    let (third, _, recovery) = run(&dir);
    assert_eq!(offered(recovery).len(), 1);
    let (_fourth, _, recovery) = run(&dir);
    assert!(offered(recovery).is_empty(), "the third has it");
    drop((second, third));
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn one_that_fails_does_not_stop_the_others(cx: &mut TestAppContext) {
    cx.update(ripplet::init);
    let dir = folder("fails");
    let (root, notes, recovery) = run(&dir);
    notes.write(1, "bad");
    minute(cx);
    let session = std::fs::read_dir(&dir).unwrap().flatten().find(|e| e.path().is_dir()).unwrap().path();
    // A folder is in the way of the next write.
    std::fs::remove_file(session.join("1.data")).unwrap();
    std::fs::create_dir_all(session.join("1.data/x")).unwrap();
    notes.write(1, "worse");
    notes.write(2, "good");
    let result = std::rc::Rc::new(std::cell::RefCell::new(None));
    let (task, told) = (recovery.back_up(), result.clone());
    spawn_ui(async move { *told.borrow_mut() = Some(task.await) }).detach();
    cx.run_until_parked();
    assert!(result.take().unwrap().unwrap_err().starts_with("note 1: "));
    assert_eq!(std::fs::read_to_string(session.join("2.data")).unwrap(), "good");
    std::fs::remove_dir_all(session.join("1.data")).unwrap();
    notes.write(1, "bad");
    minute(cx);
    drop(root);

    // Neither one that can't be opened, nor files that aren't backups.
    std::fs::write(session.join("7.data"), "never finished").unwrap();
    std::fs::write(session.join("8.json"), "{").unwrap();
    let (root, notes, recovery) = run(&dir);
    assert_eq!(offered(recovery), ["note 1", "note 2"]);
    recovery.restore();
    cx.run_until_parked();
    assert_eq!(notes.open.get_untracked().len(), 1);
    assert_eq!(offered(recovery), ["note 1"], "kept, as it couldn't be opened");
    assert!(recovery.is_asking());
    drop(root);
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn what_has_not_changed_is_not_written_again(cx: &mut TestAppContext) {
    cx.update(ripplet::init);
    let dir = folder("same");
    let (_root, notes, recovery) = run(&dir);
    let _ = recovery.every(Duration::from_secs(5));
    notes.write(1, "one");
    minute(cx);
    let session = std::fs::read_dir(&dir).unwrap().flatten().find(|e| e.path().is_dir()).unwrap().path();
    let file = session.join("1.data");
    let old = std::time::UNIX_EPOCH + Duration::from_secs(1000);
    std::fs::File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();
    let modified = || std::fs::metadata(&file).unwrap().modified().unwrap();
    pass(cx, Duration::from_secs(6));
    assert_eq!(modified(), old);
    notes.write(1, "two");
    pass(cx, Duration::from_secs(6));
    assert_ne!(modified(), old, "every five seconds now");
    std::fs::remove_file(&file).unwrap();
    pass(cx, Duration::from_secs(6));
    assert!(file.is_file(), "missing, so written");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&session).unwrap().permissions().mode() & 0o777, 0o700);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn the_dialog_restores_and_the_guard_gives_up(cx: &mut TestAppContext) {
    cx.update(ripplet::init);
    let dir = folder("dialog");
    let (root, notes, _) = run(&dir);
    notes.write(1, "one");
    minute(cx);
    drop(root);

    let (_root, (notes, recovery, asks)) = Root::new(|| {
        let notes = Notes::new();
        (notes, start_in(&dir, notes), guard(notes))
    });
    let asks: Guard<Notes> = asks;
    let cx = mount(cx, move || {
        component(move || move |_, _| div().size_full().child(asks.dialog()).child(recovery.dialog()))
    });
    assert!(exists(cx, "recovery-restore"));
    // Without looking: Enter must not be what deletes the work.
    settle(cx);
    press(cx, "enter");
    cx.run_until_parked();
    settle(cx);
    assert!(!exists(cx, "recovery-restore"));
    assert_eq!(notes.text(100).as_deref(), Some("one"));
    assert_eq!(backups(&dir), ["one"]);

    let left = std::rc::Rc::new(std::cell::Cell::new(false));
    let leave = left.clone();
    asks.leave(move |_| leave.set(true));
    settle(cx);
    click(cx, "unsaved-discard");
    cx.run_until_parked();
    assert!(left.get());
    assert!(backups(&dir).is_empty(), "given up on: not offered next time");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Run by the test below, in a process of its own.
#[gpui::test]
#[ignore = "ends the process"]
fn an_app_that_aborts(cx: &mut TestAppContext) {
    let Some(dir) = std::env::var_os("RIPPLET_RECOVERY_ABORT") else { return };
    cx.update(ripplet::init);
    let (_root, notes, _) = run(Path::new(&dir));
    notes.write(1, "written before the end");
    minute(cx);
    std::process::abort();
}

#[gpui::test]
fn a_process_that_aborts_leaves_its_work(cx: &mut TestAppContext) {
    cx.update(ripplet::init);
    let dir = folder("abort");
    let ended = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "an_app_that_aborts", "--ignored"])
        .env("RIPPLET_RECOVERY_ABORT", &dir)
        .output()
        .unwrap();
    assert!(!ended.status.success());
    let (_root, notes, recovery) = run(&dir);
    recovery.restore();
    cx.run_until_parked();
    assert_eq!(notes.text(100).as_deref(), Some("written before the end"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The Dock's Quit on a Mac doesn't let the app ask.
#[gpui::test]
fn quitting_without_asking_backs_up_at_once(cx: &mut TestAppContext) {
    let dir = folder("quit");
    cx.update(ripplet::init);
    let (root, notes, _) = run(&dir);
    notes.write(1, "saved");
    notes.write(2, "typed just now");
    notes.saved(1);
    cx.run_until_parked();
    assert!(backups(&dir).is_empty(), "no minute has passed");
    cx.update(|cx| cx.shutdown());
    assert_eq!(backups(&dir), ["typed just now"]);
    drop(root);
}

#[gpui::test]
fn quitting_leaves_nothing_of_what_was_given_up_on(cx: &mut TestAppContext) {
    let dir = folder("quit-given-up");
    cx.update(ripplet::init);
    let (root, (notes, guard)) = Root::new(|| {
        let notes = Notes::new();
        start_in(&dir, notes);
        (notes, guard(notes))
    });
    notes.write(1, "not wanted");
    guard.leave(|cx| cx.shutdown());
    cx.run_until_parked();
    assert!(guard.is_asking());
    guard.discard();
    cx.run_until_parked();
    assert!(backups(&dir).is_empty());
    drop(root);
}
