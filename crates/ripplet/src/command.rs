//! Commands: define an action once, and get its menu item, keyboard
//! shortcut, command-palette entry, undo step and automation (CLI, JSON
//! lines and MCP, see [`crate::automation`]) from that one definition.
//!
//! ```no_run
//! # use ripplet::command::Value;
//! # use ripplet::prelude::*;
//! # #[derive(Clone)]
//! # struct Layer {
//! #     name: String,
//! # }
//! # #[derive(Clone)]
//! # struct Doc {
//! #     layers: Vec<Layer>,
//! # }
//! # impl Doc {
//! #     fn add_layer(&mut self) {}
//! # }
//! # fn main() {
//! # let doc = store(Doc { layers: Vec::new() });
//! # let history = UndoHistory::new();
//! component(move || {
//!     command::register(
//!         Command::new("layer.add", "Add layer")
//!             .category("Layer")
//!             .keys("mod-shift-n")
//!             .undoable(history)
//!             .run(move || doc.update(|d| d.add_layer())),
//!     );
//!     command::register(
//!         Command::new("layer.rename", "Rename layer")
//!             .param(Param::integer("index", "Which layer"))
//!             .param(Param::string("name", "Its new name"))
//!             .enabled_when(move || doc.with(|d| !d.layers.is_empty()))
//!             .run_with(move |args| {
//!                 let (index, name): (usize, String) = (args.get("index")?, args.get("name")?);
//!                 doc.update(|d| d.layers[index].name = name);
//!                 Ok(Value::Null)
//!             }),
//!     );
//!     move |_, _| div().child(menu_bar()) // menus: command::menu_item("layer.add")
//! });
//! # }
//! ```
//!
//! A command lives as long as the component (or scope) that registered it.
//! When two registered commands share an id, the newer one wins, so a
//! focused editor can override an app-wide `edit.copy`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::SharedString;
use ripplet_reactive::{Root, Signal, on_cleanup, signal, untrack};
use serde::Serialize;
use serde::de::DeserializeOwned;
/// Build JSON results and arguments: `json!({ "id": 3 })`.
pub use serde_json::{Value, json};

use crate::history::UndoHistory;
use crate::i18n::tr;
use crate::menu::MenuItem;
use crate::shortcut::{self, Chord, TextPolicy};

/// What a command returns: a JSON value for automation clients (often
/// `Value::Null`), or an error message.
pub type CommandResult = Result<Value, String>;

type Handler = Rc<dyn Fn(&Args) -> CommandResult>;

/// An action with an id, a label and a handler. Build it, then
/// [`register`] it.
#[derive(Clone)]
pub struct Command {
    id: SharedString,
    label: SharedString,
    category: Option<SharedString>,
    description: Option<SharedString>,
    keys: Option<SharedString>,
    /// More shortcuts for the same command, not shown in menus.
    also_keys: Vec<SharedString>,
    params: Vec<Param>,
    enabled: Option<Rc<dyn Fn() -> bool>>,
    history: Option<UndoHistory>,
    in_palette: bool,
    automatable: bool,
    yields_to_text: bool,
    every_window: bool,
    handler: Option<Handler>,
}

