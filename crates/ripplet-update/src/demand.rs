//! Files an app fetches when they are first needed; see [`on_demand`].

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use ripplet::prelude::*;
use ripplet::{JobError, gpui};

use crate::Download;

/// Files that belong together, and where each one goes.
#[derive(Clone, Debug)]
pub struct Files {
    agent: String,
    files: Vec<(Download, PathBuf)>,
    from: Option<PathBuf>,
}

impl Files {
    /// None yet. `agent` is what the servers are told about who asks: the
    /// app's name and version, as `"Notes/1.4"`.
    pub fn new(agent: impl Into<String>) -> Self {
        Files { agent: agent.into(), files: Vec::new(), from: None }
    }

    /// Adds one that is kept at `to`.
    pub fn file(mut self, file: Download, to: impl Into<PathBuf>) -> Self {
        self.files.push((file, to.into()));
        self
    }

    /// Takes them, by the names they are kept under, from a folder instead of
    /// the internet: for the app's own tests, or a disk without one. They have
    /// to be right all the same.
    pub fn from_folder(mut self, folder: impl Into<PathBuf>) -> Self {
        self.from = Some(folder.into());
        self
    }

    /// The ones that aren't there yet. A file gets its name only when it is
    /// whole, so only its size is looked at.
    pub fn missing(&self) -> Files {
        let there = |(file, to): &&(Download, PathBuf)| {
            !std::fs::metadata(to).is_ok_and(|m| m.is_file() && m.len() == file.size)
        };
        Files { files: self.files.iter().filter(there).cloned().collect(), ..self.clone() }
    }

    /// Whether all of them are there.
    pub fn are_here(&self) -> bool {
        self.missing().files.is_empty()
    }

    /// Their size together, in bytes.
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|(file, _)| file.size).sum()
    }

    /// Fetches those that are missing, one after the other. Blocks, so call it
    /// in a [`task`] or [`job`].
    pub fn fetch(&self, ctx: &TaskCtx) -> Result<(), String> {
        let missing = self.missing();
        let all = missing.bytes().max(1) as f32;
        let mut before = 0;
        for (file, to) in &missing.files {
            let progress = |done: f32| {
                ctx.progress((before as f32 + done * file.size as f32) / all);
                !ctx.cancelled()
            };
            match &self.from {
                Some(folder) => file.take(&folder.join(to.file_name().unwrap_or_default()), to, progress)?,
                None => file.fetch(&self.agent, to, progress)?,
            }
            before += file.size;
        }
        Ok(())
    }
}

impl Download {
    /// As [`fetch`](Self::fetch), from a file.
    fn take(&self, from: &Path, to: &Path, progress: impl FnMut(f32) -> bool) -> Result<(), String> {
        let file = std::fs::File::open(from).map_err(|e| format!("Couldn't read {}: {e}", from.display()))?;
        self.keep(to, |part| crate::release::copy(file, part, self.size, &self.sha256, progress))
    }
}

/// What is asked before files are fetched, for [`OnDemand::need`].
pub struct Need {
    id: SharedString,
    title: SharedString,
    why: Vec<SharedString>,
    label: SharedString,
    files: Files,
    declined: Option<Box<dyn FnOnce()>>,
}

impl Need {
    /// `id` names the dialog's buttons, `id-yes` and `id-no`. `title` is what
    /// the user wanted to do, and `why` says what the files are for. The
    /// dialog adds how large the download is.
    pub fn new(
        id: impl Into<SharedString>,
        title: impl Into<SharedString>,
        why: impl Into<SharedString>,
        files: Files,
    ) -> Self {
        Need {
            id: id.into(),
            title: title.into(),
            why: vec![why.into()],
            label: "Downloading".into(),
            files,
            declined: None,
        }
    }

    /// Another paragraph, in a quieter colour: that it works offline then, say.
    pub fn more(mut self, text: impl Into<SharedString>) -> Self {
        self.why.push(text.into());
        self
    }

    /// The title while they are being fetched: `"Downloading the voice"`.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }

    /// Runs if the user doesn't want them now, however they say so.
    pub fn declined(mut self, f: impl FnOnce() + 'static) -> Self {
        self.declined = Some(Box::new(f));
        self
    }
}

type Wanted = (Need, Box<dyn FnOnce()>);

/// Asks for files when they are first needed; made by [`on_demand`]. It can be
/// copied into closures.
#[derive(Clone, Copy)]
pub struct OnDemand {
    job: Job,
    open: Signal<bool>,
    wanted: Signal<Rc<RefCell<Option<Wanted>>>>,
}

