//! Keyboard shortcuts without action types or keymaps.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # fn main() {
//! component(|| {
//! #     let palette_open = signal(false);
//! #     let help = signal(false);
//!     shortcut("mod-k", move |_, _| palette_open.set(true)); // cmd-k on macOS, ctrl-k elsewhere
//!     shortcut("?", move |_, _| help.set(true));             // ignored while typing in a text input
//!     move |_, _| div()
//! });
//! # }
//! ```
//!
//! A shortcut lives as long as the component (or scope) that registered it.
//! When several match, the most recently registered one wins, so a dialog's
//! `escape` overrides the page's.
//!
//! It works in the window its component is in. One registered outside every
//! window works in all of them, and so does a command with
//! [`in_every_window`](crate::Command::in_every_window).
//!
//! Key names follow GPUI: `a`..`z`, `0`..`9`, `enter`, `escape`, `tab`,
//! `backspace`, `delete`, `up`, `down`, `left`, `right`, `home`, `end`,
//! `pageup`, `pagedown`, `space`, `f1`..`f12`, and punctuation like `/` or `?`.
//! Modifiers: `mod` (cmd on macOS, ctrl elsewhere), `cmd`/`super`, `ctrl`,
//! `alt`/`option`, `shift`, `fn`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{App, Keystroke, SharedString, Window, WindowId};
use ripplet_reactive::on_cleanup;

pub(crate) type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct Chord {
    ctrl: bool,
    alt: bool,
    shift: bool,
    platform: bool,
    function: bool,
    key: String,
}

impl Chord {
    pub(crate) fn parse(spec: &str) -> Result<Chord, String> {
        let spec = spec.trim().to_lowercase();
        // A trailing "-" key: "ctrl--".
        let (mods, key) = match spec.strip_suffix("--") {
            Some(m) => (m, "-".to_string()),
            None => match spec.rsplit_once('-') {
                Some((m, k)) if !k.is_empty() => (m, k.to_string()),
                _ => ("", spec.clone()),
            },
        };
        let mut chord = Chord { key, ..Default::default() };
        for m in mods.split('-').filter(|m| !m.is_empty()) {
            match m {
                "mod" | "secondary" => {
                    if cfg!(target_os = "macos") {
                        chord.platform = true
                    } else {
                        chord.ctrl = true
                    }
                }
                "cmd" | "super" | "win" | "meta" => chord.platform = true,
                "ctrl" | "control" => chord.ctrl = true,
                "alt" | "option" | "opt" => chord.alt = true,
                "shift" => chord.shift = true,
                "fn" => chord.function = true,
                other => return Err(format!("unknown modifier `{other}` in shortcut `{spec}`")),
            }
        }
        if chord.key.is_empty() {
            return Err(format!("shortcut `{spec}` has no key"));
        }
        Ok(chord)
    }

    /// The chord of a key press, which then [`matches`](Self::matches) it.
    pub(crate) fn of(k: &Keystroke) -> Chord {
        let m = &k.modifiers;
        let mut chord = Chord {
            ctrl: m.control,
            alt: m.alt,
            shift: m.shift,
            platform: m.platform,
            function: m.function,
            key: if k.key == " " { "space".into() } else { k.key.to_lowercase() },
        };
        // Shift and / is `?`, wherever that key is.
        let typed = k.key_char.as_deref().unwrap_or_default().to_lowercase();
        let mut chars = typed.chars();
        if let (true, Some(c), None) = (m.shift && chord.is_plain(), chars.next(), chars.next())
            && !c.is_alphanumeric()
            && !c.is_whitespace()
            && !c.is_control()
        {
            (chord.shift, chord.key) = (false, typed);
        }
        chord
    }

    /// Whether it is needed to use the app with the keyboard at all.
    pub(crate) fn moves_the_keyboard(&self) -> bool {
        const KEYS: [&str; 8] = ["tab", "escape", "enter", "space", "up", "down", "left", "right"];
        self.is_plain() && KEYS.contains(&self.key.as_str())
    }

    /// Whether the system usually keeps it for itself.
    pub(crate) fn is_the_systems(&self) -> bool {
        let key = self.key.as_str();
        if cfg!(target_os = "macos") {
            return self.platform && (key == "tab" || key == "space")
                || self.platform && self.shift && ["3", "4", "5"].contains(&key)
                || self.ctrl && ["up", "down", "left", "right"].contains(&key);
        }
        self.platform
            || self.alt && ["tab", "f4", "escape", "space"].contains(&key)
            || self.ctrl && self.alt && key == "delete"
    }

    /// True for chords that type text when no modifier is held (`?`, `j`).
    fn is_plain(&self) -> bool {
        !(self.ctrl || self.alt || self.platform || self.function)
    }