impl Command {
    /// `id` is stable and machine-facing (`"file.save"`); `label` is what
    /// people see (`"Save"`).
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Command {
            id: id.into(),
            label: label.into(),
            category: None,
            description: None,
            keys: None,
            also_keys: Vec::new(),
            params: Vec::new(),
            enabled: None,
            history: None,
            in_palette: true,
            automatable: true,
            yields_to_text: false,
            every_window: false,
            handler: None,
        }
    }

    /// Groups the command in the palette ("File", "Layer"…).
    pub fn category(mut self, category: impl Into<SharedString>) -> Self {
        self.category = Some(category.into());
        self
    }

    /// One sentence for the palette and for automation clients.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Keyboard shortcut, in [`crate::shortcut`] syntax (`"mod-s"`). People can
    /// change it if the app lets them: see [`crate::keymap`].
    pub fn keys(mut self, keys: impl Into<SharedString>) -> Self {
        self.keys = Some(keys.into());
        self
    }

    /// Another shortcut for the command, besides [`keys`](Self::keys): it
    /// runs the command too, but menus and the palette show only the main
    /// one. For keypad keys (`"mod-add"` next to `"mod-="`) and
    /// alternatives such as `"mod-y"` for Redo.
    pub fn also_keys(mut self, keys: impl Into<SharedString>) -> Self {
        self.also_keys.push(keys.into());
        self
    }

    /// An argument the handler reads with [`Args::get`]. Commands with a
    /// required parameter are left out of the palette, which has no way to
    /// ask for one.
    pub fn param(mut self, param: Param) -> Self {
        self.params.push(param);
        self
    }

    /// Only runnable while `enabled()` is true. Menus grey the command out,
    /// shortcuts pass through, automation gets an error. Reactive.
    pub fn enabled_when(mut self, enabled: impl Fn() -> bool + 'static) -> Self {
        self.enabled = Some(Rc::new(enabled));
        self
    }

    /// Records each run as one undo step in `history`, labelled with the
    /// command's label (see [`UndoHistory::transact`]).
    pub fn undoable(mut self, history: UndoHistory) -> Self {
        self.history = Some(history);
        self
    }

    /// Leaves the command out of the command palette.
    pub fn hide_from_palette(mut self) -> Self {
        self.in_palette = false;
        self
    }

    /// Leaves the command out of automation (CLI, JSON lines, MCP).
    pub fn no_automation(mut self) -> Self {
        self.automatable = false;
        self
    }

    /// The shortcut does nothing while a text field has focus, so the field
    /// keeps its own meaning for the keys (`mod-z`, `mod-c`, `mod-a`…).
    pub fn yield_to_text_input(mut self) -> Self {
        self.yields_to_text = true;
        self
    }

    /// The shortcut works in all of the app's windows, not only in the one
    /// the command is registered in. For Quit, say.
    pub fn in_every_window(mut self) -> Self {
        self.every_window = true;
        self
    }

    /// The handler, for commands without arguments or a result.
    pub fn run(self, action: impl Fn() + 'static) -> Self {
        self.run_with(move |_| {
            action();
            Ok(Value::Null)
        })
    }

    /// The handler, with arguments and a result for automation clients.
    pub fn run_with(mut self, handler: impl Fn(&Args) -> CommandResult + 'static) -> Self {
        self.handler = Some(Rc::new(handler));
        self
    }

    /// The keys it was made with.
    fn own_keys(&self) -> impl Iterator<Item = &SharedString> {
        self.keys.iter().chain(&self.also_keys)
    }

    /// The keys to show for it: its own, or what the user changed them to.
    fn shown_keys(&self) -> Option<SharedString> {
        match crate::keymap::changed_keys(&self.id) {
            Some(changed) => changed.into_iter().next(),
            None => self.keys.clone(),
        }
    }

    fn is_enabled(&self) -> bool {
        self.enabled.as_ref().is_none_or(|f| f())
    }

    fn info(&self) -> CommandInfo {
        CommandInfo {
            id: self.id.clone(),
            label: tr(self.label.clone()),
            category: self.category.clone().map(tr),
            description: self.description.clone().map(tr),
            keys: self.shown_keys().map(|k| format_keys(&k).into()),
            params: self.params.clone(),
            enabled: self.is_enabled(),
            in_palette: self.in_palette && self.params.iter().all(|p| !p.required),
            automatable: self.automatable,
        }
    }
}

/// The type of a [`Param`], used to validate arguments and to describe
/// them to automation clients (as JSON Schema).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ParamKind {
    /// Text.
    String,
    /// Any number.
    Number,
    /// A whole number.
    Integer,
    /// `true` or `false`.
    Boolean,
    /// Any JSON value.
    Json,
}

impl ParamKind {
    fn json_type(self) -> Option<&'static str> {
        match self {
            ParamKind::String => Some("string"),
            ParamKind::Number => Some("number"),
            ParamKind::Integer => Some("integer"),
            ParamKind::Boolean => Some("boolean"),
            ParamKind::Json => None,
        }
    }

    fn accepts(self, v: &Value) -> bool {
        match self {
            ParamKind::String => v.is_string(),
            ParamKind::Number => v.is_number(),
            ParamKind::Integer => v.is_i64() || v.is_u64(),
            ParamKind::Boolean => v.is_boolean(),
            ParamKind::Json => true,
        }
    }
}

