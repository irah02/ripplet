# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/). What 3.x promises, and how GPUI upgrades are versioned, is in
the book's *Stability and versioning* chapter.

## Unreleased

### Added

- **Shortcuts people can change.** `keymap::editor()` is a ready-made page to find, record, remove and reset the keys of
  every `Command`, and `keymap::remember()` keeps the changes. Menus, the palette and the keyboard follow at once.
- **Stories.** `story::gallery` shows examples of your components in any theme and size, and `testing::check_stories`
  goes through them in a test: what doesn't fit, has no name for a screen reader, or traps the keyboard.
  `cargo run -p ripplet --example stories` shows Ripplet's own.
- **Readable colours.** `Theme::with_accent` takes any colour a user picks and keeps the text on it readable.
  `Theme::contrast_problems`, `Theme::with_readable_colors`, `ui::contrast` and `ui::readable` check and mend the rest.
- **Other languages.** `i18n`: `tr`, `tr_with`, plurals with `tr_count`, numbers, the system's language, and rows that
  run from the right for languages written that way. Ripplet's own texts can be translated too.
- Saved state has a backup, which is used when the file can't be read. `persist::migrate` brings values of older
  versions up to date, and `persist::save_profile` and `use_profile` keep several sets of settings.

### Changed

- Muted text in the light theme is a little darker, and the studio theme's accent and error colours are a little
  stronger. They were too faint by the web's accessibility rules.

### Fixed

- `ripplet-update`: an AppImage that restarts after an update no longer leaves the old version's helper process
  running until the new one quits.

## [3.0.1] - 2027-01-01

### Fixed

- A `DataGrid` cell stays in editing when rows come, go or are sorted around it, and its field and the cell cursor stay
  with the row. Before, such a change saved what was typed so far and ended the edit.
- Scrolling away from a grid's first row while it was edited left the keyboard with a field nobody could see: no key
  did anything any more. Editing a cell that is out of sight scrolls to it.
- A grid edit whose row was removed meanwhile is dropped, instead of going to another row with the same text.
- A `feed` keeps the place being read when several items change at once. An edited message and a new one in the same
  update could throw the view back to the edited one.
- `Feed::scroll_to_key`, `reveal_key` and `scroll_to_end` draw the list again. Called from a button or a task, nothing
  was seen to move until something else changed.
- In a `tree_view`, the arrow keys go on from a collapsed folder that hides the selected item, not from the top.
- A `Viewport` keeps some of its content in sight when the content or the view gets smaller.
- A `timeline` says 1.97 seconds as 0:02.0, not 0:01.10.
- A saved `DockLayout` that names a panel twice, or has empty groups, is shown without them. It panicked in debug builds.

## [3.0.0] - 2026-12-31

### Added

- `menu` opens and closes by itself when its trigger is clicked, or by Enter and Space on a focused one. Forgetting the
  click handler left a menu that never opened. Triggers that toggle `open` themselves work as before.
- `job()` is a task with a window of its own: what is being done, how far it is, and Cancel. One closure works in the
  background, another gets the result.
- `ctx.commit()` in a task: from then on it can't be cancelled. Call it before writing the result, so that nobody is
  told "Cancelled" about a file that is there. `TaskCtx::default()` runs the same work without a task.
- `ripplet_update::on_demand` fetches a voice, a language or a model when it is first needed: it asks, downloads with
  progress and Cancel, checks the files, and goes on with what the user wanted.
- `close_when(open, gone)` closes a dialog together with what it is about, such as a document.
- `testing::check_layout` gives the window several sizes and says what doesn't fit, and what has no name for screen
  readers.
- In a debug build, a warning when two components side by side have the same key and so share one state.
- `spawn_for(signal, future)` runs a future only for as long as the signal, memo or scope lives. A file picker or
  download that is still open when its document closes no longer panics on the document's signals.
- `ripplet_update::Download` fetches a file you know the size and SHA-256 of, with progress and cancelling. It
  appears in its place only when it is whole and right.
- `on_exit(f)` runs `f` once when a component's window closes or the app quits, whichever comes first, while its
  signals can still be read. Saving in GPUI's `on_app_quit` panicked when the window manager closed the last window,
  as its signals were gone by then.
- For screen readers: `announce("12 results")` says something, `labelled("Author", control)` names a control by
  the label beside it, and text fields, `select`, sliders and number fields take `.aria_label("…")`.
  `testing::screen_reader(cx)` returns what a screen reader is told, to check that everything has a name.
- `App::on_open_files(f)` hears about files opened from Finder on a Mac, also the one the app is started with. They
  never come as arguments there, so an app that opens files needs it.
- `App::version("…")`, which programs that drive the app over MCP are told. They were told Ripplet's version.
- On a Mac, `app_menus_once` starts the menu bar with the menu every app has there, with Hide and Quit; the first of
  your menus was shown in its place. `AppMenu::application(..)` makes your own. Items show their shortcuts:
  `command::menu_item` has them, others get them with `MenuItem::keys("mod-n")`.
- `menu_bar` by keyboard: F10 opens it, Left and Right go from menu to menu. `menu_bar_keys` does it for a bar you draw
  yourself.
- Text fields: a third click selects the line, and a drag after a double or triple click goes on by words or lines, also
  outside the field. Page Up and Page Down, Ctrl+Shift+Home and End, Shift+Backspace, and Ctrl+Insert, Shift+Insert and
  Shift+Delete work. On Linux, the middle button pastes what was selected last.
- `shortcut_while_typing` binds a plain key also while a text field has the keyboard: Up and Down for a list of
  suggestions under it, say.
- `program("xdg-open")` starts another program without the graphics settings that Ripplet makes for its own process.
- Icons `Volume2`, `SkipBack` and `SkipForward`.
- `timeline` by keyboard: Up and Down select a clip, Alt with an arrow moves it, `[` and `]` trim it to the playhead.

### Changed

