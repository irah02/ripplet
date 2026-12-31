# Unsaved work and crashes

An app with documents has two ways to lose them: something closes before they
are saved, or the app crashes. Tell Ripplet once what your documents are, and
it handles both.

```rust,no_run
# use ripplet::prelude::*;
use ripplet::gpui::Task;
use ripplet::unsaved::{Documents, Saved};

#[derive(Clone, Copy)]
struct Notes {
    text: SignalMap<u32, String>,
    changed: SignalMap<u32, bool>,
}

impl Documents for Notes {
    type Id = u32;
    fn open(&self) -> Vec<u32> { self.text.keys() }
    fn name(&self, id: &u32) -> String { format!("Note {id}") }
    fn is_unsaved(&self, id: &u32) -> bool { self.changed.get(id).unwrap_or(false) }
    fn save(&self, id: &u32) -> Task<Saved> {
        let written = std::fs::write(format!("{id}.txt"), self.text.get(id).unwrap_or_default());
        Task::ready(match written {
            Ok(()) => {
                self.changed.insert(*id, false);
                Saved::Yes
            }
            Err(e) => Saved::Failed(e.to_string()),
        })
    }
    fn close(&self, id: &u32) {
        self.text.remove(id);
    }
}
# fn main() {}
```

`save` returns a task, so it may ask where to save, or write in the
background. Answer `Saved::Cancelled` when the user closes the file dialog.

## Asking first: `unsaved::guard`

```rust,no_run
# use ripplet::prelude::*;
# use ripplet::unsaved::{self, Documents};
# fn app(notes: impl Documents<Id = u32> + Copy) -> Component {
component_with(move |window, cx| {
    let guard = unsaved::guard(notes);
    guard.watch(window, cx); // closing the window asks first
    command::register(Command::new("app.quit", "Quit").run(move || guard.quit()));
    command::register(Command::new("note.close", "Close note").run(move || guard.close(1)));
    move |_, _| div().size_full().child(guard.dialog())
})
# }
```

Close documents and quit through the guard. It asks "Save, Don't save,
Cancel" about each document with changes, and only then goes on:

* A failed or cancelled save keeps the question open.
* When quitting, "Don't save" is final only once every document is dealt with:
  a Cancel at the third one loses nothing of the first two.
* `finish_typing` lets a document take in a text field that is still being
  edited, and `busy` makes the guard wait for files being written.
* `guard.leave(f)` asks the same way and then runs `f`: to restart after an
  update, for example.

## After a crash: `recovery`

This brings the user's work back. To find out why the app crashed, there is
the [flight recorder](testing.md#replaying-what-a-running-app-did).

`Recoverable` adds how to turn a document into bytes and back:

```rust,no_run
# use ripplet::prelude::*;
# use ripplet::gpui::Task;
# use ripplet::unsaved::{Documents, Saved};
use ripplet::recovery::{self, Backup, Recoverable, Snapshot};
# #[derive(Clone, Copy)]
# struct Notes { text: SignalMap<u32, String>, changed: SignalMap<u32, bool> }
# impl Documents for Notes {
#     type Id = u32;
#     fn open(&self) -> Vec<u32> { self.text.keys() }
#     fn name(&self, id: &u32) -> String { format!("Note {id}") }
#     fn is_unsaved(&self, id: &u32) -> bool { self.changed.get(id).unwrap_or(false) }
#     fn save(&self, _: &u32) -> Task<Saved> { Task::ready(Saved::Yes) }
#     fn close(&self, id: &u32) { self.text.remove(id); }
# }

impl Recoverable for Notes {
    fn snapshot(&self, id: &u32) -> Task<Option<Snapshot>> {
        let text = self.text.get(id).unwrap_or_default();
        Task::ready(Some(Snapshot::new(text.into_bytes()).note(format!("{id}.txt"))))
    }
    fn restore(&self, backup: Backup) -> Task<Result<u32, String>> {
        let id = self.text.len() as u32 + 1;
        self.text.insert(id, String::from_utf8_lossy(&backup.bytes).into_owned());
        self.changed.insert(id, true); // it still has to be saved
        Task::ready(Ok(id))
    }
}

# fn app(notes: Notes) -> Component {
component(move || {
    let recovery = recovery::start(notes);
    move |_, _| div().size_full().child(recovery.dialog())
})
# }
# fn main() {}
```

Documents with changes are backed up every minute (`recovery.every(…)` sets
another time), and what hasn't changed isn't written again. If the app ends
without saving them, the next start offers to restore them.

* A backup is deleted as soon as its document is saved or closed, or given up
  on in the guard's question.
* The app makes one more backup as it quits. macOS doesn't let an app ask when it
  is quit from the Dock or by logging out, and Ctrl+C or a shutdown doesn't wait
  for an answer either: what was unsaved is offered at the next start.
* Several copies of the app can run at once: each keeps its own backups, and a
  new one is only offered those of copies that are gone.
* A restored document is backed up again before its old backup is deleted, so
  another crash right after loses nothing.
* Backups are files in the `recovery` folder of the app's data folder, on Linux
  and macOS readable by the user alone. If a document is encrypted, encrypt its
  snapshot too.