/// A named argument of a [`Command`]. Required unless made
/// [`optional`](Param::optional).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Param {
    /// The argument's name in [`Args`] and in automation schemas.
    pub name: SharedString,
    /// What values it accepts.
    pub kind: ParamKind,
    /// Shown to automation clients (and in the palette's parameter prompt).
    pub description: SharedString,
    /// Whether a run without it is refused.
    pub required: bool,
}

impl Param {
    /// A required parameter of `kind`.
    pub fn new(name: impl Into<SharedString>, kind: ParamKind, description: impl Into<SharedString>) -> Self {
        Param { name: name.into(), kind, description: description.into(), required: true }
    }
    /// A required text parameter.
    pub fn string(name: impl Into<SharedString>, description: impl Into<SharedString>) -> Self {
        Self::new(name, ParamKind::String, description)
    }
    /// A required number parameter.
    pub fn number(name: impl Into<SharedString>, description: impl Into<SharedString>) -> Self {
        Self::new(name, ParamKind::Number, description)
    }
    /// A required whole-number parameter.
    pub fn integer(name: impl Into<SharedString>, description: impl Into<SharedString>) -> Self {
        Self::new(name, ParamKind::Integer, description)
    }
    /// A required `true`/`false` parameter.
    pub fn boolean(name: impl Into<SharedString>, description: impl Into<SharedString>) -> Self {
        Self::new(name, ParamKind::Boolean, description)
    }
    /// A required parameter taking any JSON value.
    pub fn json(name: impl Into<SharedString>, description: impl Into<SharedString>) -> Self {
        Self::new(name, ParamKind::Json, description)
    }
    /// Makes the parameter optional.
    pub fn optional(mut self) -> Self {
        self.required = false;
        self
    }
}

/// Arguments to a command: a JSON object.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Args(serde_json::Map<String, Value>);

impl Args {
    /// No arguments; add them with [`with`](Self::with).
    pub fn new() -> Self {
        Args::default()
    }

    /// From a JSON object (`null` counts as no arguments).
    pub fn from_value(value: Value) -> Result<Self, String> {
        match value {
            Value::Object(map) => Ok(Args(map)),
            Value::Null => Ok(Args::default()),
            other => Err(format!("arguments must be a JSON object, got {other}")),
        }
    }

    /// Adds an argument; for calling commands from code.
    pub fn with(mut self, name: &str, value: impl Serialize) -> Self {
        self.0.insert(name.to_owned(), serde_json::to_value(value).unwrap_or(Value::Null));
        self
    }

    /// A required argument, converted to `T`.
    pub fn get<T: DeserializeOwned>(&self, name: &str) -> Result<T, String> {
        self.opt(name)?.ok_or_else(|| format!("missing argument `{name}`"))
    }

    /// An optional argument, converted to `T`.
    pub fn opt<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>, String> {
        match self.0.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => T::deserialize(v).map(Some).map_err(|e| format!("argument `{name}`: {e}")),
        }
    }

    /// All arguments.
    pub fn as_map(&self) -> &serde_json::Map<String, Value> {
        &self.0
    }
}

/// A registered command, as listed by [`commands`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct CommandInfo {
    /// The command's unique id, such as `file.save`.
    pub id: SharedString,
    /// The label shown in menus and the palette.
    pub label: SharedString,
    /// The group shown in the palette, such as `File`.
    pub category: Option<SharedString>,
    /// A longer explanation, for the palette and automation clients.
    pub description: Option<SharedString>,
    /// The shortcut for display: `Ctrl+Shift+S`, or `⇧⌘S` on macOS.
    pub keys: Option<SharedString>,
    /// The arguments it takes.
    pub params: Vec<Param>,
    /// Whether it can run now (its `enabled_when`).
    pub enabled: bool,
    /// Shown in the command palette.
    pub in_palette: bool,
    /// Offered to automation clients.
    pub automatable: bool,
}

impl CommandInfo {
    /// The parameters as a JSON Schema object, for automation clients.
    pub fn input_schema(&self) -> Value {
        let mut properties = serde_json::Map::new();
        for p in &self.params {
            let mut prop = serde_json::Map::new();
            if let Some(t) = p.kind.json_type() {
                prop.insert("type".into(), t.into());
            }
            prop.insert("description".into(), p.description.to_string().into());
            properties.insert(p.name.to_string(), Value::Object(prop));
        }
        let required: Vec<Value> =
            self.params.iter().filter(|p| p.required).map(|p| p.name.to_string().into()).collect();
        serde_json::json!({ "type": "object", "properties": properties, "required": required })
    }
}