    pub(crate) fn matches(&self, k: &Keystroke) -> bool {
        let m = &k.modifiers;
        if (m.control, m.alt, m.platform, m.function) != (self.ctrl, self.alt, self.platform, self.function) {
            return false;
        }
        let key = k.key.to_lowercase();
        let typed = k.key_char.as_deref().map(str::to_lowercase);
        let punctuation = self.key.chars().count() == 1 && !self.key.chars().all(char::is_alphanumeric);
        if punctuation && !self.shift {
            // "?" is shift-/ on most layouts: compare the produced character, ignore shift.
            key == self.key || typed.as_deref() == Some(self.key.as_str())
        } else {
            m.shift == self.shift && (key == self.key || (key == " " && self.key == "space"))
        }
    }
}

/// In the syntax [`Chord::parse`] reads.
impl std::fmt::Display for Chord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mac = cfg!(target_os = "macos");
        let modifiers = [
            (self.ctrl, if mac { "ctrl" } else { "mod" }),
            (self.platform, if mac { "mod" } else { "super" }),
            (self.alt, "alt"),
            (self.shift, "shift"),
            (self.function, "fn"),
        ];
        for (_, name) in modifiers.iter().filter(|(held, _)| *held) {
            write!(f, "{name}-")?;
        }
        f.write_str(&self.key)
    }
}

/// How a shortcut behaves while a text field has focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextPolicy {
    /// Plain keys (`?`, `j`, `enter`) go to the field; chords with modifiers run.
    Default,
    /// Always goes to the field (`mod-z` undoes typing, not the app).
    Yield,
    /// Runs even over the field: list navigation inside a palette.
    Override,
}

struct Entry {
    id: u64,
    /// The only window it works in; none is every window.
    window: Option<WindowId>,
    keys: Keys,
    enabled: Option<Rc<dyn Fn() -> bool>>,
    text: TextPolicy,
    handler: Handler,
}

/// What runs a shortcut.
pub(crate) enum Keys {
    /// Always this.
    Fixed(Chord),
    /// A command's: its own, unless the user gave it others.
    Command(SharedString, Vec<Chord>),
}

impl Entry {
    /// Whether `key` runs it, in a text field (`typing`) or elsewhere.
    fn runs_on(&self, key: &Keystroke, typing: bool) -> bool {
        let wants = |chord: &Chord| {
            let reaches = !typing
                || match self.text {
                    TextPolicy::Override => true,
                    TextPolicy::Yield => false,
                    TextPolicy::Default => !chord.is_plain() || chord.key == "escape",
                };
            reaches && chord.matches(key)
        };
        match &self.keys {
            Keys::Fixed(chord) => wants(chord),
            Keys::Command(id, own) => match crate::keymap::changed_chords(id) {
                Some(changed) => changed.iter().any(wants),
                None => own.iter().any(wants),
            },
        }
    }
}

thread_local! {
    static REGISTRY: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
    static NEXT_ID: Cell<u64> = const { Cell::new(0) };
}

fn register(keys: &str, enabled: Option<Rc<dyn Fn() -> bool>>, handler: Handler) {
    let chord = Chord::parse(keys).unwrap_or_else(|e| panic!("ripplet: {e}"));
    register_entry(chord, enabled, TextPolicy::Default, crate::here::of_scope(), handler)
}

pub(crate) fn register_entry(
    chord: Chord,
    enabled: Option<Rc<dyn Fn() -> bool>>,
    text: TextPolicy,
    window: Option<WindowId>,
    handler: Handler,
) {
    register_keys(Keys::Fixed(chord), enabled, text, window, handler);
}

pub(crate) fn register_keys(
    keys: Keys,
    enabled: Option<Rc<dyn Fn() -> bool>>,
    text: TextPolicy,
    window: Option<WindowId>,
    handler: Handler,
) {
    let id = NEXT_ID.with(|n| {
        n.set(n.get() + 1);
        n.get()
    });
    REGISTRY.with(|r| r.borrow_mut().push(Entry { id, window, keys, enabled, text, handler }));
    on_cleanup(move || {
        let _ = REGISTRY.try_with(|r| r.borrow_mut().retain(|e| e.id != id));
    });
}

/// Registers a shortcut for the lifetime of the current component/scope.
/// Panics on an invalid key spec (a programming error).
pub fn shortcut(keys: &str, handler: impl Fn(&mut Window, &mut App) + 'static) {
    register(keys, None, Rc::new(handler))
}

