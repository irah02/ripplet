//! Updates for [Ripplet](https://docs.rs/ripplet) apps, from inside the app:
//! looks for a newer release, says what is new in it, downloads it, and puts
//! it in this one's place.
//!
//! Every release carries an `update.json` that names its version, its files
//! and their SHA-256, signed with a key only you have. Nothing is installed
//! that this file doesn't vouch for, so neither a broken download nor a
//! tampered release page can replace the app.
//!
//! It looks once a day, unless the user turns that off, and sends nothing
//! about them but the app's name and version. **It never downloads without
//! being told to.** Copies it can't replace (built from source, from a
//! package manager, or in a folder it may not write to) get a link to the
//! download page instead.
//!
//! ```no_run
//! use ripplet::prelude::*;
//! use ripplet_update::Updates;
//!
//! fn root() -> Component {
//!     component_with(|_, cx| {
//!         let updater = Updates::new(
//!             "Notes",
//!             env!("CARGO_PKG_VERSION"),
//!             "https://github.com/you/notes/releases",
//!             ripplet_update::key("0000000000000000000000000000000000000000000000000000000000000000"),
//!         )
//!         // .changelog(include_str!("../CHANGELOG.md"))
//!         .start(cx);
//!         updater.register_commands();
//!         move |_, _| {
//!             div()
//!                 .size_full()
//!                 .child(updater.badge()) // in your title bar: "Update to 1.3.0"
//!                 .child(updater.dialogs())
//!         }
//!     })
//! }
//!
//! fn main() {
//!     App::new("Notes").run(root);
//! }
//! ```
//!
//! An app with documents asks about unsaved ones before it restarts; with
//! [`ripplet::unsaved`]:
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # use ripplet::unsaved::{Documents, Guard};
//! # use ripplet_update::Updates;
//! # fn setup(updates: Updates, guard: Guard<impl Documents>, files: Vec<std::path::PathBuf>) -> Updates {
//! updates.on_restart(move |updater, _| {
//!     let files = files.clone(); // the ones to open again
//!     guard.leave(move |cx| updater.restart(&files, cx));
//! })
//! # }
//! ```
//!
//! # What a release needs
//!
//! `release.py`, in this crate's source, does the signing. Copy it to your
//! repository; it needs Python and OpenSSL 3, which GitHub's Ubuntu runners
//! have.
//!
//! 1. `release.py keygen update-key.pem`, once. It prints the public half,
//!    for [`key`]. **Keep the file safe and out of the repository**: whoever
//!    has it can sign updates, and without it your users can't be updated.
//!    Give it to the release workflow as a secret.
//! 2. On each release: `UPDATE_KEY=… release.py sign 1.3.0 dist
//!    linux-x86_64=Notes-x86_64.AppImage windows-x86_64=Notes-windows.zip
//!    macos-aarch64=Notes-macos.zip`, which writes `dist/update.json` with
//!    the notes from `CHANGELOG.md`'s `## 1.3.0` section.
//! 3. Attach `update.json` and the files to the release tagged `v1.3.0`.
//!
//! The Linux file is an AppImage, the Windows one a zip with the program at
//! its top, and the macOS one a zip with the `.app`, made by `ditto -c -k
//! --keepParent`. A system is named by its [`std::env::consts::OS`] and
//! [`ARCH`](std::env::consts::ARCH). The address given to [`Updates::new`]
//! can be any server with GitHub's layout: `…/latest/download/update.json`
//! and `…/download/v1.3.0/<file>`.

#![warn(missing_docs)]
#![forbid(unsafe_code)]

#[cfg(doctest)]
#[doc = include_str!("../../../docs/book/src/updates.md")]
mod book {}
mod demand;
mod download;
mod install;
mod notes;
mod release;

pub use demand::{Files, Need, OnDemand, on_demand};
pub use download::Download;

use std::ffi::OsString;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ripplet::command::CommandResult;
use ripplet::gpui::{App, FontWeight, relative};
use ripplet::persisted;
use ripplet::prelude::*;
use ripplet::ui::button;
use serde_json::{Value, json};

use install::{Install, alone, remove};
use release::{LARGEST_FILE, LARGEST_NEWS, Release, get, get_within, newer, read_release, receive, section};