// ---------------------------------------------------------------------------
// Registry
// ---------------------------------------------------------------------------

struct Entry {
    serial: u64,
    window: Option<gpui::WindowId>,
    command: Command,
}

thread_local! {
    static REGISTRY: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
    static SERIAL: Cell<u64> = const { Cell::new(0) };
    static AUTOMATED: Cell<bool> = const { Cell::new(false) };
    static REVISION: Cell<Option<Signal<u64>>> = const { Cell::new(None) };
}

/// Bumped whenever a command is registered or removed.
fn revision() -> Signal<u64> {
    REVISION.with(|r| match r.get() {
        Some(s) => s,
        None => {
            let (root, s) = Root::new(|| signal(0u64));
            std::mem::forget(root); // app-lifetime
            r.set(Some(s));
            s
        }
    })
}

fn bump() {
    let r = revision();
    untrack(|| r.update(|n| *n += 1));
}

/// Registers `command` for the lifetime of the current component or scope,
/// with its shortcut. Panics on an invalid shortcut or a missing handler
/// (programming errors).
#[track_caller]
pub fn register(command: Command) {
    assert!(
        command.handler.is_some(),
        "ripplet: command `{}` has no handler (call .run or .run_with)",
        command.id
    );
    let own = command
        .own_keys()
        .map(|keys| Chord::parse(keys).unwrap_or_else(|e| panic!("ripplet: command `{}`: {e}", command.id)));
    let own = own.collect();
    let id = command.id.clone();
    let enabled = command.enabled.clone();
    // Also without keys: the user may give it some.
    shortcut::register_keys(
        shortcut::Keys::Command(id.clone(), own),
        Some(Rc::new(move || enabled.as_ref().is_none_or(|f| f()))),
        if command.yields_to_text { TextPolicy::Yield } else { TextPolicy::Default },
        crate::here::of_scope().filter(|_| !command.every_window),
        Rc::new(move |_, _| report(run(&id, Args::new()))),
    );
    let serial = SERIAL.with(|s| {
        s.set(s.get() + 1);
        s.get()
    });
    REGISTRY.with(|r| r.borrow_mut().push(Entry { serial, window: crate::here::of_scope(), command }));
    bump();
    on_cleanup(move || {
        let removed = REGISTRY.try_with(|r| r.borrow_mut().retain(|e| e.serial != serial)).is_ok();
        if removed {
            bump();
        }
    });
}

/// The newest command `id`: the one of the window the user is in, if that has
/// one.
fn find(id: &str) -> Option<Command> {
    let here = crate::here::current();
    REGISTRY.with(|r| {
        let r = r.borrow();
        let named = || r.iter().rev().filter(|e| e.command.id == id);
        named()
            .find(|e| here.is_some() && e.window == here)
            .or_else(|| named().next())
            .map(|e| e.command.clone())
    })
}

thread_local! {
    /// Other names commands are found by, by id.
    static OTHER_NAMES: RefCell<std::collections::HashMap<SharedString, Vec<SharedString>>> = RefCell::default();
}

/// Lets the palette also find the command `id` by `name`: what people may
/// call it, or what a button that runs it says. The palette still shows the
/// command's label.
///
/// ```
/// ripplet::command::also_called("document.optimize", "Compress");
/// ```
pub fn also_called(id: impl Into<SharedString>, name: impl Into<SharedString>) {
    let name = name.into();
    OTHER_NAMES.with(|n| {
        let mut n = n.borrow_mut();
        let names = n.entry(id.into()).or_default();
        if !names.contains(&name) {
            names.push(name);
        }
    });
}

/// The names given to `id` with [`also_called`].
pub(crate) fn other_names(id: &SharedString) -> Vec<SharedString> {
    OTHER_NAMES.with(|n| n.borrow().get(id).cloned().unwrap_or_default())
}

/// Whether a command with this id is registered.
pub fn is_registered(id: &str) -> bool {
    revision().get();
    find(id).is_some()
}