- **Using a signal, memo or scope on another thread no longer compiles.** Before, it panicked while the app ran.
  Send the value to the other thread instead, and set the signal back on the UI thread (`channel` and `listen`
  do that). Code that never did this needs no change.
- `select` returns a `Select`, which can be named, instead of a `Component`. Used as a child, nothing changes;
  `.into_component()` gives the component where one is needed.
- **Shortcuts and commands act in the window they are used in.** With two windows open, a shortcut ran in the one
  opened last. One registered outside every window still works in all of them, and so does a command with the new
  `Command::in_every_window()`: give it to Quit, say.
- `open_window` returns an `OpeningWindow`: await it for the window's handle, or for why it couldn't be opened. Ignore
  it, and the user is told of an error in a toast, as before.
- `MenuItem::with_app`, `Notification::on_click` and `Notification::action` give the window as an `Option`. It is `None`
  when the app has no window open, as on a Mac after closing the last one; before, nothing happened then.
- `AsyncState`, `TaskStatus`, `Prop`, `unsaved::Saved` and `recovery::Backup` are `#[non_exhaustive]`, so that they can
  grow without breaking apps: a `match` on them needs a `_ =>` arm.

- A toast is shown in the window the user is in, not in all of them.
- The variants of `reactive::TraceEvent` are `#[non_exhaustive]`: patterns on their fields need a `..`.
- `#[inspect(min, max, step, suffix)]` on a nested field is an error. It did nothing.
- A `slider` of ripplet-gpui-component without a `step` moves by a hundredth of its range. It moved by whole numbers, so
  one from 0 to 1 had two places.

### Renamed

These names were easy to take for something else. The old ones work for all of 3.x, with a warning that names the new
one.

| Before | Now | Why |
| --- | --- | --- |
| `#[derive(Store)]` | `#[derive(FieldStore)]` | `store()` makes another kind of store |
| `for_each` / `ForEach` | `keyed` / `Keyed` | it isn't the iterator's method |
| `set_app_menus` | `app_menus_once` | `app_menus` follows signals, this doesn't |
| `share_space` / `SharedSpace` / `SharedPane` | `fit_panes` / `PaneSpace` / `FitPane` | nothing is shared but the width |

### Removed

- `Signal::set_if_changed`, deprecated since 2.0: `set` does the same.

### Fixed

- The tabs of a `tab_bar` have names for screen readers.
- A dialog that closed while a colour's hex field or a number field in it had the focus crashed the app.
- `modal` and `wide_modal`: a dialog taller or wider than its window is scrolled. Its buttons were out of reach.
- `command::commands` and the palette list the command of the window the user is in when two windows have one with the same id, as `command::run` always took it.
- `app_menus` runs what the last build gave, also when the menus look the same as before, and shows a changed shortcut.
- On a Mac, a second app on one thread, as in tests, has its menu shortcuts as well.
- A point added at the very edge of `curves` stays between the two ends.
- `selectable_text` is as wide as its text, not as wide as it could be.
- A long toast wraps inside its box. It ran out of the window on one line.
- Text replaced while someone selects in it with the mouse could end the app, if it had letters such as "é".
- ↑ and ↓ work in a `number_field`, with Shift for ten times as much. They only moved the cursor before.
- An edit in a `DataGrid` stays with its row when rows are added or removed meanwhile. It could change another record.
- `ListHandle::remeasure` keeps the list where it is; it went to the top.
- A message in a feed that grows while it is read keeps its place, and `on_reach_start` may scroll the feed.
- The arrow keys go on from tab to tab in a `dock`, and Delete closes one if the dock is `closable`.
- `curves` and `gradient_editor` can be used from the keyboard, as can sorting and column widths in a `DataGrid`, which
  also scrolls sideways to the chosen cell.
- `selectable_text` leaves undo, Enter and the app's single-key shortcuts to the app.
- `number_field`, `color_picker` and `curves` follow a changed range, step, label, size or colour.
- A colour typed as `#123456` is one step to undo, and doesn't become `#112233` on the way.
- Pressing an empty curve no longer makes it flat.
- A line break in the value of a `text_input` is shown as a space. It hid the text and the cursor.
- A double click on the right half of a word's last letter selects the word.
- An open `select` closes when Tab leaves it.
- Screen readers are told of the error under a `field`, the rows of a `tree`, and the cells and headings of a grid.
- Clearing a form's values and calling `reset` in one `batch` no longer shows the errors.
- In the dialogs about unsaved and recovered work, pressing Enter at once chose "Don't save" and "Delete them", as
  those buttons had the keyboard. It is now "Save" and "Restore".
- A `context_menu` kept the items of its first render: after a tab was closed, "Close" on another could close the wrong
  one. It now uses those of the latest render.
- A component's cleanups can read signals made in the closure given to `App::run` when its window closes.
- A command chosen in the palette keeps the focus it takes: "Find" can be typed into at once.
- An open menu gets the arrow keys and Enter with the focus in a text field. Enter typed a line break before.
- State saved with `persisted` is kept when its component ends inside a `batch` or an event handler.
- Another component under the same `.key()` replaces the one before. The first one used to stay on screen.
- An effect that holds a row of a `SignalMap` no longer panics when the row is removed inside a `batch`.
- **Breaking:** `resource` needs a source that is `Clone + PartialEq`, and fetches again only when its value differs.
- If the first window can't be opened, the app says why and ends. It went on running unseen before.
- A window closed right after it was moved or resized reopens as it was left.
- Of nested `context_menu`s, only the innermost opens.
- A `split` pane larger than its window can be made smaller again.
- The names in the in-window menu bar can be reached with Tab, and have a role and name for screen readers. So do the
  close buttons of `tab_bar` and `dock`; Delete closes the current tab of a `tab_bar`.