/// For parts of an app that are too large to ship with it, such as a voice or
/// a language: fetches them when they are first needed. It asks, downloads in
/// `job`'s window with progress and Cancel, and then goes on with what the
/// user wanted to do.
///
/// ```no_run
/// use ripplet::prelude::*;
/// use ripplet_update::{Download, Files, Need, on_demand};
///
/// # fn speak() {}
/// fn reader(folder: std::path::PathBuf) -> Component {
///     component(move || {
///         let job = job();
///         let parts = on_demand(job);
///         let voice = move || {
///             Files::new("Notes/1.4").file(
///                 Download::new(
///                     "https://example.com/voice-1.bin",
///                     522_240,
///                     "f69d836209b78eb8c66e75e3cda491e26ea838a3674257e9d4e5703cbaf55c8b",
///                 ),
///                 folder.join("voice-1.bin"),
///             )
///         };
///         let read = move || {
///             // At once if the voice is here, else after the download.
///             parts.need(Need::new("voice", "Read Aloud", "Notes can read to you.", voice()), speak);
///         };
///         move |_, _| {
///             let read = read.clone();
///             div()
///                 .child(ui::button("read", "Read", Variant::Primary).on_click(move |_, _, _| read()))
///                 .child(parts.dialog())
///                 .child(job.dialog())
///         }
///     })
/// }
/// # fn main() {}
/// ```
pub fn on_demand(job: Job) -> OnDemand {
    let this = OnDemand { job, open: signal(false), wanted: signal(Rc::default()) };
    // Closed in any way but by downloading.
    effect(move || {
        if !this.open.get()
            && let Some((Need { declined: Some(declined), .. }, _)) = this.take()
        {
            untrack(declined);
        }
    });
    this
}

impl OnDemand {
    /// Runs `then` once `need`'s files are there: at once if they are, else
    /// the user is asked and they are fetched first. If they don't want them,
    /// or it fails, `then` isn't run; they are told why.
    pub fn need(&self, need: Need, then: impl FnOnce() + 'static) {
        if need.files.are_here() {
            return then();
        }
        // One that was still being asked for is declined by this.
        if let Some((Need { declined: Some(declined), .. }, _)) = self.take() {
            declined();
        }
        // A new one, not another content: the dialog may be open already and
        // has to show the new question.
        batch(|| {
            self.wanted.set_always(Rc::new(RefCell::new(Some((need, Box::new(then))))));
            self.open.set(true);
        });
    }

    /// As [`need`](Self::need), for when they have asked for it already.
    pub fn get(&self, need: Need, then: impl FnOnce() + 'static) {
        let Need { files, label, .. } = need;
        if files.are_here() {
            return then();
        }
        let started = self.job.run(
            label,
            move |ctx| files.fetch(ctx),
            move |result| match result {
                Ok(()) => then(),
                Err(JobError::Cancelled) => drop(toast::info("Cancelled")),
                Err(why) => drop(toast::error(why.to_string())),
            },
        );
        if !started {
            toast::error("Something else is still running: try again when it is done");
        }
    }

    /// Whether the user is being asked.
    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    fn take(&self) -> Option<Wanted> {
        self.wanted.get_untracked().borrow_mut().take()
    }

    /// The question. Put it in your component's render, together with the
    /// job's [`dialog`](Job::dialog).
    #[track_caller]
    pub fn dialog(&self) -> Component {
        let this = *self;
        self.open.get();
        let wanted = self.wanted.get();
        let title = wanted.borrow().as_ref().map(|(need, _)| need.title.clone()).unwrap_or_default();
        modal(self.open, title, move || this.body())
    }