/// Whether the command `id` exists and is enabled now (tracked: reading it in
/// a render re-renders when that changes). For input that should do nothing,
/// rather than report an error, when the command can't run, such as a mouse
/// button bound to Undo.
pub fn is_enabled(id: &str) -> bool {
    revision().get();
    find(id).is_some_and(|c| c.is_enabled())
}

/// The keys the command `id` was made with. Reactive.
pub(crate) fn own_keys(id: &str) -> Vec<SharedString> {
    revision().get();
    find(id).map(|c| c.own_keys().cloned().collect()).unwrap_or_default()
}

/// Runs a registered command. Checks that it exists, is enabled and got its
/// required arguments of the right types.
pub fn run(id: &str, args: Args) -> CommandResult {
    let command = untrack(|| find(id)).ok_or_else(|| format!("no command `{id}`"))?;
    if !untrack(|| command.is_enabled()) {
        return Err(format!("`{}` is not available right now", tr(command.label.clone())));
    }
    for p in &command.params {
        match args.0.get(p.name.as_ref()) {
            None | Some(Value::Null) if p.required => return Err(format!("missing argument `{}`", p.name)),
            Some(v) if !v.is_null() && !p.kind.accepts(v) => {
                return Err(format!("argument `{}` should be {:?}, got {v}", p.name, p.kind));
            }
            _ => {}
        }
    }
    let handler = command.handler.clone().expect("checked on register");
    let _trace = crate::trace::command(id);
    crate::recorder::around(id, &args, || match command.history {
        Some(history) => {
            let mut result = Ok(Value::Null);
            history.transact(tr(command.label.clone()), || result = handler(&args));
            result
        }
        None => ripplet_reactive::batch(|| handler(&args)),
    })
}

/// Runs a command for automation (`--run`, JSON, MCP): inside it,
/// [`from_automation`] is true.
pub(crate) fn run_automated(id: &str, args: Args) -> CommandResult {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            AUTOMATED.with(|a| a.set(self.0));
        }
    }
    // As for one that doesn't exist.
    if !find(id).is_some_and(|c| c.info().automatable) {
        return Err(format!("no command `{id}`"));
    }
    let _reset = Reset(AUTOMATED.with(|a| a.replace(true)));
    run(id, args)
}

/// Whether the running command was started by automation (an agent over
/// MCP, JSON, or `--run`) rather than by a person. Commands use it to skip
/// what only makes sense for people, like opening a dialog.
pub fn from_automation() -> bool {
    AUTOMATED.with(|a| a.get())
}

/// Runs a command as if the user chose it (from a button, say): a failure
/// shows as an error toast instead of being returned.
pub fn trigger(id: &str, args: Args) {
    report(run(id, args));
}

/// Shows a failure from a command the user ran (menu, shortcut, palette).
pub(crate) fn report(result: CommandResult) {
    if let Err(e) = result {
        crate::overlay::toast::error(e);
    }
}

/// Every registered command, sorted by category and label. Of several with one
/// id it is the one [`run`] would take: that of the window the user is in, else
/// the newest. Reactive: re-runs when commands come and go, or when the
/// `enabled_when` conditions read change.
pub fn commands() -> Vec<CommandInfo> {
    revision().get();
    let ids: std::collections::HashSet<SharedString> =
        REGISTRY.with(|r| r.borrow().iter().map(|e| e.command.id.clone()).collect());
    let found: Vec<Command> = ids.iter().filter_map(|id| find(id)).collect();
    let mut infos: Vec<CommandInfo> = found.iter().map(Command::info).collect();
    infos.sort_by(|a, b| (&a.category, &a.label).cmp(&(&b.category, &b.label)));
    infos
}

/// A menu item for a registered command: its label, its shortcut as the
/// hint, greyed out while disabled, and running it when chosen. Use it in
/// [`crate::AppMenu`]s, [`crate::menu`]s and context menus.
pub fn menu_item(id: &str) -> MenuItem {
    revision().get();
    let Some(command) = find(id) else {
        return MenuItem::new(id.to_owned(), || {}).disabled(true);
    };
    let id = command.id.clone();
    let item = MenuItem::new(tr(command.label.clone()), move || report(run(&id, Args::new())))
        .disabled(!command.is_enabled());
    match command.shown_keys() {
        Some(keys) => item.keys(keys),
        None => item,
    }
}