/// How often to look by itself.
const EVERY: u64 = 24 * 60 * 60;

/// Reads a public key as `release.py keygen` prints it: 64 hexadecimal
/// digits. Panics if it isn't one; in a `const`, that is when it compiles.
pub const fn key(hex: &str) -> [u8; 32] {
    const fn digit(c: u8) -> u8 {
        match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            b'A'..=b'F' => c - b'A' + 10,
            _ => panic!("an update key has only hexadecimal digits"),
        }
    }
    let hex = hex.as_bytes();
    assert!(hex.len() == 64, "an update key has 64 hexadecimal digits");
    let mut key = [0; 32];
    let mut i = 0;
    while i < 32 {
        key[i] = digit(hex[2 * i]) * 16 + digit(hex[2 * i + 1]);
        i += 1;
    }
    key
}

type OnRestart = Rc<dyn Fn(Updater, &mut App)>;

/// What to update, and from where. [`start`](Self::start) it in the app's
/// root component.
#[must_use = "nothing is looked for until `start`"]
pub struct Updates {
    name: String,
    version: String,
    releases: String,
    key: [u8; 32],
    changelog: &'static str,
    automatic: bool,
    offline: bool,
    folder: Option<PathBuf>,
    on_restart: Option<OnRestart>,
}

impl Updates {
    /// `name` as users know the app; the `version` running, such as
    /// `env!("CARGO_PKG_VERSION")`; the address its releases are under, such
    /// as `https://github.com/you/app/releases`; and the [`key`] that signs
    /// them.
    pub fn new(
        name: impl Into<String>,
        version: impl Into<String>,
        releases: impl Into<String>,
        key: [u8; 32],
    ) -> Self {
        Updates {
            name: name.into(),
            version: version.into(),
            releases: releases.into().trim_end_matches('/').to_string(),
            key,
            changelog: "",
            automatic: true,
            offline: false,
            folder: None,
            on_restart: None,
        }
    }

    /// The text of the app's `CHANGELOG.md`, with a `## 1.3.0` section for
    /// each version. The first start of a new version shows its section.
    pub fn changelog(mut self, text: &'static str) -> Self {
        self.changelog = text;
        self
    }

    /// Whether to look, and show what's new, without being asked: true unless
    /// said otherwise. Turn it off when a script or an agent drives the app.
    /// This isn't the user's choice, which is the `help.auto-updates` command.
    pub fn automatic(mut self, on: bool) -> Self {
        self.automatic = on;
        self
    }

    /// Never goes online, and changes no files: `.offline(cfg!(test))`.
    pub fn offline(mut self, on: bool) -> Self {
        self.offline = on;
        self
    }

    /// Where the app keeps files of its own. Copies that share it don't
    /// update at the same time. [`ripplet::app_data_dir`] unless said
    /// otherwise.
    pub fn data_dir(mut self, folder: impl Into<PathBuf>) -> Self {
        self.folder = Some(folder.into());
        self
    }

    /// Runs when the user chooses to restart, instead of restarting right
    /// away: ask about unsaved work, then call [`Updater::restart`].
    pub fn on_restart(mut self, f: impl Fn(Updater, &mut App) + 'static) -> Self {
        self.on_restart = Some(Rc::new(f));
        self
    }