- Restoring backups no longer panics when the window that asked is closed meanwhile.
- A file dialog that can't open says so in a toast. It looked like a cancel before.
- `--run … --then-quit` ends with exit code 1 when a command failed.
- An app with automation no longer panics at start when it is given a file whose name isn't valid Unicode.
- Ctrl+C in the terminal, SIGTERM and a closing terminal quit the app properly on Linux and macOS: `on_exit` runs and
  `persisted` state is saved. They ended it at once before.
- `recovery` makes a last backup as the app quits. On a Mac, an app that is quit from the Dock or by logging out can't
  ask about unsaved work, and up to a minute of it was lost.
- A memo that panics after a change shows the `error_boundary` around the component that reads it. The panic came out
  of the line that wrote the signal, past every boundary.
- Writing to a `SignalMap` that is gone does nothing, like writing to a signal that is gone. It panicked.
- A component whose props change is drawn once, not twice.
- Writing a signal inside the `with` of a memo that reads it says so. It panicked with only "already borrowed".
- Home and End in a wrapped text field go to the ends of the row, not of the paragraph.
- When the app changes the text of a field, to capitals say, the cursor stays where it was. It went to the end.
- `image` shows photos the way up they were taken, and pictures longer than 8192 pixels, which stayed empty.
- Two windows with a `drag_area` of the same name no longer both follow a drag.
- A `Viewport` that is zoomed or centred before it is first drawn shows the right place.
- `testing::settle` also draws a window that still has to be drawn.
- On Linux, clicking an old notification no longer does what a newer one with the same tag is for. What notifications
  that nobody clicks would do is no longer kept forever.
- A second app on one thread works, as in tests with `iterations`.
- Screen readers were told that a toast appeared, but not what it says, and nothing about the command palette, the
  value and range of a slider, or the question in the dialogs about unsaved and recovered work.
- A `Spring` whose target is above about 250, a position in pixels say, comes to rest. It asked for frames forever.
- In the update dialog, Enter updates. The keyboard was on "Skip This Version" before.
- The updater looks again each day while an update waits, so it offers the newest one; "Check for Updates" answers also
  while the daily look is under way; its badge can be reached with Tab; an issue number at the start of a line in the
  notes is no heading.
- On Windows, a copy of the app that is still open no longer keeps another one from updating.
- `image` refuses a picture that would need more than 512 MB of memory. A small file could end the app.
- `AsyncImages` keeps pictures that were asked for ahead of time. Beyond its budget it loaded them again without end.
- A number in an inspector that its type can't hold (-1 in a `u8`) no longer goes on being shown, and a `step` of 0.001
  shows three decimals.
- A field with `autofocus` that appears in a cached view takes the focus after the frame is drawn. With a screen reader
  on, a debug build could end there, as when the command palette opened.
- A click on a clip of a `timeline` with an unsteady hand no longer moves it.
- Pressing another mouse button over another `drag_area` no longer ends a drag without telling it.
- In a `viewport` without rulers, a click on a guide near the edge no longer removes it.
- With devtools open, a second window no longer stops the explanation of redraws in the first.
- A failing picture test in a workspace writes what it drew where the message and the documentation say.

## [2.4.3] - 2026-12-30

### Security

- `zbus` and `zvariant` updated: on Linux, a bad message could cut an app off from the desktop or use up its memory.
- `password()` turned on or off while a field is shown takes effect. Before, a field first shown without it stayed readable.

### Fixed

- `FrameImages` and `AsyncImages` free their GPU memory when the view that owns them goes, not only in `finish`.
- `UndoHistory`: reading it reactively during a merged step (a drag) no longer makes redo stop short of the end.
- An `on_cleanup` that writes a signal its own effect read no longer runs that effect again, or leaks when it is dropped.
- A `task` stops when its scope ends, even if the handle is kept longer.
- `listen` stops passing on waiting items once the handler closes its scope, and the flight recorder forgets signals that are gone.
- A typed `number_field` value is an undo step of its own.
- No panics from text lower than a pixel, rulers over enormous content, or ranges the wrong way round.
- `tree_view` scrolls to an item that is selected again after deselecting it.

### Faster

- Text fields lay their text out again only when it changes: a frame with 10,000 lines takes about a tenth of the time.
- `timeline` copies only the clips in view on each frame.

## [2.4.2] - 2026-12-30

### Fixed
- Two running copies of an app no longer erase each other's `persisted` values. Each writes only what it changed, and they take turns.
- `persisted` values are flushed to the disk before they replace the old ones, so a power cut can't leave an empty file. Writing has a thread of its own and doesn't hold up the window.
- `ripplet-update`: an update that was found is offered again after a restart, instead of up to a day later.
- The MCP server answers a protocol version it doesn't know with one that it does.
- Password fields don't give their text to input methods and other programs that ask the field for it.
- `--run` refuses commands marked `no_automation`, as JSON and MCP already did.
- A panic while undoing or redoing keeps the step, and `UndoHistory` goes on recording.
- `select` closes when its open trigger is clicked, stays inside the window, scrolls when it is long and shows above a dialog.
- Escape closes a `context_menu`.
- `restartable(…).debounce(…)` debounces the first run too.
- Dropping what `spawn_tokio` returned stops the work, and timers and network work in it without another crate turning them on.
- `ripplet-update`: cancelling at the very end of a download no longer installs it, and a crash at the wrong moment can't block updates for good.
- `app_data_dir` creates a folder that only the user can read.
- `PixelBuffer` refuses sizes too large to exist, and arrow keys in a dock without panels don't panic.
- Cut does nothing in read-only text.
- The app template's release workflow pins its tools, limits its rights and works with a space in the app's name.

## [2.4.1] - 2026-12-29

### Fixed
- 2.4.0 didn't compile on macOS. Its tests passed there, because they leave out the code that asks the system about motion. CI now also builds the crates the way an app does.

## [2.4.0] - 2026-12-29