    fn body(self) -> impl IntoElement {
        let t = use_theme();
        let wanted = self.wanted.get();
        let wanted = wanted.borrow();
        let Some((need, _)) = wanted.as_ref() else { return div() };
        let size = need.files.missing().bytes().div_ceil(1_000_000);
        let why = need.why.iter().enumerate().map(|(i, text)| {
            let text = if i == 0 {
                format!("{text} That has to be downloaded once: {size} MB.").into()
            } else {
                text.clone()
            };
            // With an id each: a screen reader hears only one of several that share one.
            div()
                .text_size(t.scaled(13.))
                .when(i > 0, |d| d.text_color(t.muted))
                .child(gpui::text!(id = ("why", i), text))
        });
        div().w(px(440.)).max_w_full().flex().flex_col().gap_3().children(why).child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    ui::button(SharedString::from(format!("{}-no", need.id)), "Not Now", Variant::Ghost)
                        .on_click(move |_, _, _| self.open.set(false)),
                )
                .child(
                    ui::button(SharedString::from(format!("{}-yes", need.id)), "Download", Variant::Primary)
                        .on_click(move |_, _, _| {
                            let wanted = self.take();
                            self.open.set(false);
                            if let Some((need, then)) = wanted {
                                self.get(need, then);
                            }
                        }),
                ),
        )
    }
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use std::cell::Cell;

    use ripplet::testing::{click, exists, mount_app, settle};

    use super::*;
    use crate::install::{remove, tests::folder};

    /// SHA-256 of "hello".
    const HELLO: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

    #[gpui::test]
    fn files_are_asked_for_fetched_and_then_used(cx: &mut gpui::TestAppContext) {
        let dir = folder("demand");
        let (from, to) = (dir.join("from"), dir.join("to"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("a.bin"), "hello").unwrap();
        std::fs::write(from.join("b.bin"), "wrong").unwrap();
        let files = {
            let file = |name: &str| Download::new(format!("https://example.com/{name}"), 5, HELLO);
            Files::new("Test/1")
                .file(file("a"), to.join("a.bin"))
                .file(file("b"), to.join("b.bin"))
                .from_folder(&from)
        };
        let slot: Rc<Cell<Option<OnDemand>>> = Rc::default();
        let give = slot.clone();
        let cx = mount_app(cx, move || {
            component(move || {
                let job = job();
                let parts = on_demand(job);
                give.set(Some(parts));
                move |_, _| div().size_full().child(parts.dialog()).child(job.dialog())
            })
        });
        let parts = slot.get().unwrap();
        let (used, declined) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let count = |n: &Rc<Cell<i32>>| {
            let n = n.clone();
            move || n.set(n.get() + 1)
        };
        let ask = || {
            let need = Need::new("voice", "Read Aloud", "It reads to you.", files.clone()).more("Offline.");
            parts.need(need.declined(count(&declined)), count(&used));
        };

        ask();
        assert!(exists(cx, "voice-yes") && parts.is_open());
        // A screen reader is told all of it.
        let heard = ripplet::testing::screen_reader(cx);
        assert!(heard.iter().any(|s| s.value.starts_with("It reads to you.")), "{heard:#?}");
        assert!(heard.iter().any(|s| s.value == "Offline."), "{heard:#?}");
        click(cx, "voice-no");
        assert!(!exists(cx, "voice-yes"));
        ask();
        settle(cx);
        cx.simulate_keystrokes("escape");
        assert_eq!((used.get(), declined.get()), (0, 2));

        // One of them is damaged: the other is kept, and nothing goes on.
        ask();
        settle(cx);
        click(cx, "voice-yes");
        settle(cx);
        assert_eq!((used.get(), declined.get()), (0, 2));
        assert!(to.join("a.bin").exists() && !to.join("b.bin").exists());
        assert!(toast::current().iter().any(|t| t.message.contains("damaged")), "{:?}", toast::current());
        assert_eq!((files.bytes(), files.missing().bytes()), (10, 5));

        std::fs::write(from.join("b.bin"), "hello").unwrap();
        ask();
        settle(cx);
        click(cx, "voice-yes");
        settle(cx);
        assert_eq!((used.get(), declined.get(), files.are_here()), (1, 2, true));
        assert!(!exists(cx, "modal"));

        // A second question takes the place of the first.
        std::fs::remove_file(to.join("a.bin")).unwrap();
        ask();
        settle(cx);
        let need = Need::new("listen", "Listen", "It speaks another language.", files.clone());
        parts.need(need, count(&used));
        settle(cx);
        assert!(cx.debug_bounds("listen-yes").is_some(), "the new question is shown");
        assert_eq!((used.get(), declined.get()), (1, 3));
        let heard = ripplet::testing::screen_reader(cx);
        assert!(heard.iter().any(|s| s.value.starts_with("It speaks another language.")), "{heard:#?}");
        assert!(!heard.iter().any(|s| s.value.starts_with("It reads to you.")), "{heard:#?}");
        click(cx, "listen-yes");
        settle(cx);
        assert_eq!((used.get(), declined.get()), (2, 3));

        // From now on without a question.
        ask();
        assert_eq!(used.get(), 3);
        assert!(!exists(cx, "voice-yes"));
        remove(&dir);
    }
}