    /// Starts looking for updates, for as long as the running scope lives.
    pub fn start(self, cx: &mut App) -> Updater {
        let updates = Rc::new(self);
        let updater = Updater {
            phase: signal(Phase::Idle),
            open: signal(false),
            news_open: signal(false),
            auto: persisted("update_auto", true),
            looked: persisted("update_looked", 0u64),
            seen: persisted("update_seen", String::new()),
            skipped: persisted("update_skipped", String::new()),
            asked: signal(false),
            stop: signal(Arc::default()),
            restart: signal(None),
            updates: signal(updates.clone()),
        };
        let ran: Signal<String> = persisted("update_ran", String::new());
        let before = ran.get_untracked();
        // Updated since the last start: say what that brought.
        let news = newer(&updates.version, &before) && !updater.news().is_empty();
        updater.news_open.set(news && updates.automatic);
        ran.set(updates.version.clone());

        cx.on_app_quit(move |_| {
            let args = if updater.restart.is_alive() { updater.restart.get_untracked() } else { None };
            // Not before the other handlers have saved what they have to.
            async move {
                if let Some(Err(error)) =
                    args.map(|args| Install::find()?.start(&args).map_err(|e| e.to_string()))
                {
                    eprintln!("couldn't start again after the update: {error}");
                }
            }
        })
        .detach();
        if updates.offline {
            return updater;
        }
        if let (Ok(install), Some(folder)) = (Install::find(), updates.folder()) {
            std::thread::spawn(move || install.tidy(&folder));
        }
        if updates.automatic {
            let looking = spawn_local(async move {
                // Not while the first file is still opening.
                sleep(Duration::from_secs(4)).await;
                loop {
                    if updater.is_due(now())
                        && updater.auto.get_untracked()
                        // Also when one is known: a newer one may be out.
                        && matches!(updater.phase.get_untracked(), Phase::Idle | Phase::Found(_))
                        && !updater.open.get_untracked()
                    {
                        updater.look(false);
                    }
                    sleep(Duration::from_secs(60 * 60)).await;
                }
            });
            on_cleanup(move || drop(looking));
        }
        updater
    }

    fn folder(&self) -> Option<PathBuf> {
        self.folder.clone().or_else(ripplet::app_data_dir)
    }
}

impl std::fmt::Debug for Updates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Updates { name, version, releases, .. } = self;
        f.debug_struct("Updates")
            .field("name", name)
            .field("version", version)
            .field("releases", releases)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Phase {
    Idle,
    Checking,
    /// There is a newer release.
    Found(Arc<Release>),
    /// How much of it is here.
    Downloading(Arc<Release>, f32),
    /// It is in place: the next start is the new version.
    Installed(Arc<Release>),
}

impl Phase {
    fn release(&self) -> Option<&Arc<Release>> {
        match self {
            Phase::Found(r) | Phase::Downloading(r, _) | Phase::Installed(r) => Some(r),
            Phase::Idle | Phase::Checking => None,
        }
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// [`Install::find`] for showing: asked of the disk once, not at every redraw.
fn can_update() -> Result<Install, String> {
    static FOUND: std::sync::OnceLock<Result<Install, String>> = std::sync::OnceLock::new();
    FOUND.get_or_init(Install::find).clone()
}

fn file_size(bytes: u64) -> String {
    match bytes as f64 / 1e6 {
        mb if mb < 1. => format!("{:.0} KB", (mb * 1e3).ceil()),
        mb if mb < 10. => format!("{mb:.1} MB"),
        mb => format!("{mb:.0} MB"),
    }
}

/// A running app's updates; made by [`Updates::start`]. `Copy`.
#[derive(Clone, Copy)]
pub struct Updater {
    phase: Signal<Phase>,
    open: Signal<bool>,
    news_open: Signal<bool>,
    /// Look once a day.
    auto: Signal<bool>,
    /// When it last looked, in Unix seconds.
    looked: Signal<u64>,
    /// The newest release at that time, to offer again after a restart.
    seen: Signal<String>,
    /// The version the user doesn't want to hear about.
    skipped: Signal<String>,
    /// Whether the user waits for what the look under way finds.
    asked: Signal<bool>,
    /// Stops the download under way.
    stop: Signal<Arc<AtomicBool>>,
    /// The arguments to start again with, once the app has quit.
    restart: Signal<Option<Vec<OsString>>>,
    updates: Signal<Rc<Updates>>,
}

impl std::fmt::Debug for Updater {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Updater").finish_non_exhaustive()
    }
}

impl Updater {
    /// The newer version there is, if one was found.
    pub fn available(&self) -> Option<String> {
        self.phase.with(|p| p.release().map(|r| r.version.clone()))
    }

    /// Whether it is in place already, and a restart away.
    pub fn is_installed(&self) -> bool {
        self.phase.with(|p| matches!(p, Phase::Installed(_)))
    }

    /// Whether to look once a day: the user's choice, kept between starts.
    pub fn is_automatic(&self) -> Signal<bool> {
        self.auto
    }