### Added
- **`ripplet-update`**, a new crate: an app looks for its own updates, says what is new, and installs them when told to. Only files signed with your key are installed. Its `release.py` makes the key and signs a release.
- **`unsaved::guard`**: asks "Save, Don't save, Cancel" before documents close, the app quits or restarts, or its window closes.
- **`recovery`**: backs up documents with unsaved changes, and offers them after a crash.
- `App::remember_window` and `NewWindow::remember`: windows reopen where they were, with their size and state.
- `in_place` on `text_input` and `text_area`: edits text exactly where it stands on a canvas. With it, `font`, `line_height`, `text_color`, `text_align` and `first_baseline`.
- `#[derive(Store)]` works on generic structs.
- `Theme::corners` scales how round every control, menu and dialog is, and `Theme::glossy` draws primary buttons raised. `Theme::corner` and `Theme::accent_fill` give your own elements the same look. Both are off in the built-in themes.
- **Submenus**: `MenuItem::submenu`, in dropdowns, context menus, `menu_bar` and the native menu bar. They open beside their item, wait for a pointer on its way into them, and the arrow keys go in and out.
- `measure()`: lay out by the size an element has, not the window's.
- `share_space`: panes that give way to each other when one is dragged, and take their size back when there is room.
- `reduced_motion()`: whether the system asks for less motion (Linux desktops, macOS, Windows). GPUI's own animations now follow it too.
- `MenuItem::label` renames an item, such as one from `command::menu_item`. A menu too long for the window scrolls.
- With one menu of `menu_bar` open, pointing at another name goes to it.
- `command::also_called(id, name)` lets the palette find a command by another name.
- `split(…).quiet()` hides the divider until the pointer is on it.

### Changed
- `SignalMap`: adding or removing a key wakes the readers of that key only. It woke the readers of every key: adding and removing one of 10,000 rows took 2.4 ms and takes 4 µs.
- Creating signals is about 26% faster than in 2.2, a batch of writes 28%, and filling a `SignalMap` 32%. A map entry takes one node instead of two.
- What a crashed `batch` had written before it crashed shows right away, and one effect that panics doesn't keep others from running.
- Debug builds warn about state made for a scope that is gone, which nothing would ever free.
- `testing::trace` and the flight recorder keep a limited number of entries.
- A text field follows changes to its placeholder and text size.
- ripplet-gpui-component: `input`, `slider` and `select` follow changed options.

### Fixed
- Popovers and menus open below their trigger; they covered it when it was in a column. A click on the trigger of an open one closes it, and doesn't open it again.
- The item the arrow keys are at in a menu is highlighted.
- A slider's knob stays inside the slider at both ends.
- Tab did nothing after the focused element was removed, such as by closing a document.
- Backups could go unoffered at the next start if the app closed while starting another program.
- Saved state, recordings and recovery files are readable only by you on Linux and macOS.
- ripplet-gpui-component: the arrow keys choose in a `select`, and a late change to a field that is gone doesn't panic.

## [2.3.0] - 2026-12-29

### Added
- `UndoHistory::buttons`: an Undo and a Redo button that stay in place, name the step, and leave the keyboard focus alone.
- `on_cancel` on `text_input` and `text_area`: called for Escape in the field, before a dialog around it sees the key.
- `on_submit_in`: like `on_submit`, with the window at hand.

### Changed
- A text field that disappears with the keyboard focus gives it back to what had it before. The keys went nowhere.
- Signals, memos and scopes used on a thread other than their own panic and say so. They read or overwrote whatever that thread had in the same place.
- Writing a signal inside its own `with` closure panics with a message that names the signal.

### Fixed

- A memo that panicked runs again when it is next read. It returned its old value, as if up to date. An effect waiting for it is no longer lost.
- A panicking cleanup doesn't keep the other cleanups from running, nor the scope from being freed.
- What an effect creates after disposing itself is freed when its run ends.
- A chain of memos can be as long as memory allows. Updating one of about 50,000 overflowed the stack.
- An effect, memo or component that reads thousands of signals no longer slows down with the square of their number.
- Updating many effects or components that read the same signal is faster: 8 times for 1,000 effects.
- `==` and `Drop` of a signal's value may read that signal.
- Stopping an effect that re-triggers itself doesn't stop others waiting in the same update.
- A multi-line `text_area` in a line height of its own is as tall as its lines. It was measured with the
  window's line height, so the text scrolled inside a field that had room to grow.

## [2.2.0] - 2026-12-28

### Added
- `dock`, `Dock` and `DockLayout`: panels people arrange by dragging tabs, with a layout that can be saved and undone.
- `viewport` and `Viewport`: a canvas that zooms around the pointer and pans, with optional rulers and guides. `center_on` and `ViewportMap::visible` are there for a navigator.
- `timeline`, `Timeline` and `Clip`: clips on tracks that move, trim and snap, with undo.
- `DataGrid` and `Column`: a grid with sorting, resizable columns, a keyboard cell cursor and editing, that only builds the rows in view.
- `scrollbar` and `scrollbar_x`: bars to see and drag, for lists and scrolling areas. `DataGrid` and `tree_view` have them built in.
- `DragDrop`: `.draggable(…)`, `.drop_target(…)` and `.drop_files(…)` on any element with an id.
- `clipboard`: read and write text and images, and read copied files, from any UI code.
- `Plugins`, `Plugin`, `contribute` and `slot`: parts of an app that switch on and off while it runs, and clean up after themselves.
- `App::flight_recorder` and `recorder`: keeps the last commands and tracked signals of a running app, saves them on a panic or on command, and `testing::replay` plays them back as a test that names the first step that goes differently.
- Devtools: click a component in the Overview tab to see why it last redrew, back to the line that set the signal. `devtools::redraw_reason` gives the same to code.
- `testing::Picture`: draws a component without a window and compares it with a saved image, on Linux and macOS.
- `Signal::node_id`: tells whether two handles are the same signal.