/// A shortcut for display: `"mod-shift-s"` is `Ctrl+Shift+S`, or `⇧⌘S` on macOS.
pub fn format_keys(keys: &str) -> String {
    let mac = cfg!(target_os = "macos");
    let lower = keys.trim().to_lowercase();
    let (mods, key) = match lower.strip_suffix("--") {
        Some(m) => (m.to_owned(), "-".to_owned()),
        None => match lower.rsplit_once('-') {
            Some((m, k)) if !k.is_empty() => (m.to_owned(), k.to_owned()),
            _ => (String::new(), lower.clone()),
        },
    };
    let key = match key.as_str() {
        "enter" => if mac { "↩" } else { "Enter" }.to_owned(),
        "escape" => "Esc".to_owned(),
        "backspace" => if mac { "⌫" } else { "Backspace" }.to_owned(),
        "delete" => if mac { "⌦" } else { "Del" }.to_owned(),
        "space" => "Space".to_owned(),
        "tab" => "Tab".to_owned(),
        "up" => "↑".to_owned(),
        "down" => "↓".to_owned(),
        "left" => "←".to_owned(),
        "right" => "→".to_owned(),
        "pageup" => "PgUp".to_owned(),
        "pagedown" => "PgDn".to_owned(),
        k => {
            let mut c = k.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        }
    };
    let mut parts: Vec<&str> = Vec::new();
    // macOS order: ⌃⌥⇧⌘; elsewhere Ctrl+Alt+Shift+Super.
    let has = |m: &[&str]| mods.split('-').any(|x| m.contains(&x));
    let ctrl = has(&["ctrl", "control"]) || (!mac && has(&["mod", "secondary"]));
    let cmd = has(&["cmd", "super", "win", "meta"]) || (mac && has(&["mod", "secondary"]));
    if ctrl {
        parts.push(if mac { "⌃" } else { "Ctrl" });
    }
    if has(&["alt", "option", "opt"]) {
        parts.push(if mac { "⌥" } else { "Alt" });
    }
    if has(&["shift"]) {
        parts.push(if mac { "⇧" } else { "Shift" });
    }
    if cmd {
        parts.push(if mac { "⌘" } else { "Super" });
    }
    if mac {
        format!("{}{key}", parts.concat())
    } else {
        parts.push(&key);
        parts.join("+")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_enabled_follows_enabled_when_and_unknown_ids_are_disabled() {
        let can = ripplet_reactive::signal(false);
        register(Command::new("test.is-enabled", "T").enabled_when(move || can.get()).run(|| {}));
        assert!(!is_enabled("test.is-enabled"));
        can.set(true);
        assert!(is_enabled("test.is-enabled"));
        assert!(!is_enabled("test.no-such-command"));
    }

    #[test]
    fn formats_keys() {
        if cfg!(target_os = "macos") {
            assert_eq!(format_keys("mod-shift-s"), "⇧⌘S");
        } else {
            assert_eq!(format_keys("mod-shift-s"), "Ctrl+Shift+S");
            assert_eq!(format_keys("alt-left"), "Alt+←");
            assert_eq!(format_keys("ctrl--"), "Ctrl+-");
            assert_eq!(format_keys("f2"), "F2");
        }
    }

    #[test]
    fn args_convert_and_report_errors() {
        let args = Args::from_value(serde_json::json!({"n": 3, "s": "x"})).unwrap();
        assert_eq!(args.get::<u32>("n"), Ok(3));
        assert_eq!(args.opt::<String>("missing"), Ok(None));
        assert!(args.get::<String>("n").unwrap_err().contains("argument `n`"));
        assert!(Args::from_value(serde_json::json!([1])).is_err());
        assert_eq!(Args::from_value(Value::Null), Ok(Args::new()));
    }

    #[test]
    fn schema_lists_params() {
        let info = Command::new("a", "A")
            .param(Param::integer("n", "count"))
            .param(Param::json("x", "anything").optional())
            .run(|| {})
            .info();
        assert_eq!(
            info.input_schema(),
            serde_json::json!({
                "type": "object",
                "properties": {"n": {"type": "integer", "description": "count"}, "x": {"description": "anything"}},
                "required": ["n"],
            })
        );
        assert!(!info.in_palette, "a required param keeps it out of the palette");
    }
}