    /// Looks now, as the user asked to, and says so if there is nothing new.
    /// Shows the update instead if one is known.
    pub fn check(&self) {
        match self.phase.get_untracked() {
            Phase::Idle => self.look(true),
            // The daily look is under way: now it has to answer.
            Phase::Checking => self.asked.set(true),
            _ => self.open.set(true),
        }
    }

    /// Shows what this version brought, from its part of the changelog.
    pub fn show_news(&self) {
        self.news_open.set(true);
    }

    /// Quits, and starts the app again with `args`, such as the files that
    /// were open. Whatever is unsaved is lost: ask first, in
    /// [`Updates::on_restart`].
    pub fn restart<A: AsRef<std::ffi::OsStr>>(&self, args: &[A], cx: &mut App) {
        if self.updates().offline {
            return;
        }
        self.restart.set(Some(args.iter().map(|a| a.as_ref().to_os_string()).collect()));
        cx.quit();
    }

    /// A button for the title bar or menu, there only while there is an update.
    pub fn badge(&self) -> Component {
        let updater = *self;
        component(move || {
            move |_, _| {
                let t = use_theme();
                let label = match updater.phase.get() {
                    Phase::Idle | Phase::Checking => return div().into_any_element(),
                    Phase::Found(release) => format!("Update to {}", release.version),
                    Phase::Downloading(_, part) => format!("Updating… {:.0}%", part * 100.),
                    Phase::Installed(_) => "Restart to update".to_string(),
                };
                div()
                    .id("update-badge")
                    .debug_selector(|| "update-badge".into())
                    .focusable()
                    .tab_stop(true)
                    .role(ripplet::gpui::Role::Button)
                    .aria_label(label.clone())
                    .focus_visible(move |s| ripplet::focus::focus_ring(s, &t))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1()
                    .h(px(24.))
                    .px_2()
                    .rounded_full()
                    .bg(t.accent.opacity(0.16))
                    .text_color(t.accent)
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .hover(move |s| s.bg(t.accent.opacity(0.26)))
                    .on_click(move |_, _, _| updater.open.set(true))
                    .child(icon(Icon::Download).size(px(12.)))
                    .child(label)
                    .into_any_element()
            }
        })
    }

    /// The update and What's New dialogs. Mount them once, at the root.
    pub fn dialogs(&self) -> Component {
        let updater = *self;
        component(move || {
            move |_, _| {
                let updates = updater.updates();
                let title = match updater.available() {
                    Some(version) => format!("{} {version}", updates.name),
                    None => "Update".to_string(),
                };
                let news = format!("What's New in {} {}", updates.name, updates.version);
                div().child(modal(updater.open, title, move || updater.body())).child(modal(
                    updater.news_open,
                    news,
                    move || {
                        let close = button("news-close", "Close", Variant::Primary)
                            .on_click(move |_, _, _| updater.news_open.set(false));
                        div()
                            .w(px(500.))
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(notes::notes(updater.news()))
                            .child(div().flex().justify_end().child(close))
                    },
                ))
            }
        })
    }

    /// Registers *Check for Updates…* (`help.check-updates`), *Check for
    /// Updates Automatically* (`help.auto-updates`) and *What's New*
    /// (`help.whats-new`), in the Help category.
    pub fn register_commands(&self) {
        let updater = *self;
        let name = self.updates().name.clone();
        command::register(
            Command::new("help.check-updates", "Check for Updates…")
                .category("Help")
                .description(format!("Look for a newer version of {name}"))
                .run_with(move |_| updater.check_command()),
        );
        let on_off =
            format!("Whether {name} looks for a newer version once a day; it asks before downloading one");
        let said = name.clone();
        command::register(
            Command::new("help.auto-updates", "Check for Updates Automatically")
                .category("Help")
                .description(on_off)
                .param(Param::boolean("on", "On or off (toggles if left out)").optional())
                .run_with(move |args| {
                    let on = args.opt::<bool>("on")?.unwrap_or(!updater.auto.get_untracked());
                    updater.auto.set(on);
                    toast::info(if on {
                        format!("{said} looks for updates once a day")
                    } else {
                        format!("{said} no longer looks for updates by itself")
                    });
                    Ok(json!({ "on": on }))
                }),
        );
        command::register(
            Command::new("help.whats-new", "What's New")
                .category("Help")
                .description(format!("What this version of {name} brought"))
                .run_with(move |_| -> Result<Value, String> {
                    if !command::from_automation() {
                        updater.show_news();
                    }
                    Ok(json!({ "version": updater.updates().version, "notes": updater.news() }))
                }),
        );
    }

