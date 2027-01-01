//! Shortcuts people can change: every [`Command`](crate::Command)'s keys, with
//! a page to change them on.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # use ripplet::keymap;
//! # fn app_body() -> Div { div() }
//! # fn main() {
//! App::new("Editor").run(|| {
//!     component(|| {
//!         keymap::remember(); // keeps the changes between runs
//!         command::register(Command::new("file.save", "Save").keys("mod-s").run(|| {}));
//!         // `keymap::editor()` is the page: put it in your settings.
//!         move |_, _| div().child(app_body()).child(keymap::editor())
//!     })
//! });
//! # }
//! ```
//!
//! Menus, the command palette and the keyboard all follow a change at once.
//! Nothing has to be done per command: [`Command::keys`](crate::Command::keys)
//! and [`also_keys`](crate::Command::also_keys) are what a command starts with
//! and [`reset`] goes back to. A [`shortcut`](crate::shortcut()) that belongs to
//! no command can't be changed, nor does the page know of it.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, Keystroke, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, Window, WindowId, div, px,
};
use ripplet_reactive::{Root, Signal, on_cleanup, signal};

use crate::command::{self, CommandInfo, format_keys};
use crate::component::{Component, component};
use crate::i18n::{tr, tr_with};
use crate::shortcut::Chord;
use crate::ui::{self, Variant, use_theme};

/// The keys of the commands that were changed, by id. An empty list is a
/// command whose shortcut was taken away.
type Changes = BTreeMap<String, Vec<String>>;

/// What the changes are kept as in the state file.
#[cfg(feature = "persist")]
const SAVED_AS: &str = "ripplet.keymap";

thread_local! {
    static CHANGES: Cell<Option<Signal<Changes>>> = const { Cell::new(None) };
    static RECORDING: RefCell<Option<Recording>> = const { RefCell::new(None) };
}

fn changes() -> Signal<Changes> {
    match CHANGES.get().filter(Signal::is_alive) {
        Some(changes) => changes,
        None => {
            let (root, changes) = Root::new(|| signal(Changes::new()));
            std::mem::forget(root); // app-lifetime
            CHANGES.set(Some(changes));
            changes
        }
    }
}

/// Keeps the changes in the app's state file (see [`persist`](crate::persist))
/// and brings back those of the last run. Call it once, in the root
/// component's setup.
#[cfg(feature = "persist")]
pub fn remember() {
    thread_local! {
        static SAVING: RefCell<Option<Root>> = const { RefCell::new(None) };
    }
    SAVING.take(); // of an earlier call
    let changes = changes();
    if let Some(saved) = crate::persist::load::<Changes>(SAVED_AS) {
        changes.set(saved);
    }
    let (root, ()) = Root::new(|| {
        crate::persist::save_on_change(SAVED_AS, move || changes.with(|c| serde_json::to_value(c)));
        crate::persist::live(
            SAVED_AS,
            move || changes.with(|c| serde_json::to_value(c)),
            move |new| serde_json::from_value(new).map(|new| changes.set(new)).map_err(|e| e.to_string()),
        );
    });
    SAVING.set(Some(root));
}

/// The keys the command `id` has now, in [`shortcut`](crate::shortcut())
/// syntax; the first is the one menus show. Reactive.
pub fn keys(id: &str) -> Vec<SharedString> {
    changed_keys(id).unwrap_or_else(|| command::own_keys(id))
}

/// The keys `id` was given in place of its own, if it was. Reactive.
pub(crate) fn changed_keys(id: &str) -> Option<Vec<SharedString>> {
    changes().with(|c| c.get(id).map(|keys| keys.iter().map(SharedString::from).collect()))
}

/// The chords `id` was given in place of its own, for matching a key press.
pub(crate) fn changed_chords(id: &str) -> Option<Vec<Chord>> {
    // One that isn't understood may be from a newer version of the app.
    changes().with_untracked(|c| Some(c.get(id)?.iter().filter_map(|k| Chord::parse(k).ok()).collect()))
}

/// Whether the keys of the command `id` were changed. Reactive.
pub fn is_changed(id: &str) -> bool {
    changes().with(|c| c.contains_key(id))
}