/// Like [`shortcut`], but only active while `enabled()` is true (e.g. while a
/// dialog is open); otherwise the key passes through to other handlers.
pub fn shortcut_when(
    keys: &str,
    enabled: impl Fn() -> bool + 'static,
    handler: impl Fn(&mut Window, &mut App) + 'static,
) {
    register(keys, Some(Rc::new(enabled)), Rc::new(handler))
}

/// Like [`shortcut_when`], but it also takes plain keys away from the text
/// field that is being typed in, which otherwise come first. Use it for a list
/// under a field, where Up and Down move in the list:
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # fn list() {
/// let open = signal(true);
/// let marked = signal(0usize);
/// shortcut_while_typing("down", move || open.get(), move |_, _| marked.update(|i| *i += 1));
/// # }
/// ```
pub fn shortcut_while_typing(
    keys: &str,
    enabled: impl Fn() -> bool + 'static,
    handler: impl Fn(&mut Window, &mut App) + 'static,
) {
    let chord = Chord::parse(keys).unwrap_or_else(|e| panic!("ripplet: {e}"));
    let enabled: Rc<dyn Fn() -> bool> = Rc::new(enabled);
    register_entry(chord, Some(enabled), TextPolicy::Override, crate::here::of_scope(), Rc::new(handler));
}

/// Like [`shortcut_when`], for what the library itself binds: any shortcut of
/// the app for the same keys comes first.
pub(crate) fn library_shortcut(
    keys: &str,
    enabled: impl Fn() -> bool + 'static,
    handler: impl Fn(&mut Window, &mut App) + 'static,
) {
    shortcut_when(keys, enabled, handler);
    // They are looked through from the newest: make it the oldest.
    REGISTRY.with(|r| r.borrow_mut().rotate_right(1));
}

/// Installed by [`crate::init`].
pub(crate) fn install(cx: &mut App) {
    cx.intercept_keystrokes(|event, window, cx| {
        let here = window.window_handle().window_id();
        if crate::keymap::hears(&event.keystroke, here) {
            cx.stop_propagation();
            return;
        }
        let within = |context: &str| event.context_stack.iter().any(|c| c.contains(context));
        let typing = within(crate::input::KEY_CONTEXT)
            || (within(crate::input::READING_CONTEXT) && crate::input::reading_uses(&event.keystroke));
        // A field that wants Escape comes before the dialog around it.
        let escape = event.keystroke.key == "escape" && !event.keystroke.modifiers.modified();
        if typing && escape && crate::focus::cancel_editor(window, cx) {
            cx.stop_propagation();
            return;
        }
        let candidates: Vec<_> = REGISTRY.with(|r| {
            r.borrow()
                .iter()
                .rev()
                .filter(|e| e.window.is_none_or(|w| w == here))
                .filter(|e| e.runs_on(&event.keystroke, typing))
                .map(|e| (e.enabled.clone(), e.handler.clone()))
                .collect()
        });
        // Outside the registry's borrow: `enabled` is app code.
        let active = candidates.into_iter().find(|(enabled, _)| {
            crate::here::acting_in(here, || {
                ripplet_reactive::untrack(|| enabled.as_ref().is_none_or(|f| f()))
            })
        });
        if let Some((_, handler)) = active {
            crate::here::acting_in(here, || handler(window, cx));
            cx.stop_propagation();
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ks(s: &str) -> Keystroke {
        Keystroke::parse(Box::leak(s.to_string().into_boxed_str())).unwrap()
    }

    #[test]
    fn parses_and_matches_chords() {
        let c = Chord::parse("ctrl-shift-p").unwrap();
        assert!(c.matches(&ks("ctrl-shift-p")));
        assert!(!c.matches(&ks("ctrl-p")));
        assert!(Chord::parse("escape").unwrap().matches(&ks("escape")));
        assert!(Chord::parse("ctrl--").unwrap().matches(&ks("ctrl--")));
        assert!(Chord::parse("hyper-k").is_err());
        for keys in ["ctrl-shift-p", "escape", "ctrl--", "shift-a", "alt-f4", "space", "cmd-ctrl-alt-shift-/"]
        {
            let chord = Chord::of(&ks(keys));
            assert!(chord.matches(&ks(keys)), "{keys}");
            assert_eq!(Chord::parse(&chord.to_string()), Ok(chord), "{keys}");
        }
        let question = Keystroke { key: "/".into(), key_char: Some("?".into()), ..ks("shift-/") };
        assert_eq!(Chord::of(&question).to_string(), "?");
        assert!(Chord::parse("?").unwrap().matches(&question));
        let m = Chord::parse("mod-k").unwrap();
        assert!(m.matches(&ks(if cfg!(target_os = "macos") { "cmd-k" } else { "ctrl-k" })));
    }
}