    /// Shows that a release is there, as if just found. For an app's tests.
    #[cfg(feature = "test-support")]
    pub fn pretend_found(&self, version: &str, notes: &str) {
        let release = Release { version: version.into(), notes: notes.into(), files: Vec::new() };
        self.found(Ok(Some(release)), false);
    }

    /// Shows that the release found was installed. For an app's tests.
    #[cfg(feature = "test-support")]
    pub fn pretend_installed(&self) {
        let release = self.phase.with_untracked(|p| p.release().cloned());
        self.installed(release.expect("no release was found"), Ok(()));
    }

    fn updates(&self) -> Rc<Updates> {
        self.updates.get_untracked()
    }

    fn news(&self) -> &'static str {
        let updates = self.updates();
        section(updates.changelog, &updates.version).unwrap_or("")
    }

    /// Fetches the newest release, if that is newer than this one, on
    /// whichever thread calls it.
    fn latest(&self) -> impl FnOnce() -> Result<Option<Release>, String> + Send + 'static {
        let updates = self.updates();
        let (name, version, offline) = (updates.name.clone(), updates.version.clone(), updates.offline);
        let (address, key) = (format!("{}/latest/download/update.json", updates.releases), updates.key);
        move || {
            if offline {
                return Err("Updates are off".to_string());
            }
            let bytes = get_within(&address, &agent(&name, &version), Duration::from_secs(60))?
                .with_config()
                .limit(LARGEST_NEWS)
                .read_to_vec()
                .map_err(|e| format!("Couldn't read the update information: {e}"))?;
            let release = read_release(&bytes, &key)?;
            Ok(newer(&release.version, &version).then_some(release))
        }
    }

    /// Whether to look by itself: once a day, or when an update found before
    /// this start is still to be had.
    fn is_due(&self, now: u64) -> bool {
        let seen = self.seen.get_untracked();
        now.abs_diff(self.looked.get_untracked()) >= EVERY
            || (newer(&seen, &self.updates().version) && seen != self.skipped.get_untracked())
    }

    fn look(&self, asked: bool) {
        if !matches!(self.phase.get_untracked(), Phase::Idle | Phase::Found(_)) {
            return;
        }
        let (updater, latest) = (*self, self.latest());
        if self.updates().offline {
            return self.found(latest(), asked);
        }
        let known = self.phase.get_untracked();
        self.asked.set(asked);
        self.phase.set(Phase::Checking);
        let done = channel(move |result: Result<Option<Release>, String>| {
            if updater.phase.is_alive() {
                let failed = result.is_err();
                updater.found(result, updater.asked.get_untracked());
                // Offline for a moment: what was found before is still there.
                if failed {
                    updater.phase.set(known.clone());
                }
            }
        });
        std::thread::spawn(move || done.send(latest()));
    }

    fn found(&self, result: Result<Option<Release>, String>, asked: bool) {
        self.phase.set(Phase::Idle);
        // Offline in the morning shouldn't mean waiting a day: only an answer
        // counts.
        if let Ok(release) = &result {
            self.looked.set(now());
            self.seen.set(release.as_ref().map(|r| r.version.clone()).unwrap_or_default());
        }
        match result {
            Ok(Some(release)) => {
                if asked || self.skipped.get_untracked() != release.version {
                    self.phase.set(Phase::Found(Arc::new(release)));
                    if asked {
                        self.open.set(true);
                    }
                }
            }
            Ok(None) if asked => {
                let updates = self.updates();
                toast::success(format!("{} {} is the newest version", updates.name, updates.version));
            }
            Err(error) if asked => _ = toast::error(error),
            _ => {}
        }
    }

    fn install(&self) {
        let (updater, updates) = (*self, self.updates());
        let Phase::Found(release) = self.phase.get_untracked() else { return };
        let ready = (|| {
            let install = Install::find()?;
            let file = release.file().cloned().ok_or("There is no build for this system")?;
            let folder = updates.folder().ok_or("There is no folder for the app's own files")?;
            Ok::<_, String>((install, file, folder))
        })();
        let (install, file, folder) = match ready {
            Ok(ready) if !updates.offline => ready,
            Ok(_) => return,
            Err(error) => {
                toast::error(error);
                return;
            }
        };
        self.phase.set(Phase::Downloading(release.clone(), 0.));
        let stop = Arc::new(AtomicBool::new(false));
        self.stop.set_always(stop.clone());
        let (of, halted) = (release.clone(), stop.clone());
        let progress = channel(move |done: f32| {
            let going = updater.phase.is_alive() && !halted.load(Ordering::Relaxed);
            if going && matches!(updater.phase.get_untracked(), Phase::Downloading(..)) {
                updater.phase.set(Phase::Downloading(of.clone(), done));
            }
        });
        let address = format!("{}/download/v{}/{}", updates.releases, release.version, file.name);
        let agent = agent(&updates.name, &updates.version);
        let stopped = stop.clone();
        let done = channel(move |result: Result<(), String>| {
            // Stopped by the user, who has moved on; unless it was done by then.
            if updater.phase.is_alive() && (result.is_ok() || !stopped.load(Ordering::Relaxed)) {
                updater.installed(release.clone(), result);
            }
        });
        std::thread::spawn(move || {
            // Its own file: a stopped download may still be waiting for the
            // server, and another copy of the app may be downloading too.
            static COUNT: AtomicU64 = AtomicU64::new(0);
            let count = COUNT.fetch_add(1, Ordering::Relaxed);
            let download = install.beside(&format!("download-{}-{count}", std::process::id()));
            let result = get(&address, &agent).and_then(|body| {
                let mut told = 0.;
                let body = body.into_with_config().limit(LARGEST_FILE).reader();
                receive(body, &download, &file, |part| {
                    if part - told >= 0.01 {
                        told = part;
                        progress.send(part);
                    }
                    !stop.load(Ordering::Relaxed)
                })?;
                let _alone = alone(&folder)?;
                // Cancelled at the very end of the download.
                if stop.load(Ordering::Relaxed) {
                    return Err("Cancelled".to_string());
                }
                install.replace_with(&download)
            });
            if result.is_err() {
                remove(&download);
            }
            done.send(result);
        });
    }

    fn installed(&self, release: Arc<Release>, result: Result<(), String>) {
        match result {
            Ok(()) => self.phase.set(Phase::Installed(release)),
            Err(error) => {
                self.phase.set(Phase::Found(release));
                toast::error(error);
            }
        }
    }

    fn check_command(&self) -> CommandResult {
        if !command::from_automation() {
            self.check();
            return Ok(json!({ "checking": true }));
        }
        let answer =
            std::thread::spawn(self.latest()).join().map_err(|_| "The check failed unexpectedly")??;
        Ok(json!({
            "version": self.updates().version,
            "newer": answer.as_ref().map(|r| r.version.clone()),
            "notes": answer.map(|r| r.notes),
            "can_install": Install::find().is_ok(),
        }))
    }

    fn body(&self) -> AnyElement {
        let (updater, updates, t) = (*self, self.updates(), use_theme());
        let phase = self.phase.get();
        let Some(release) = phase.release().cloned() else {
            return div().w(px(500.)).child(format!("{} is up to date.", updates.name)).into_any_element();
        };
        let muted = |text: String| div().text_size(t.scaled(12.)).text_color(t.muted).child(text);
        // The first in the tree has the focus, and Enter: that is what the
        // dialog is for. It is on the right, so the row runs backwards.
        let buttons = div().flex().flex_row_reverse().gap_2();
        let later = |label: &'static str| {
            button("update-later", label, Variant::Ghost).on_click(move |_, _, _| updater.open.set(false))
        };
        let (status, buttons) = match &phase {
            Phase::Downloading(_, part) => (
                div()
                    .h(px(8.))
                    .w_full()
                    .rounded_full()
                    .bg(t.border)
                    .overflow_hidden()
                    .child(div().h_full().w(relative(part.clamp(0., 1.))).bg(t.accent)),
                buttons.child(later("Keep Working")).child(
                    button("update-stop", "Cancel", Variant::Ghost).on_click(move |_, _, _| {
                        updater.stop.with_untracked(|s| s.store(true, Ordering::Relaxed));
                        // At once, even if the server has gone quiet.
                        if let Phase::Downloading(release, _) = updater.phase.get_untracked() {
                            updater.phase.set(Phase::Found(release));
                        }
                    }),
                ),
            ),
            Phase::Installed(_) => (
                muted("Installed. The new version runs from the next start on.".into()),
                buttons
                    .child(button("update-restart", "Restart Now", Variant::Primary).on_click(
                        move |_, _, cx| {
                            updater.open.set(false);
                            match &updater.updates().on_restart {
                                Some(restart) => restart(updater, cx),
                                None => updater.restart::<OsString>(&[], cx),
                            }
                        },
                    ))
                    .child(later("Later")),
            ),
            _ => {
                let skip = {
                    let version = release.version.clone();
                    button("update-skip", "Skip This Version", Variant::Ghost).on_click(move |_, _, _| {
                        updater.skipped.set(version.clone());
                        updater.open.set(false);
                        updater.phase.set(Phase::Idle);
                    })
                };
                match (can_update(), release.file()) {
                    (Ok(_), Some(file)) => (
                        muted(format!(
                            "You have {}. The download is {}.",
                            updates.version,
                            file_size(file.size)
                        )),
                        buttons
                            .child(
                                button("update-install", "Update", Variant::Primary)
                                    .on_click(move |_, _, _| updater.install()),
                            )
                            .child(later("Later"))
                            .child(skip),
                    ),
                    (found, _) => {
                        let why = found.err().unwrap_or("There is no build for this system".into());
                        let page = format!("{}/latest", updates.releases);
                        let offline = updates.offline;
                        let open = button("update-page", "Open Download Page", Variant::Primary);
                        (
                            muted(format!("{why}, so it can't update by itself.")),
                            buttons
                                .child(open.on_click(move |_, _, cx| {
                                    if !offline {
                                        cx.open_url(&page);
                                    }
                                }))
                                .child(later("Later"))
                                .child(skip),
                        )
                    }
                }
            }
        };
        div()
            .w(px(500.))
            .flex()
            .flex_col()
            .gap_3()
            .child(div().font_weight(FontWeight::MEDIUM).child("What's new"))
            .child(notes::notes(&release.notes))
            .child(status)
            .child(buttons)
            .into_any_element()
    }
}