/// Gives the command `id` these keys instead of its own; none takes its
/// shortcut away.
///
/// Fails, and changes nothing, if the keys aren't understood or are needed to
/// use the app at all: Tab, Escape, Enter, Space and the arrows by themselves
/// (unless they are the command's own). Another command with the same keys
/// keeps them too: see [`commands_using`].
pub fn set(id: &str, keys: &[&str]) -> Result<(), String> {
    let own = command::own_keys(id);
    let mut chosen: Vec<String> = Vec::new();
    let mut chords: Vec<Chord> = Vec::new();
    for keys in keys {
        let chord = Chord::parse(keys)?;
        let its_own = || own.iter().any(|k| Chord::parse(k).as_ref() == Ok(&chord));
        if chord.moves_the_keyboard() && !its_own() {
            let keys = format_keys(keys);
            return Err(
                tr_with("{keys} is needed to use the app with the keyboard.", &[("keys", &keys)]).into()
            );
        }
        if !chords.contains(&chord) {
            chosen.push(keys.trim().to_lowercase());
            chords.push(chord);
        }
    }
    let unchanged = own.iter().map(|k| Chord::parse(k)).eq(chords.into_iter().map(Ok));
    changes().update(|c| {
        if unchanged {
            c.remove(id);
        } else {
            c.insert(id.to_string(), chosen);
        }
    });
    Ok(())
}

/// Gives the command `id` its own keys back.
pub fn reset(id: &str) {
    if changes().with_untracked(|c| c.contains_key(id)) {
        changes().update(|c| {
            c.remove(id);
        });
    }
}

/// Gives every command its own keys back.
pub fn reset_all() {
    if changes().with_untracked(|c| !c.is_empty()) {
        changes().set(Changes::new());
    }
}

/// The registered commands that `keys` run now. More than one isn't always
/// wrong: they may be enabled at different times. Reactive.
pub fn commands_using(keys: &str) -> Vec<CommandInfo> {
    let Ok(chord) = Chord::parse(keys) else { return Vec::new() };
    command::commands().into_iter().filter(|c| uses(&c.id, &chord)).collect()
}

fn uses(id: &str, chord: &Chord) -> bool {
    self::keys(id).iter().any(|k| Chord::parse(k).as_ref() == Ok(chord))
}

/// Whether the system usually keeps `keys` for itself, such as Alt+Tab, so
/// that an app may never see them.
pub fn taken_by_system(keys: &str) -> bool {
    Chord::parse(keys).is_ok_and(|c| c.is_the_systems())
}

// ---------------------------------------------------------------------------
// Recording
// ---------------------------------------------------------------------------

struct Recording {
    window: WindowId,
    heard: Rc<dyn Fn(Option<String>)>,
}

/// The next key press in `window` goes to `heard` instead of the app, in
/// shortcut syntax; `None` for Escape.
fn record(window: WindowId, heard: impl Fn(Option<String>) + 'static) {
    RECORDING.set(Some(Recording { window, heard: Rc::new(heard) }));
}

fn stop_recording() {
    let _ = RECORDING.try_with(|r| r.take());
}

/// Whether `key` was wanted by a recording, which has it then.
pub(crate) fn hears(key: &Keystroke, window: WindowId) -> bool {
    let wanted = RECORDING.with(|r| r.borrow().as_ref().is_some_and(|r| r.window == window));
    if !wanted {
        return false;
    }
    let Some(recording) = RECORDING.take() else { return false };
    let escape = key.key == "escape" && !key.modifiers.modified();
    (recording.heard)((!escape).then(|| Chord::of(key).to_string()));
    true
}

// ---------------------------------------------------------------------------
// The page
// ---------------------------------------------------------------------------

/// Keys that were pressed for a command while another has them.
#[derive(Clone, PartialEq)]
struct Taken {
    id: SharedString,
    keys: String,
    by: Vec<SharedString>,
}