### Changed
- A failed `Form::submit` moves the keyboard to the first invalid field, if that is a text field.

### Fixed
- A dialog that opens just as another closes keeps the keyboard. The closing one took it back.
- Toasts use the theme's text colour. They were black on dark themes.
- Book: every code sample is compiled in the tests. Several had missing `move`s, values or semicolons.

## [2.1.0] - 2026-12-27

### Added
- `testing::trace()`: records what each step of a headless test makes the app do (signal writes, memo and effect runs, renders, mounts, commands), to print or to hold to counts that don't vary between machines. `RIPPLET_TRACE=1 cargo test … -- --nocapture` prints it for a test as it is.
- `Trace::why("cart.rs:31")`: why something last ran, from a redraw back through memos and effects to the line that set the signal, the command, and the test's step. The trace now also shows where each write came from.
- `text_input(…).on_blur(…)`: runs when the field loses focus.
- `reactive::owner_alive`: whether a scope still exists, for code that runs later on its behalf.
- `reactive::set_tracer`: reports signal writes and memo and effect runs, for dev tools.

### Changed
- ripplet-gpui-component: gpui-component 1.1.
- `window_size` gives the size of the window the component is in, not of whichever window drew last. Outside a component it is the active window's.

### Fixed
- Persisted state: quitting before the state file was read no longer replaces it with an empty one, a file that isn't valid text is moved aside instead of overwritten, and a failed save is tried again.
- A panic caught by an error boundary no longer stops later updates: `batch`, the update queue and `UndoHistory` recover from it.
- `number_field` and the inspector's number controls no longer round a value just by showing it.
- `number_field` no longer rewrites a number while you type it: "1" on the way to "12" stays when the minimum is 5. Enter or leaving the field shows the value it became.
- `drag_area`: a drag ends when the area disappears from the window, instead of never.
- `text_area`: the wheel can scroll away from the cursor.
- `listen` no longer polls a finished stream, which panicked for some streams, and a stream that is always ready no longer freezes the window.
- `Form::reset` also resets `touched`, so errors of edited fields are hidden again.
- `image`: changing only the object fit takes effect.
- Tree view: Right on an open folder without children stays there.
- `drag_area`: pressing a second button during a drag no longer loses the end of the first.
- `Curves` and `GradientEditor` no longer panic when the dragged point or stop is removed elsewhere.
- Hex colours with characters that aren't hex digits are rejected.
- Router: the not-found page gets the path that wasn't found.
- Changing the app menus, or a shortcut's `enabled` condition reading other shortcuts, no longer panics.
- The app template and the book ask for Ripplet 2.

## [2.0.0] - 2026-12-17

### Changed (breaking)
- `Signal::set`, `WriteSignal::set` and `Store::set` skip notifying when the new value equals the old one, as Solid's setters do, and so need `T: PartialEq`. An effect that writes a signal it reads now settles instead of re-running itself: Quire's Tags panel, which cleared an already empty selection on every run, would never have frozen. The value is stored either way, so a hand-written `==` that ignores some fields leaves nothing stale. See the book's *Upgrading to 2.0*.

### Added
- `Signal::set_always`, `WriteSignal::set_always` and `Store::set_always`: the 1.x `set`, notifying even when the value is unchanged, for types that aren't `PartialEq`.

### Deprecated
- `Signal::set_if_changed`: now the same as `set`.

## [1.3.1] - 2026-12-17

### Fixed
- A runaway effect no longer freezes the app. When one update still re-queues work after 10,000 rounds (an effect or memo writing a signal it reads on every run), what is left is stopped for that update and an error names where the node was created, once per site, in release builds too. The node runs again on the next change. Found through Quire, whose Tags panel cleared an already empty selection on every run and hung on documents without tags.

## [1.3.0] - 2026-12-17

### Performance
- Closed dialogs, the command palette and the toast stack no longer re-render whenever an ancestor does (they are cached views; their own signals still update them). In Quire, together with caching its own title and status bars, component renders per scrolled frame fell from 29 to 6.

### Added
- `Command::also_keys(..)`: more shortcuts for a command besides its main one (menus show only the main one), e.g. keypad `mod-add` next to `mod-=`.
- `command::is_enabled(id)`: whether a command exists and can run now, for input that should silently do nothing otherwise.
- `window_size()`: the window's content size in logical pixels, tracked, for layouts that adapt to the window (how many columns a grid has).
- Devtools count *wasted* renders: a component re-rendered only because an ancestor did, though nothing it reads changed. `ComponentStats::recent_wasted_renders`, and the perf HUD shows them, to find what to `.cached(..)`.
- `wide_modal(open, title, max_width, body)`: a modal dialog that may grow wider than `modal`'s 560 px, for grids and pickers; it stays inside the window.
- Icons: `BookOpen`, `FileDown`, `FileLock`, `FileOutput`, `Files`, `Gauge`, `Highlighter`, `Merge`, `PenTool`, `Printer`, `ShieldCheck`, `Signature`, `Split`, and for annotation tools `CircleDot`, `Cloud`, `LineSquiggle`, `MessageSquareQuote`, `MoveUpRight`, `Paperclip`, `PenLine`, `Pentagon`, `Slash`, `StickyNote`, `Strikethrough`, `TextCursorInput` (Lucide).

### Changed
- Linux: on hybrid-graphics machines (an Intel or AMD GPU driving the displays plus a discrete card), apps render on the display GPU. GPUI preferred the discrete card, which woke it from sleep (over a second at startup), loaded its driver (hundreds of MB) and copied every frame across. `RIPPLET_GPU=any`, `GPUI_DEVICE_ID` or the Vulkan loader's own variables override it.

### Changed