/// How the app names itself to the server.
fn agent(name: &str, version: &str) -> String {
    let odd = |c: char| !(c.is_ascii_alphanumeric() || "-_.".contains(c));
    format!("{}/{}", name.replace(odd, "-"), version.replace(odd, "-"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_seen_before_a_restart_is_looked_up_again() {
        let (_root, updater) = ripplet::reactive::Root::new(|| Updater {
            phase: signal(Phase::Idle),
            open: signal(false),
            news_open: signal(false),
            auto: signal(true),
            looked: signal(0),
            seen: signal(String::new()),
            skipped: signal(String::new()),
            asked: signal(false),
            stop: signal(Arc::default()),
            restart: signal(None),
            updates: signal(Rc::new(Updates::new("Notes", "1.0.0", "https://example.com", [0; 32]))),
        });
        let soon = now() + 60;
        assert!(updater.is_due(soon), "never looked");
        updater.found(Ok(None), false);
        assert!(!updater.is_due(soon) && updater.is_due(soon + EVERY));
        let release = Release { version: "1.1.0".into(), notes: String::new(), files: Vec::new() };
        updater.found(Ok(Some(release)), false);
        assert!(updater.is_due(soon), "the app may have been closed before the user saw it");
        updater.skipped.set("1.1.0".into());
        assert!(!updater.is_due(soon), "not one the user skipped");
        updater.skipped.set(String::new());
        updater.seen.set("1.0.0".into());
        assert!(!updater.is_due(soon), "it is this one now");
    }
}