/// A page with every command and its keys, to find, change, remove and reset
/// them. It fills the space it is given, and scrolls.
///
/// Keys another command has are only given away when the user says so, and
/// every change can be undone as long as the page is there. Commands that need
/// arguments aren't listed: they have no use for a shortcut.
#[track_caller]
pub fn editor() -> Component {
    component(|| {
        let query = signal(String::new());
        let recording = signal(None::<SharedString>);
        let taken = signal(None::<Taken>);
        let problem = signal(None::<(SharedString, String)>);
        let before = signal(Vec::<Changes>::new());
        on_cleanup(move || {
            if recording.get_untracked().is_some() {
                stop_recording();
            }
        });
        let stop = move || {
            stop_recording();
            recording.set(None);
        };
        // Every change goes through here, so that it can be undone.
        let change = move |make: &dyn Fn()| {
            let old = changes().get_untracked();
            ripplet_reactive::batch(|| {
                make();
                if changes().with_untracked(|new| *new != old) {
                    before.update(|b| b.push(old));
                }
                taken.set(None);
                problem.set(None);
            });
        };
        let give = move |id: &SharedString, keys: &str| {
            let mut all: Vec<String> = self::keys(id).iter().map(ToString::to_string).collect();
            // The first is the one on show. The others stay.
            match all.first_mut() {
                Some(first) => *first = keys.to_string(),
                None => all.push(keys.to_string()),
            }
            let all: Vec<&str> = all.iter().map(String::as_str).collect();
            match set(id, &all) {
                Ok(()) => crate::announce(format_keys(keys)),
                Err(why) => {
                    crate::announce(why.clone());
                    problem.set(Some((id.clone(), why)));
                }
            }
        };
        let give = move |id: &SharedString, keys: &str| {
            let old = changes().get_untracked();
            ripplet_reactive::batch(|| {
                taken.set(None);
                problem.set(None);
                give(id, keys);
                if changes().with_untracked(|new| *new != old) {
                    before.update(|b| b.push(old));
                }
            });
        };
        let take = move |t: &Taken| {
            let Ok(chord) = Chord::parse(&t.keys) else { return };
            let old = changes().get_untracked();
            ripplet_reactive::batch(|| {
                give(&t.id, &t.keys);
                if !uses(&t.id, &chord) {
                    return; // refused: the others keep theirs
                }
                for other in &t.by {
                    let left = self::keys(other);
                    let left: Vec<&str> = left
                        .iter()
                        .map(AsRef::as_ref)
                        .filter(|k| Chord::parse(k).as_ref() != Ok(&chord))
                        .collect();
                    // Only fewer of what it already had.
                    let _ = set(other, &left);
                }
                // One step to undo, also if only the others changed.
                before.update(|b| {
                    if b.last() != Some(&old) {
                        b.push(old);
                    }
                });
            });
        };
        let start = move |id: SharedString, window: &mut Window| {
            ripplet_reactive::batch(|| {
                taken.set(None);
                problem.set(None);
                recording.set(Some(id.clone()));
            });
            record(window.window_handle().window_id(), move |keys| {
                recording.set(None);
                let Some(keys) = keys else { return };
                let by: Vec<SharedString> =
                    commands_using(&keys).into_iter().map(|c| c.id).filter(|other| *other != id).collect();
                if by.is_empty() || Chord::parse(&keys).is_ok_and(|c| c.moves_the_keyboard()) {
                    give(&id, &keys);
                } else {
                    taken.set(Some(Taken { id: id.clone(), keys, by }));
                }
            });
        };

        move |_: &mut Window, _: &mut App| {
            let t = use_theme();
            let wanted = query.get().trim().to_lowercase();
            let all = command::commands();
            let label_of = |id: &SharedString| {
                all.iter().find(|c| c.id == *id).map_or_else(|| id.clone(), |c| c.label.clone())
            };
            let mut category = None;
            let mut rows: Vec<AnyElement> = Vec::new();
            for c in &all {
                let changed = is_changed(&c.id);
                let keys = self::keys(&c.id);
                let has_use = c.params.iter().all(|p| !p.required);
                if !has_use || !(c.in_palette || changed || !command::own_keys(&c.id).is_empty()) {
                    continue;
                }
                let shown: Vec<SharedString> = keys.iter().map(|k| format_keys(k).into()).collect();
                let group = c.category.clone().unwrap_or_default();
                if !wanted.is_empty() {
                    let text = format!("{group} {} {}", c.label, shown.join(" ")).to_lowercase();
                    if !wanted.split_whitespace().all(|word| text.contains(word)) {
                        continue;
                    }
                }
                if category.as_ref() != Some(&group) {
                    if !group.is_empty() {
                        let heading = div().pt_3().pb_1().text_size(t.scaled(12.)).text_color(t.muted);
                        rows.push(heading.child(group.clone()).into_any_element());
                    }
                    category = Some(group);
                }
                let id = c.id.clone();
                let on = recording.with(|r| r.as_ref() == Some(&id));
                let small = |name: &str, label: &'static str| {
                    let label = tr(label);
                    let named = format!("{label}: {}", c.label);
                    ui::button(SharedString::from(format!("keymap-{name}-{id}")), label, Variant::Ghost)
                        .aria_label(named)
                        .flex_none()
                };
                let badges = shown.iter().map(|k| {
                    div()
                        .px_2()
                        .rounded(t.corner(4.))
                        .border_1()
                        .border_color(t.border)
                        .bg(t.surface)
                        .text_size(t.scaled(13.))
                        .child(k.clone())
                });
                let row = ui::row()
                    .min_h(t.scaled(34.))
                    .flex_wrap()
                    .child(div().flex_1().min_w(px(120.)).text_size(t.scaled(14.)).child(c.label.clone()))
                    .children(badges)
                    .map(|row| {
                        if on {
                            let waiting = small("waiting", "Press the new keys…")
                                .border_color(t.accent)
                                .on_mouse_down_out(move |_, _, _| stop())
                                .on_click(move |_, _, _| stop());
                            return row.child(waiting);
                        }
                        let (start_id, clear_id, reset_id) = (id.clone(), id.clone(), id.clone());
                        row.child(
                            small("change", if keys.is_empty() { "Add" } else { "Change" })
                                .on_click(move |_, window, _| start(start_id.clone(), window)),
                        )
                        .when(!keys.is_empty(), |row| {
                            row.child(small("remove", "Remove").on_click(move |_, _, _| {
                                change(&|| {
                                    let _ = set(&clear_id, &[]);
                                });
                            }))
                        })
                        .when(changed, |row| {
                            row.child(
                                small("reset", "Reset").on_click(move |_, _, _| change(&|| reset(&reset_id))),
                            )
                        })
                    });
                rows.push(row.into_any_element());
                let note = |text: SharedString| {
                    div()
                        .id(SharedString::from(format!("keymap-note-{id}")))
                        .role(Role::Alert)
                        .aria_label(text.clone())
                        .text_size(t.scaled(13.))
                        .child(text)
                };
                if let Some(Taken { keys, by, .. }) = taken.get().filter(|x| x.id == id) {
                    let others: Vec<SharedString> = by.iter().map(label_of).collect();
                    let text = tr_with(
                        "{keys} already runs {command}.",
                        &[("keys", &format_keys(&keys)), ("command", &others.join(", "))],
                    );
                    let (id, all) = (id.clone(), taken.get());
                    let keep = keys.clone();
                    rows.push(
                        ui::row()
                            .flex_wrap()
                            .pb_2()
                            .child(note(text))
                            .child(small("take", "Use it here instead").on_click(move |_, _, _| {
                                if let Some(all) = &all {
                                    take(all);
                                }
                            }))
                            .child(small("both", "Use it for both").on_click(move |_, _, _| give(&id, &keep)))
                            .child(small("cancel", "Cancel").on_click(move |_, _, _| taken.set(None)))
                            .into_any_element(),
                    );
                }
                if let Some((_, why)) = problem.get().filter(|(at, _)| *at == c.id) {
                    rows.push(note(why.into()).pb_2().text_color(t.danger).into_any_element());
                }
                if changed && keys.iter().any(|k| taken_by_system(k)) {
                    let text = tr("The system may keep these keys for itself.");
                    rows.push(note(text).pb_2().text_color(t.muted).into_any_element());
                }
            }
            let none = rows.is_empty();
            let can_undo = before.with(|b| !b.is_empty());
            let any_changed = changes().with(|c| !c.is_empty());
            div()
                .size_full()
                .flex()
                .flex_col()
                .gap_2()
                .text_color(t.text)
                .child(
                    ui::row()
                        .flex_none()
                        .child(
                            div().debug_selector(|| "keymap-search".into()).flex_1().min_w_0().child(
                                crate::text_input(query).placeholder(tr("Find a command or its keys")),
                            ),
                        )
                        .when(can_undo, |row| {
                            row.child(ui::button("keymap-undo", tr("Undo"), Variant::Ghost).on_click(
                                move |_, _, _| {
                                    let Some(old) = before.with_untracked(|b| b.last().cloned()) else {
                                        return;
                                    };
                                    ripplet_reactive::batch(|| {
                                        before.update(|b| {
                                            b.pop();
                                        });
                                        taken.set(None);
                                        problem.set(None);
                                        changes().set(old);
                                    });
                                },
                            ))
                        })
                        .when(any_changed, |row| {
                            row.child(
                                ui::button("keymap-reset-all", tr("Reset all"), Variant::Ghost)
                                    .on_click(move |_, _, _| change(&reset_all)),
                            )
                        }),
                )
                .child(
                    div()
                        .id("keymap-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .children(rows)
                        .when(none, |d| d.child(ui::muted(tr("No matching commands")))),
                )
        }
    })
}