- `UndoHistory`: merged `transact_merging` steps no longer clone tracked values between changes. The first before snapshot is kept and the after snapshot is taken lazily when the step is sealed, replaced, undone/redone or inspected, so `Rc::make_mut` edits during a drag mutate in place after the first change instead of deep-copying the value on every move. Custom `push`/`push_step` steps take no snapshots.
- The example apps moved out of this repository, history kept: Prism to [irah02/prism](https://github.com/irah02/prism), Notes and Files to [irah02/ripplet-examples](https://github.com/irah02/ripplet-examples) (`apps/`). Quire, a PDF reader built on the new list and image APIs, lives at [irah02/quire](https://github.com/irah02/quire).

### Fixed

- The app template's manifest is now `Cargo.toml.liquid`, so Cargo no longer fails with `invalid character '{' in package name: '{{project-name}}'` when a crate depends on Ripplet from git and Cargo scans every `Cargo.toml` in the checkout. `cargo generate` still renders it to `Cargo.toml`.
- `sleep` compiles against upcoming GPUI, whose `timer` returns a `Timer` future rather than a `Task`; its signature is unchanged.
- Text inputs: a reversed range from the platform IME no longer panics, and IME composition can't put line breaks into a single-line field. Covered by new fuzz tests (random edits, moves, IME calls and undo/redo over emoji, combining marks, CJK and RTL text).

### Added
- The app template now ships a `packaging/` folder (placeholder icon SVG and PNG, `.desktop` entry, `Info.plist`) and a GitHub Actions release workflow triggered by `v*` tags: Windows zip, universal macOS app (ad-hoc signed, not notarized) and Linux AppImage built with linuxdeploy.
- Devtools Performance tab and optional HUD (`App::perf_hud(true)`, `RIPPLET_DEVTOOLS=perf`, or the `devtools.perf_hud` command / Ctrl+Shift+H): frame time (last, average and worst over the last 2 s), frames over the 16.7 ms budget, component renders per frame, and the top components by render time in the last second. Render closures are timed with `Instant`; `devtools::perf_snapshot()` returns the numbers, `devtools::perf_hud(..)` / `is_perf_hud()` control the HUD, and `ComponentStats::recent_render_time` carries recent render time. Hooks stay at a flag check when devtools are off.
- `debounced(source, duration)` and `throttled(source, duration)`: read-only timed signals for search-as-you-type and live histograms. Debounced waits for the source to be quiet; throttled updates at most once per interval and always delivers the latest value at the end. Pending timers are cancelled when the owner is disposed, and they run on the test clock with `advance_clock` in headless tests.
- `task(work)`: background work with reactive progress, status and result. The returned `TaskHandle` exposes `progress()` (0..=1), `status()` (`TaskStatus::{Running, Done, Cancelled, Failed}`), `result()`, and `cancel()`; dropping the handle cancels the task too. The closure receives a `TaskCtx` with `cancelled()` and `progress(f32)`, runs on the background executor, and returns `Option<T>`. `restartable(source, work)` is the latest-wins variant: it cancels the previous run whenever its source signal changes and publishes only the newest result, with `.debounce(duration)` to wait for a quiet period.
- `paint::AsyncImages`: a GPU image cache for pixels that arrive later (document pages, map tiles, decoded photos). Views `want` what they show and paint it, or `get_or_nearest` stand-in while it loads; `finish` reports what's missing and frees unused images beyond a memory budget. `paint::snap_to_pixels`, `device_size` and `paint_pixel_exact` keep images on the device pixel grid so they aren't resampled.
- `persisted_with(key, default, save, load)`: a persisted signal for a type stored in another form, such as an enum or `&'static str` stored by name; a stored value `load` rejects falls back to the default.
- `variable_list(rows, &handle, render_row)` with `ListHandle`: a virtualized list whose rows each have their own height, measured as they're drawn (chat messages, thumbnails of mixed page sizes). `ListHandle::scroll_to_reveal` and `remeasure`.
- New crate `ripplet-gpui-component`: use gpui-component (GPUI Kit) widgets in Ripplet apps. `install(app)` initialises it with Ripplet's theme colours (`sync_theme`), registers its icons and wraps windows in its `Root`; `input`, `slider`, `select`, `switch` and `checkbox` bind its widgets to signals both ways. Example: `cargo run -p ripplet-gpui-component --example gallery`.
- `App::on_start`, `App::wrap_windows` and `App::extra_assets`: hooks for libraries that need initialising, their own window root, or their own assets.
- Devtools Graph tab: the live reactive graph as a tree by owner (scopes, signals, memos, effects, renders), each labelled with its type and where it was created, recently changed nodes marked; select one for its write/run count and its edges (what it reads, what reads it), and click an edge to follow it. `RIPPLET_DEVTOOLS=graph` opens on it.
- `reactive::graph()`: a snapshot of every live node (`GraphNode`: kind, owner, sources, subscribers, creation location, value type, change count). Signals, memos, effects, watches and roots record where they were created (`#[track_caller]`); `reactive::set_debug_location` lets frameworks label scopes they create for user code.

## [1.1.1] - 2026-12-17

### Fixed
- macOS: text renders. Ripplet now enables `gpui_platform`'s `font-kit` feature; without it, GPUI's macOS backend uses a no-op text system, so apps drew every widget but no text.

## [1.1.0] - 2026-12-15

### Added
- `tree_view(id, items, selected, expanded)`: an expandable tree of `TreeItem`s with icons, virtualized rows, keyboard navigation (arrows, Home/End, Enter), `.on_activate(..)`, lazily loaded children (`TreeItem::expandable`), and the selection scrolled into view.
- `#[derive(Inspect)]` and `inspector(id, store)`: a property inspector for a `#[derive(Store)]` struct, one labelled editor per field chosen by the field's type (`inspector::Editable`: numbers, `bool`, `String`, `Hsla`, and enums implementing `Choices`). Field options: `label`, `min`, `max`, `step`, `suffix`, `section`, `skip`; nested stores become sections. `inspector::rows` and `inspector::property` build one by hand.
- `command`: define an action once as a `Command` (id, label, shortcut, parameters, `enabled_when`) and get its menu item (`command::menu_item`), shortcut, and a typed, validated `command::run` from it. `command::commands()` lists them with JSON Schema for their parameters.
- Pro controls in `widgets`: `slider`, `number_field` (drag the label to scrub), `color_picker` (saturation/value field, hue and alpha strips, hex), `curves` (monotone tone curves, `curve_eval`), `gradient_editor` (`GradientStop`, `gradient_sample`); `.history(h, label)` makes each drag one undo step.
- `icons`: 121 built-in line icons (a Lucide subset, ISC) as `Icon`, drawn with `icon(Icon::Brush)`, sized like text and drawn in the surrounding text colour (like CSS `currentColor`, so a button's hover colour recolours its icon); `App::assets` adds the app's own assets alongside them. `ui::icon_button(id, icon, label, selected)` for toolbars.
- `tab_bar(id, value, tabs)`: panel-group tabs, or document tabs with `.document()` and `.on_close(..)`; keyboard navigable.
- `dialogs::open(OpenDialog::files()..)` and `dialogs::save(dir, name)`: native file dialogs as async functions callable from any UI code.
- `Theme::studio()`: neutral greys with a blue accent and compact controls, for creative tools. `Theme::density` scales text and control sizes (`Theme::scaled`); the other themes keep 1.0.
- `text_input(..).bare()` / `text_area(..).bare()`: no border, background or padding, for fields inside another control's frame.
- `split(id, size, first, second)`: resizable split panes (`.vertical()`, `.size_second()`, `.min`/`.max`, `.reset_to` on double-click); they nest.
- `FrameImages::paint_in`: caches pixels by key independent of placement, for content that pans and zooms.
- `drag_area(id, on_drag)`: pointer drags with any button that keep tracking outside the element (`DragEvent`, `DragPhase`). `testing::drag` simulates one.
- `#[derive(Store)] (new crate `ripplet-macros`, re-exported): a field-level store, `<Type>Store`, with one signal per field, `#[store(nested)]` for nested stores, and whole-value `get`/`set`/`track` through `FieldStoreOps`. `field_store(value)` creates one.
- `automation`: with `App::automation(true)`, start the app with `--mcp` to make it an MCP server (each command a tool, its parameters the input schema; list changes notified), `--json` for JSON-lines requests, or `--run <id> [args] … --then-quit` for batch runs. `handle_mcp`/`handle_json` for headless tests.
- `app_menus(cx, build)`: application menus rebuilt when the signals they read change, such as commands' enabled state.
- `command::trigger` runs a command from UI code, showing failures as a toast; `command::json!` re-exports `serde_json::json!`. `command::from_automation()` tells a command whether an agent (MCP, JSON, `--run`) or a person started it, so it can skip dialogs for agents.
- `command_palette()`: fuzzy-searchable list of commands on Ctrl+Shift+P / ⇧⌘P (`palette.open`), recently run first.
- `UndoHistory`: undo/redo by snapshotting tracked signals around `transact`; merging for drags (`transact_merging`, `seal`), custom steps (`push`), a step limit, and `edit.undo`/`edit.redo` commands. `Command::undoable(history)` makes each run one step.
- `serde` and `serde_json` are now always dependencies (they were behind `persist`, a default feature).
- `TextInput::text_size` / `TextArea::text_size`: set the font size of a field; a single-line field grows to fit. Fields without it look exactly as before.

## [1.0.0] - 2026-12-15

The API is now stable: Ripplet's own API follows SemVer for all of 1.x. Built against GPUI 0.3.

### Changed
- **Breaking:** API freeze prep for 1.0. Types that may grow are now `#[non_exhaustive]`: `ui::Theme`, `ui::Variant`, `ToastKind`, `Toast`, `ImageData`, `animation::Spring`, `animation::Tween`, `paint::PixelBuffer`, `devtools::Snapshot`, `devtools::ComponentStats`, `reactive::NodeStats`. Build a custom theme with `let mut t = Theme::dark(); t.accent = …;` instead of a struct literal.
- Declared MSRV: Rust 1.100 (`rust-version`), checked in CI. GPUI 0.3 itself needs 1.100 (`str::trim_prefix`).

### Fixed
- The devtools test failed on Windows (source paths use `\`); CI is green on all three platforms again.

### Added
- A *Stability and versioning* chapter: what 1.x SemVer covers, and the GPUI policy (one GPUI version per release; GPUI upgrades are minor releases; use `ripplet::gpui`).
- CI runs `cargo-semver-checks` against the last crates.io release.
- Two example apps in `apps/`: Notes (`ripplet-notes`) and a file browser, Files (`ripplet-files`), with headless UI tests.

## [0.4.0] - 2026-12-10

### Fixed
- `ui::button` exposes its id as a test selector, like the other controls.

### Added
- A `cargo generate` app template (`templates/app`) and a packaging chapter in the book.
- Devtools: `App::devtools(true)` or `RIPPLET_DEVTOOLS=1`, then Ctrl+Shift+D shows live reactive-node counts and per-component render stats. `ripplet::devtools::snapshot()` for tests; `reactive::node_stats()`.
- `notify(Notification)`: system notifications with a tag, body, click handler and action buttons; no `cx` needed. `dismiss_notification(tag)`.
- `App::run` sets the platform app identity (id and name), so notifications and taskbars show the app's name.
- `set_app_menus(cx, Vec<AppMenu>)`: application menus, native on macOS; `menu_bar()` draws them in the window on Linux and Windows.
- `open_window(cx, NewWindow, root)`: more windows, with the app's theme, font, toasts and focus handling; `NewWindow` sets title, size, minimum size and theme.
- `MenuItem::with_app(label, |window, cx| ..)` for menu actions that need the window or app (clipboard, windows).
- `context_menu(..)` returns a `ContextMenu` builder with `.fill()`, `.target_style(..)` and `.key(..)`, so it can wrap absolutely positioned content.

## [0.3.0] - 2026-12-10

### Added
- `live_nodes()` for leak tests; a seeded fuzz test of the reactive core against a reference model; criterion benchmarks (`cargo bench -p ripplet-reactive`).
- `error_boundary(fallback, children)`: catches panics in component setup and render, with a reset. `suspense(fallback, children)`: waits for the resources created inside it.
- `image(bytes | path)`: decodes off the UI thread, shows a placeholder while loading or on error, and frees its GPU texture when the image changes or unmounts.
- `tooltip`, `popover`, `menu` and `context_menu` with `MenuItem` (hints, disabled, danger, separators, keyboard navigation).
- `selectable_text(text)`: wrapping, read-only text the user can select and copy, sharing the editor's selection and keyboard handling.
- `persisted_map(key)`: a `SignalMap` saved to the state file, with keys of any serializable type.
- `Root::dispose_guard()` / `DisposeGuard`: dispose a scope as soon as the host knows its UI is gone.

### Fixed
- `on_cleanup` callbacks run before their scope's signals are disposed, so they can read them.
- A component removed from the tree is disposed in the frame that removed it. Before, its effects, `on_cleanup` callbacks and channels lived on until GPUI's next update cycle, which could be the user's next input.

## [0.2.0] - 2026-12-10

### Added
- `app_data_dir()`: the running app's per-user data folder (named after its app id or title), for databases and caches; `data_dir_for(app)` for any app name.
- `App::font_family(..)`: the window's default font family.
- `SignalMap` / `signal_map()`: a reactive map where each key is its own signal. Reading a key tracks that key only; reading `keys()`/`len()` tracks inserts and removals only. Removed entries are freed.
- `channel(handler) -> Sender<T>` and `listen(stream, handler)`: deliver data from other threads and async runtimes to the UI thread, batching bursts into one update and closing when the owning component unmounts.
- `tokio` feature: `spawn_tokio(future)` runs a future on a tokio runtime and lets UI code await it; `set_tokio_handle` / `tokio_handle` to share a runtime.
- `text_area`: multi-line, wrapping text field that grows from `min` to `max` rows (`rows(min, max)`) and then scrolls. Enter inserts a newline and Ctrl/⌘+Enter submits, or `submit_on_enter()` for chat composers (Shift+Enter for a newline).
- Undo and redo (Ctrl/⌘+Z, Ctrl/⌘+Shift+Z, Ctrl+Y) in `text_input` and `text_area`, merging typing into one step per word.
- Word motions and deletion (Ctrl or ⌥ with ←/→/Backspace/Delete), Shift+Home/End, Ctrl/⌘+Home/End, and double-click to select a word.
- `feed`: a virtualized list whose rows may have any height, for chat logs and timelines. Keyed diffing re-measures only changed rows; `align_bottom`, `follow_tail`, `on_reach_start` for loading older pages, and `scroll_to_key`/`reveal_key`/`scroll_to_end`.
- Keyboard access and screen-reader support for every control:
  - Tab and Shift-Tab move focus through the window (`focus::FocusNext`, `focus::FocusPrev`; `focus::tab_navigation` when embedding).
  - Buttons, links, checkbox, switch and text input are Tab stops that report their role and state through AccessKit.
  - `segmented` is one Tab stop driven by the arrow keys, Home and End.
  - `select` steps its value with the arrows while closed and moves a highlight while open; Space or Enter picks.
  - A keyboard-only focus ring (`focus::focus_ring`, `Theme::focus`).
  - Dialogs move focus inside when they open, keep Tab inside (`focus::trap_focus`) and return focus when they close.
- `ripplet_reactive::with_owner`, to run code later on behalf of a scope.

### Changed
- `text_input` scrolls horizontally to keep the cursor visible when the text is wider than the field.
- `testing::press` releases each key after pressing it, so Enter and Space activate focused controls in tests.
- `Theme` has a new `focus` colour.

### Fixed
- On Linux, apps no longer log `.SystemUIFont` warnings: the default font is the first installed of a few common UI families (Inter, Noto Sans, Cantarell, Ubuntu, DejaVu Sans…).
- `virtual_list` rows see the list's context, and components in different rows no longer share one instance.
- Two `for_each` lists with overlapping keys no longer share row state.
- `resource` refetches only when `source` changes, not when a signal its fetcher reads changes.
- `persisted` moves an unreadable state file aside instead of overwriting it, and keeps a stored value that no longer fits its type.

## [0.1.0]

### Added
- `ripplet-reactive`: signals, memos, effects, `watch`, `batch`, `untrack`, roots, observers, context, `Prop<T>`.
- `ripplet`: components with positional and explicit keys, `component_props`, `.cached(style)`, the `cx.notify` scheduler,
  `resource` for async data with stale-while-revalidate, `Router` with params, wildcards, query strings, layouts and history,
  `link`, the `App` bootstrap with embedded fonts and `app_id`, `Theme` and basic UI primitives.
- Lists: keyed `for_each` with optional cached rows, and `virtual_list` over `uniform_list`.
- State: `store` with selectors and two-way `field`s, `reducer` with `Dispatch`, and `persisted` signals saved to disk.
- Forms: `text_input` (selection, clipboard, IME, password mode), `checkbox`, `switch`, `segmented`, `select`, `field`,
  and `form` validation with built-in and custom `rules`.
- Overlays and input: `modal`, `toast`, and component-scoped keyboard `shortcut`s.
- `animation`: `Spring`, `Tween`, easing functions, `FrameClock`.
- `paint::FrameImages`: paint CPU-rendered pixels; reuses images whose key is unchanged and frees stale GPU textures automatically.
- `testing`: mount components in headless GPUI windows and drive them with `click`, `type_text` and `press`.
- Debug builds warn when a component writes a signal it read in the same render.
- Examples live in [ripplet-examples](https://github.com/irah02/ripplet-examples).
