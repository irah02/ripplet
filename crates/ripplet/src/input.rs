//! Text fields bound to a `Signal<String>`: single-line [`text_input`] and
//! multi-line, wrapping [`text_area`].
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # fn save(_: String) {}
//! # fn main() {
//! # let notes = signal(String::new());
//! let name = signal(String::new());
//! // in render:
//! text_input(name).placeholder("Your name").on_submit(move |text| save(text));
//! text_area(notes).rows(3, 10).placeholder("Notes");
//! # }
//! ```
//!
//! Both share one editor: grapheme-aware cursor movement, word motions,
//! selection, undo/redo, IME composition and the clipboard. The editing logic
//! started from GPUI's reference `examples/input.rs`.

use std::ops::Range;
use std::panic::Location;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext, AvailableSpace, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Element,
    ElementId, ElementInputHandler, Entity, EntityInputHandler, FocusHandle, GlobalElementId, Hsla,
    InteractiveElement, IntoElement, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PaintQuad, ParentElement, Pixels, Point, ScrollEvent, SharedString,
    StatefulInteractiveElement, Style, Styled, TextRun, TextStyle, UTF16Selection, UnderlineStyle, Window,
    WrappedLine, actions, div, fill, point, px, relative, size,
};
use ripplet_reactive::{NodeId, Signal, owner_alive, signal};
use unicode_segmentation::UnicodeSegmentation;

use crate::component::Component;
use crate::ui::use_theme;

actions!(
    ripplet_input,
    [
        Backspace,
        Delete,
        DeleteWordLeft,
        DeleteWordRight,
        Left,
        Right,
        WordLeft,
        WordRight,
        Up,
        Down,
        SelectLeft,
        SelectRight,
        SelectWordLeft,
        SelectWordRight,
        SelectUp,
        SelectDown,
        SelectAll,
        Home,
        End,
        SelectHome,
        SelectEnd,
        DocStart,
        DocEnd,
        SelectDocStart,
        SelectDocEnd,
        PageUp,
        PageDown,
        SelectPageUp,
        SelectPageDown,
        Paste,
        Cut,
        Copy,
        Undo,
        Redo,
        Enter,
        Newline,
        Submit
    ]
);

pub(crate) const KEY_CONTEXT: &str = "RippletInput";
/// Text that can be selected but not changed: it leaves undo, Enter and the
/// app's plain keys to the app.
pub(crate) const READING_CONTEXT: &str = "RippletReading";

/// `cmd-` on macOS, `ctrl-` elsewhere (GPUI's `secondary-` needs OS info
/// that `KeyBinding::new` does not pass).
macro_rules! secondary {
    ($key:literal) => {
        if cfg!(target_os = "macos") { concat!("cmd-", $key) } else { concat!("ctrl-", $key) }
    };
}
/// The word-motion modifier: `alt-` on macOS, `ctrl-` elsewhere.
macro_rules! word {
    ($key:literal) => {
        if cfg!(target_os = "macos") { concat!("alt-", $key) } else { concat!("ctrl-", $key) }
    };
}
const BULLET: char = '•';
/// Consecutive typing (or deleting) within this window is one undo step.
const COALESCE: Duration = Duration::from_millis(1000);
const MAX_UNDO: usize = 200;

/// Registers the input key bindings. Called by [`crate::init`].
pub(crate) fn bind_keys(cx: &mut App) {
    let ctx = Some(KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, ctx),
        // Shift is often still down from the letter before.
        KeyBinding::new("shift-backspace", Backspace, ctx),
        KeyBinding::new("delete", Delete, ctx),
        KeyBinding::new(word!("backspace"), DeleteWordLeft, ctx),
        KeyBinding::new(word!("delete"), DeleteWordRight, ctx),
        KeyBinding::new(secondary!("v"), Paste, ctx),
        KeyBinding::new(secondary!("x"), Cut, ctx),
        KeyBinding::new(secondary!("z"), Undo, ctx),
        KeyBinding::new(secondary!("shift-z"), Redo, ctx),
        KeyBinding::new("enter", Enter, ctx),
        KeyBinding::new("shift-enter", Newline, ctx),
        KeyBinding::new(secondary!("enter"), Submit, ctx),
    ]);
    if cfg!(target_os = "macos") {
        cx.bind_keys([KeyBinding::new("cmd-backspace", DeleteToLineStartMac, ctx)]);
    } else {
        cx.bind_keys([
            KeyBinding::new("ctrl-y", Redo, ctx),
            KeyBinding::new("shift-insert", Paste, ctx),
            KeyBinding::new("shift-delete", Cut, ctx),
        ]);
    }
    for ctx in [KEY_CONTEXT, READING_CONTEXT] {
        bind_reading_keys(cx, Some(ctx));
    }
}

/// The keys that move, select and copy.
fn bind_reading_keys(cx: &mut App, ctx: Option<&str>) {
    cx.bind_keys([
        KeyBinding::new("left", Left, ctx),
        KeyBinding::new("right", Right, ctx),
        KeyBinding::new(word!("left"), WordLeft, ctx),
        KeyBinding::new(word!("right"), WordRight, ctx),
        KeyBinding::new("up", Up, ctx),
        KeyBinding::new("down", Down, ctx),
        KeyBinding::new("shift-left", SelectLeft, ctx),
        KeyBinding::new("shift-right", SelectRight, ctx),
        KeyBinding::new(word!("shift-left"), SelectWordLeft, ctx),
        KeyBinding::new(word!("shift-right"), SelectWordRight, ctx),
        KeyBinding::new("shift-up", SelectUp, ctx),
        KeyBinding::new("shift-down", SelectDown, ctx),
        KeyBinding::new("home", Home, ctx),
        KeyBinding::new("end", End, ctx),
        KeyBinding::new("shift-home", SelectHome, ctx),
        KeyBinding::new("shift-end", SelectEnd, ctx),
        KeyBinding::new(secondary!("home"), DocStart, ctx),
        KeyBinding::new(secondary!("end"), DocEnd, ctx),
        KeyBinding::new(secondary!("shift-home"), SelectDocStart, ctx),
        KeyBinding::new(secondary!("shift-end"), SelectDocEnd, ctx),
        KeyBinding::new("pageup", PageUp, ctx),
        KeyBinding::new("pagedown", PageDown, ctx),
        KeyBinding::new("shift-pageup", SelectPageUp, ctx),
        KeyBinding::new("shift-pagedown", SelectPageDown, ctx),
        KeyBinding::new(secondary!("a"), SelectAll, ctx),
        KeyBinding::new(secondary!("c"), Copy, ctx),
    ]);
    if cfg!(target_os = "macos") {
        cx.bind_keys([
            KeyBinding::new("cmd-left", Home, ctx),
            KeyBinding::new("cmd-right", End, ctx),
            KeyBinding::new("cmd-shift-left", SelectHome, ctx),
            KeyBinding::new("cmd-shift-right", SelectEnd, ctx),
            KeyBinding::new("cmd-up", DocStart, ctx),
            KeyBinding::new("cmd-down", DocEnd, ctx),
            KeyBinding::new("cmd-shift-up", SelectDocStart, ctx),
            KeyBinding::new("cmd-shift-down", SelectDocEnd, ctx),
        ]);
    } else {
        cx.bind_keys([KeyBinding::new("ctrl-insert", Copy, ctx)]);
    }
}

/// Whether text that can only be read has a use for this key.
pub(crate) fn reading_uses(key: &gpui::Keystroke) -> bool {
    let command = if cfg!(target_os = "macos") { key.modifiers.platform } else { key.modifiers.control };
    match key.key.as_str() {
        "left" | "right" | "up" | "down" | "home" | "end" | "pageup" | "pagedown" => true,
        "a" | "c" => command && !key.modifiers.shift && !key.modifiers.alt,
        "insert" => key.modifiers.control,
        _ => false,
    }
}

actions!(ripplet_input, [DeleteToLineStartMac]);

// ===========================================================================
// Public builders
// ===========================================================================

/// A single-line text field whose content is `value`. Typing updates the
/// signal; setting the signal updates the field. Text longer than the field
/// scrolls horizontally to keep the cursor in view.
#[track_caller]
pub fn text_input(value: Signal<String>) -> TextInput {
    TextInput { options: Options::new(value, Location::caller(), Mode::SingleLine) }
}

/// A multi-line text field that wraps and grows with its content, from
/// `min` to `max` rows (see [`TextArea::rows`]), then scrolls.
///
/// Enter inserts a newline and Ctrl/⌘+Enter submits; with
/// [`TextArea::submit_on_enter`] it's the other way round, like a chat
/// composer (Enter sends, Shift+Enter starts a new line).
#[track_caller]
pub fn text_area(value: Signal<String>) -> TextArea {
    TextArea {
        options: Options::new(value, Location::caller(), Mode::MultiLine { min_rows: 3, max_rows: 12 }),
    }
}

/// Text the user can select with the mouse or keyboard and copy, but not
/// edit: message bodies, logs, error details. It wraps, inherits the
/// surrounding font and colour, and updates when `text` changes.
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # struct Message {
/// #     body: String,
/// # }
/// # fn main() {
/// # let message = Message { body: String::new() };
/// div().text_sm().child(selectable_text(message.body.clone()));
/// # }
/// ```
#[track_caller]
pub fn selectable_text(text: impl Into<SharedString>) -> SelectableText {
    SelectableText { text: text.into(), location: Location::caller(), key: None }
}

/// Builder returned by [`selectable_text`]. Usable directly as a child element.
pub struct SelectableText {
    text: SharedString,
    location: &'static Location<'static>,
    key: Option<ElementId>,
}

impl SelectableText {
    /// Explicit identity, for text rendered in a list.
    pub fn key(mut self, key: impl Into<ElementId>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Converts the builder into a [`Component`].
    pub fn into_component(self) -> Component {
        let SelectableText { text, location, key } = self;
        let component = Component::with_props(location, text.to_string(), move |value, window, cx| {
            let mut options = Options::new(value, location, Mode::ReadOnly);
            options.submit_on_enter = false;
            let look = signal(options.look.clone());
            editor(options, look, None)(window, cx)
        });
        match key {
            Some(key) => component.key(key),
            None => component,
        }
    }
}

impl IntoElement for SelectableText {
    type Element = <Component as IntoElement>::Element;

    fn into_element(self) -> Self::Element {
        self.into_component().into_element()
    }
}

/// Builder returned by [`text_input`]. Usable directly as a child element.
pub struct TextInput {
    options: Options,
}

/// Builder returned by [`text_area`]. Usable directly as a child element.
pub struct TextArea {
    options: Options,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    SingleLine,
    MultiLine {
        min_rows: usize,
        max_rows: usize,
    },
    /// Selectable, copyable, wrapping text that can't be edited.
    ReadOnly,
}

impl Mode {
    /// Wraps and may span several lines.
    fn multiline(self) -> bool {
        matches!(self, Mode::MultiLine { .. } | Mode::ReadOnly)
    }

    fn read_only(self) -> bool {
        self == Mode::ReadOnly
    }
}

struct Options {
    value: Signal<String>,
    location: &'static Location<'static>,
    key: Option<ElementId>,
    look: Look,
    autofocus: bool,
    submit_on_enter: bool,
    on_submit: Option<OnSubmit>,
    on_cancel: Option<crate::focus::OnCancel>,
    on_blur: Option<Rc<dyn Fn(String)>>,
    mode: Mode,
}

/// How a field looks: what may change while it exists.
#[derive(Clone, PartialEq)]
struct Look {
    /// What screen readers call it.
    name: SharedString,
    masked: bool,
    placeholder: SharedString,
    text_size: Option<gpui::AbsoluteLength>,
    line_height: Option<gpui::DefiniteLength>,
    font: Option<gpui::Font>,
    color: Option<Hsla>,
    align: gpui::TextAlign,
    frame: Frame,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Frame {
    Full,
    /// No border, background or horizontal padding.
    Bare,
    /// Nothing but the text.
    InPlace,
}

impl Options {
    fn new(value: Signal<String>, location: &'static Location<'static>, mode: Mode) -> Self {
        Options {
            value,
            location,
            key: None,
            look: Look {
                name: SharedString::default(),
                masked: false,
                placeholder: SharedString::default(),
                text_size: None,
                line_height: None,
                font: None,
                color: None,
                align: gpui::TextAlign::Left,
                frame: Frame::Full,
            },
            autofocus: false,
            submit_on_enter: !mode.multiline(),
            on_submit: None,
            on_cancel: None,
            on_blur: None,
            mode,
        }
    }
}

type OnSubmit = Rc<dyn Fn(String, &mut Window, &mut App)>;

macro_rules! shared_builder_methods {
    () => {
        /// Grey hint text shown while the field is empty.
        pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
            self.options.look.placeholder = text.into();
            self
        }

        /// What the field is for, for screen readers: "Author". Without it,
        /// they say the label of a [`field`](crate::field) or
        /// [`labelled`](crate::labelled) around it, or else the placeholder.
        pub fn aria_label(mut self, name: impl Into<SharedString>) -> Self {
            self.options.look.name = name.into();
            self
        }

        /// Like `on_submit`, with the window at hand: to move the focus, open
        /// a dialog or close the window. The last of the two that is set counts.
        pub fn on_submit_in(mut self, f: impl Fn(String, &mut Window, &mut App) + 'static) -> Self {
            self.options.on_submit = Some(Rc::new(f));
            self
        }

        /// Called when the user presses Escape in the field: to give up an
        /// edit. The field takes the key then, so a dialog around it stays
        /// open.
        pub fn on_cancel(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
            self.options.on_cancel = Some(Rc::new(f));
            self
        }

        /// Focuses the field when it first appears. If it still has the focus
        /// when it disappears, whatever had it before gets it back.
        pub fn autofocus(mut self) -> Self {
            self.options.autofocus = true;
            self
        }

        /// Font size of the text, e.g. `px(20.)` or `rems(1.5)`. Defaults to
        /// GPUI's `text_sm`. The field grows to fit larger text.
        pub fn text_size(mut self, size: impl Into<gpui::AbsoluteLength>) -> Self {
            self.options.look.text_size = Some(size.into());
            self
        }

        /// No border, background or horizontal padding: for a field inside
        /// another control that draws its own frame.
        pub fn bare(mut self) -> Self {
            self.options.look.frame = Frame::Bare;
            self
        }

        /// For editing text exactly where it stands, on a canvas or a page:
        /// no frame, no padding and no least height. The field is as wide as
        /// its parent and as tall as its lines, and its first line starts at
        /// its very top. Give it the text's own look with `font`,
        /// `text_size`, `line_height`, `text_color` and `text_align`, all of
        /// which may change with the zoom, and see
        /// [`first_baseline`](crate::first_baseline) for where to put it.
        pub fn in_place(mut self) -> Self {
            self.options.look.frame = Frame::InPlace;
            if let Mode::MultiLine { min_rows, max_rows } = &mut self.options.mode {
                (*min_rows, *max_rows) = (1, usize::MAX);
            }
            self
        }

        /// The font of the text. Defaults to the font around the field.
        pub fn font(mut self, font: gpui::Font) -> Self {
            self.options.look.font = Some(font);
            self
        }

        /// How far apart lines are, e.g. `px(20.)` or `relative(1.4)`.
        pub fn line_height(mut self, height: impl Into<gpui::DefiniteLength>) -> Self {
            self.options.look.line_height = Some(height.into());
            self
        }

        /// The colour of the text; transparent shows only the cursor and the
        /// selection. Defaults to the theme's.
        pub fn text_color(mut self, color: impl Into<Hsla>) -> Self {
            self.options.look.color = Some(color.into());
            self
        }

        /// Which side of the field lines keep to. Defaults to the left.
        pub fn text_align(mut self, align: gpui::TextAlign) -> Self {
            self.options.look.align = align;
            self
        }

        /// Explicit identity, for fields rendered in a list.
        pub fn key(mut self, key: impl Into<ElementId>) -> Self {
            self.options.key = Some(key.into());
            self
        }

        /// Converts the builder into a [`Component`].
        pub fn into_component(self) -> Component {
            build(self.options)
        }
    };
}

impl TextInput {
    shared_builder_methods!();

    /// Shows bullets instead of the text, and disables copy and cut.
    pub fn password(mut self) -> Self {
        self.options.look.masked = true;
        self
    }

    /// Called with the current text when the user presses Enter.
    pub fn on_submit(mut self, f: impl Fn(String) + 'static) -> Self {
        self.options.on_submit = Some(Rc::new(move |text, _, _| f(text)));
        self
    }

    /// Runs `f` with the text when the field loses focus.
    pub fn on_blur(mut self, f: impl Fn(String) + 'static) -> Self {
        self.options.on_blur = Some(Rc::new(f));
        self
    }
}

impl TextArea {
    shared_builder_methods!();

    /// Grows from `min` rows to `max` rows of text, then scrolls.
    /// `rows(n, n)` gives a fixed height. Defaults to `rows(3, 12)`.
    pub fn rows(mut self, min: usize, max: usize) -> Self {
        let min = min.max(1);
        self.options.mode = Mode::MultiLine { min_rows: min, max_rows: max.max(min) };
        self
    }

    /// Enter submits and Shift+Enter inserts a newline, like a chat
    /// composer. By default Enter inserts a newline and Ctrl/⌘+Enter submits.
    pub fn submit_on_enter(mut self) -> Self {
        self.options.submit_on_enter = true;
        self
    }

    /// Called with the current text on submit (see [`TextArea::submit_on_enter`]).
    pub fn on_submit(mut self, f: impl Fn(String) + 'static) -> Self {
        self.options.on_submit = Some(Rc::new(move |text, _, _| f(text)));
        self
    }
}

impl IntoElement for TextInput {
    type Element = <Component as IntoElement>::Element;

    fn into_element(self) -> Self::Element {
        self.into_component().into_element()
    }
}

impl IntoElement for TextArea {
    type Element = <Component as IntoElement>::Element;

    fn into_element(self) -> Self::Element {
        self.into_component().into_element()
    }
}

fn build(options: Options) -> Component {
    let (location, key) = (options.location, options.key.clone());
    let look = options.look.clone();
    let owner = ripplet_reactive::current_owner();
    let component = Component::with_props(location, look, move |look, window, cx| {
        editor(options, look, owner)(window, cx)
    });
    match key {
        Some(key) => component.key(key),
        None => component,
    }
}

type RenderEditor = Box<dyn FnMut(&mut Window, &mut App) -> gpui::AnyElement>;

/// The editor component's setup: creates its state and returns its render.
/// `owner` is the scope around it.
fn editor(
    options: Options,
    look: Signal<Look>,
    owner: Option<NodeId>,
) -> impl FnOnce(&mut Window, &mut App) -> RenderEditor {
    let Options { value, autofocus, submit_on_enter, on_submit, on_cancel, on_blur, mode, .. } = options;
    move |window: &mut Window, cx: &mut App| -> RenderEditor {
        let revision = signal(0u64);
        let state = cx.new(|cx| {
            let content = value.get_untracked();
            let end = content.len();
            InputState {
                // Read-only text is focusable (to copy) but not a Tab stop.
                focus_handle: cx.focus_handle().tab_stop(!mode.read_only()),
                content,
                selected_range: end..end,
                selection_reversed: false,
                marked_range: None,
                goal_x: None,
                layout: None,
                shaped: Shaped::default(),
                last_bounds: None,
                scroll: point(px(0.), px(0.)),
                reveal: true,
                drag: None,
                masked: look.with_untracked(|l| l.masked),
                mode,
                history: History::default(),
                value,
                revision,
            }
        });
        let focus_handle = state.read(cx).focus_handle.clone();
        crate::focus::register_editor(value.node_id(), &focus_handle, on_cancel, window);
        let give_back = crate::focus::GiveBack::new(&focus_handle, window);
        if autofocus {
            give_back.remember(window, cx);
            // Not in the middle of drawing: what had the focus may be drawn
            // already, and a screen reader would be told of two.
            let focus_handle = focus_handle.clone();
            window.defer(cx, move |window, cx| window.focus(&focus_handle, cx));
        }
        let blur = on_blur.map(|on_blur| {
            state.update(cx, |_, cx| {
                cx.on_blur(&focus_handle, window, move |state, _, _| {
                    // A dialog that closes takes the focus from its fields
                    // when their state is gone already.
                    if owner_alive(value.node_id()) && owner.is_none_or(owner_alive) {
                        on_blur(state.content.clone());
                    }
                })
            })
        });

        Box::new(move |window: &mut Window, cx: &mut App| {
            // Listens for as long as the field exists.
            let _ = &blur;
            // Re-render on any edit, and adopt external writes to `value`.
            revision.track();
            let external = value.get();
            let theme = use_theme();
            let Look { name, masked, placeholder, text_size, line_height, font, color, align, frame } =
                look.get();
            let name = if name.is_empty() { crate::labelled::current().unwrap_or_default() } else { name };
            state.update(cx, |s, _| {
                s.adopt(external);
                s.masked = masked;
            });
            let focused = focus_handle.is_focused(window);
            let submit = {
                let state = state.clone();
                let on_submit = on_submit.clone();
                move |window: &mut Window, cx: &mut App| {
                    if let Some(on_submit) = &on_submit {
                        let text = state.read(cx).content.clone();
                        on_submit(text, window, cx);
                    }
                }
            };
            let on_enter = {
                let state = state.clone();
                let submit = submit.clone();
                move |_: &Enter, window: &mut Window, cx: &mut App| {
                    if submit_on_enter || !mode.multiline() {
                        submit(window, cx);
                    } else {
                        state.update(cx, |s, cx| s.insert_newline(window, cx));
                    }
                }
            };
            let on_newline = {
                let state = state.clone();
                let submit = submit.clone();
                move |_: &Newline, window: &mut Window, cx: &mut App| {
                    if mode.multiline() {
                        state.update(cx, |s, cx| s.insert_newline(window, cx));
                    } else {
                        submit(window, cx);
                    }
                }
            };
            let on_submit_action = move |_: &Submit, window: &mut Window, cx: &mut App| submit(window, cx);
            let mouse_down = {
                let state = state.clone();
                let focus_handle = focus_handle.clone();
                let give_back = give_back.clone();
                move |event: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                    give_back.remember(window, cx);
                    window.focus(&focus_handle, cx);
                    state.update(cx, |s, cx| s.on_mouse_down(event, window, cx));
                }
            };

            let field = div()
                .id(match mode {
                    Mode::SingleLine => "ripplet-text-input",
                    Mode::MultiLine { .. } => "ripplet-text-area",
                    Mode::ReadOnly => "ripplet-selectable-text",
                })
                .key_context(if mode.read_only() { READING_CONTEXT } else { KEY_CONTEXT })
                .track_focus(&focus_handle)
                .role(match mode {
                    Mode::SingleLine if masked => gpui::Role::PasswordInput,
                    Mode::SingleLine => gpui::Role::TextInput,
                    Mode::MultiLine { .. } => gpui::Role::MultilineTextInput,
                    Mode::ReadOnly => gpui::Role::Paragraph,
                })
                .when_aria(!name.is_empty(), |d| d.aria_label(name.clone()))
                .when_aria(!placeholder.is_empty(), |d| d.aria_placeholder(placeholder.clone()))
                .when_aria(!masked, |d| d.aria_value(state.read(cx).content.clone()))
                .cursor(CursorStyle::IBeam)
                .on_action(act(&state, InputState::backspace))
                .on_action(act(&state, InputState::delete))
                .on_action(act(&state, InputState::delete_word_left))
                .on_action(act(&state, InputState::delete_word_right))
                .on_action(act(&state, InputState::delete_to_line_start))
                .on_action(act(&state, InputState::left))
                .on_action(act(&state, InputState::right))
                .on_action(act(&state, InputState::word_left))
                .on_action(act(&state, InputState::word_right))
                .on_action(act(&state, InputState::up))
                .on_action(act(&state, InputState::down))
                .on_action(act(&state, InputState::select_left))
                .on_action(act(&state, InputState::select_right))
                .on_action(act(&state, InputState::select_word_left))
                .on_action(act(&state, InputState::select_word_right))
                .on_action(act(&state, InputState::select_up))
                .on_action(act(&state, InputState::select_down))
                .on_action(act(&state, InputState::select_all))
                .on_action(act(&state, InputState::home))
                .on_action(act(&state, InputState::end))
                .on_action(act(&state, InputState::select_home))
                .on_action(act(&state, InputState::select_end))
                .on_action(act(&state, InputState::doc_start))
                .on_action(act(&state, InputState::doc_end))
                .on_action(act(&state, InputState::select_doc_start))
                .on_action(act(&state, InputState::select_doc_end))
                .on_action(act(&state, |s, _: &PageUp, w, cx| s.page(-1, false, w, cx)))
                .on_action(act(&state, |s, _: &PageDown, w, cx| s.page(1, false, w, cx)))
                .on_action(act(&state, |s, _: &SelectPageUp, w, cx| s.page(-1, true, w, cx)))
                .on_action(act(&state, |s, _: &SelectPageDown, w, cx| s.page(1, true, w, cx)))
                .on_action(act(&state, InputState::paste))
                .on_action(act(&state, InputState::cut))
                .on_action(act(&state, InputState::copy))
                .on_action(act(&state, InputState::undo))
                .on_action(act(&state, InputState::redo))
                .on_action(on_enter)
                .on_action(on_newline)
                .on_action(on_submit_action)
                .on_mouse_down(MouseButton::Left, mouse_down)
                .on_mouse_up(MouseButton::Left, act(&state, InputState::on_mouse_up))
                .on_mouse_up_out(MouseButton::Left, act(&state, InputState::on_mouse_up))
                .on_scroll(act(&state, InputState::on_scroll_wheel));
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            let field = {
                let (state, focus_handle) = (state.clone(), focus_handle.clone());
                field.on_mouse_down(MouseButton::Middle, move |event: &MouseDownEvent, window, cx| {
                    if !mode.read_only() {
                        window.focus(&focus_handle, cx);
                        state.update(cx, |s, cx| s.paste_selected(event, window, cx));
                    }
                })
            };
            let text = TextElement {
                input: state.clone(),
                placeholder: placeholder.clone(),
                placeholder_color: theme.muted,
                cursor_color: theme.accent,
                selection_color: theme.accent.opacity(0.3),
                in_place: frame == Frame::InPlace,
            };
            if mode.read_only() {
                // A block, not a flex row: a flex item can't shrink below its
                // unwrapped width, so the text wouldn't wrap. Inherits the
                // surrounding text style; no field chrome.
                return field.child(text).into_any_element();
            }
            let field = field.flex().w_full();
            let field = if frame == Frame::Full {
                field
                    .px_3()
                    .rounded(theme.corner(6.))
                    .border_1()
                    .border_color(if focused { theme.accent } else { theme.border })
                    .bg(theme.surface)
            } else {
                field
            };
            let field = field
                .text_color(color.unwrap_or(theme.text))
                .text_size(theme.scaled(14.))
                .text_align(align)
                .when_some(text_size, |f, size| f.text_size(size))
                .when_some(line_height, |f, height| f.line_height(height))
                .when_some(font, |f, font| f.font(font))
                .child(text);
            if frame == Frame::InPlace {
                return field.into_any_element();
            }
            if mode.multiline() {
                field.py_2().into_any_element()
            } else {
                let field = field.items_center();
                match text_size {
                    None => field.h(use_theme().scaled(36.)),
                    // At least 36px; taller when the text is larger.
                    Some(_) => field.min_h(use_theme().scaled(36.)).py(px(6.)),
                }
                .into_any_element()
            }
        })
    }
}

type Handler<A> = fn(&mut InputState, &A, &mut Window, &mut Context<InputState>);

fn act<A: 'static>(
    state: &Entity<InputState>,
    handler: Handler<A>,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |action, window, cx| state.update(cx, |s, cx| handler(s, action, window, cx))
}

// ===========================================================================
// Undo history
// ===========================================================================

#[derive(Clone)]
struct Snapshot {
    content: String,
    selection: Range<usize>,
    reversed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditKind {
    Typing,
    Deleting,
    Other,
}

#[derive(Default)]
struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last: Option<(EditKind, Instant)>,
}

impl History {
    /// Records the state before an edit, merging runs of typing or deleting.
    fn record(&mut self, before: Snapshot, kind: EditKind) {
        let now = Instant::now();
        let merge = kind != EditKind::Other
            && matches!(self.last, Some((k, at)) if k == kind && now.duration_since(at) < COALESCE)
            && !self.undo.is_empty();
        if !merge {
            self.undo.push(before);
            if self.undo.len() > MAX_UNDO {
                self.undo.remove(0);
            }
        }
        self.last = Some((kind, now));
        self.redo.clear();
    }

    /// Ends the current run, so the next edit is its own undo step.
    fn break_run(&mut self) {
        self.last = None;
    }
}

// ===========================================================================
// Layout: the shaped text of the last frame
// ===========================================================================

#[derive(Clone)]
struct TextLayout {
    /// One entry per `\n`-separated line of the display text.
    lines: Vec<LineInfo>,
    line_height: Pixels,
    /// Total wrapped rows.
    rows: usize,
    align: gpui::TextAlign,
    /// The width `align` is about.
    width: Pixels,
}

#[derive(Clone)]
struct LineInfo {
    /// Display byte offset of the line's first character.
    start: usize,
    line: Rc<WrappedLine>,
    /// Top of the line, relative to the text origin.
    y: Pixels,
    rows: usize,
    /// Where each row starts, unless all do at the left.
    lefts: Vec<Pixels>,
}

impl LineInfo {
    /// As GPUI places the rows when it paints them.
    fn place(&mut self, align: gpui::TextAlign, width: Pixels) {
        let part = match align {
            gpui::TextAlign::Left => return self.lefts.clear(),
            gpui::TextAlign::Center => 0.5,
            gpui::TextAlign::Right => 1.,
        };
        let runs = self.line.runs();
        let breaks = self.line.wrap_boundaries().iter().map(|b| runs[b.run_ix].glyphs[b.glyph_ix].position.x);
        let mut from = px(0.);
        self.lefts = breaks
            .chain([self.line.unwrapped_layout.width])
            .map(|to| {
                let row = to - std::mem::replace(&mut from, to);
                (width - row) * part
            })
            .collect();
    }

    fn left(&self, row: usize) -> Pixels {
        self.lefts.get(row).copied().unwrap_or(px(0.))
    }
}

/// The last layouts, newest last: a field draws whenever anything near it
/// does, and long text takes long to shape. More than one, because a frame
/// may measure several widths.
#[derive(Clone, Default)]
struct Shaped(Rc<std::cell::RefCell<Vec<(ShapeKey, TextLayout)>>>);

#[derive(PartialEq)]
struct ShapeKey {
    text: SharedString,
    runs: Vec<TextRun>,
    font_size: Pixels,
    line_height: Pixels,
    wrap_width: Option<Pixels>,
}

impl Shaped {
    fn shape(
        &self,
        text: &SharedString,
        runs: &[TextRun],
        style: &TextStyle,
        wrap_width: Option<Pixels>,
        window: &Window,
    ) -> TextLayout {
        let key = ShapeKey {
            text: text.clone(),
            runs: runs.to_vec(),
            font_size: style.font_size.to_pixels(window.rem_size()),
            line_height: style.line_height_in_pixels(window.rem_size()),
            wrap_width,
        };
        let mut last = self.0.borrow_mut();
        if let Some((_, layout)) = last.iter().find(|(k, _)| *k == key) {
            return layout.clone();
        }
        let layout = TextLayout::shape(text, runs, style, wrap_width, window);
        // Of another text, none is needed again.
        last.retain(|(k, _)| k.text == key.text);
        if last.len() == 3 {
            last.remove(0);
        }
        last.push((key, layout.clone()));
        layout
    }
}

impl TextLayout {
    fn shape(
        text: &SharedString,
        runs: &[TextRun],
        style: &TextStyle,
        wrap_width: Option<Pixels>,
        window: &Window,
    ) -> Self {
        let font_size = style.font_size.to_pixels(window.rem_size());
        // From the text's own style: while the height is measured, the window's
        // current style is not this element's.
        let line_height = style.line_height_in_pixels(window.rem_size());
        let shaped = window
            .text_system()
            .shape_text(text.clone(), font_size, runs, wrap_width, None)
            .unwrap_or_default();
        let mut lines = Vec::with_capacity(shaped.len());
        let (mut start, mut y, mut rows) = (0, px(0.), 0);
        for line in shaped {
            let n = line.wrap_boundaries().len() + 1;
            let len = line.len();
            lines.push(LineInfo { start, line: Rc::new(line), y, rows: n, lefts: Vec::new() });
            start += len + 1;
            y += line_height * n as f32;
            rows += n;
        }
        let align = gpui::TextAlign::Left;
        TextLayout { lines, line_height, rows: rows.max(1), align, width: px(0.) }
    }

    /// Sets the rows to one side of `width`, or its middle.
    fn align(mut self, align: gpui::TextAlign, width: Pixels) -> Self {
        (self.align, self.width) = (align, width);
        self.lines.iter_mut().for_each(|l| l.place(align, width));
        self
    }

    /// The row of `l` at `y`, relative to its top.
    fn row(&self, l: &LineInfo, y: Pixels) -> usize {
        ((y / self.line_height + 0.01).max(0.) as usize).min(l.rows - 1)
    }

    /// Where the row at the top `y` starts, relative to the text origin.
    fn row_left(&self, y: Pixels) -> Pixels {
        let line = self.lines.iter().rev().find(|l| l.y <= y + px(0.5));
        line.map_or(px(0.), |l| l.left(self.row(l, y - l.y)))
    }

    fn line_for_index(&self, ix: usize) -> Option<&LineInfo> {
        self.lines.iter().rev().find(|l| l.start <= ix)
    }

    /// Top-left of the character at display index `ix`, relative to the text origin.
    fn position(&self, ix: usize) -> Point<Pixels> {
        let Some(l) = self.line_for_index(ix) else { return point(px(0.), px(0.)) };
        let local = (ix - l.start).min(l.line.len());
        let p = l.line.position_for_index(local, self.line_height).unwrap_or(point(l.line.width(), px(0.)));
        point(p.x + l.left(self.row(l, p.y)), p.y + l.y)
    }

    /// The display index closest to `p` (relative to the text origin).
    fn index_at(&self, p: Point<Pixels>) -> usize {
        let Some(first) = self.lines.first() else { return 0 };
        let l = self
            .lines
            .iter()
            .find(|l| p.y < l.y + self.line_height * l.rows as f32)
            .unwrap_or_else(|| self.lines.last().unwrap_or(first));
        // Text zoomed far out has rows lower than a pixel.
        let max_y = (self.line_height * l.rows as f32 - px(1.)).max(px(0.));
        let y = (p.y - l.y).clamp(px(0.), max_y);
        let local = point((p.x - l.left(self.row(l, y))).max(px(0.)), y);
        let ix = match l.line.closest_index_for_position(local, self.line_height) {
            Ok(i) | Err(i) => i,
        };
        l.start + ix.min(l.line.len())
    }

    fn height(&self) -> Pixels {
        self.line_height * self.rows as f32
    }

    fn width(&self) -> Pixels {
        self.lines.iter().map(|l| l.line.width()).fold(px(0.), Pixels::max)
    }
}

// ===========================================================================
// Editing state
// ===========================================================================

struct InputState {
    focus_handle: FocusHandle,
    content: String,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    /// Column kept while moving up and down through lines of different length.
    goal_x: Option<Pixels>,
    layout: Option<TextLayout>,
    /// Where the text was painted (the text origin is this minus `scroll`).
    shaped: Shaped,
    last_bounds: Option<Bounds<Pixels>>,
    scroll: Point<Pixels>,
    /// Scroll the cursor into view at the next layout: after an edit or a
    /// cursor move, but not after the wheel scrolled away from it.
    reveal: bool,
    /// The left button is down after a press in the text.
    drag: Option<Drag>,
    masked: bool,
    mode: Mode,
    history: History,
    value: Signal<String>,
    revision: Signal<u64>,
}

impl InputState {
    /// Publishes a change: writes the bound signal (if the text changed) and
    /// bumps the revision so the component re-renders.
    fn changed(&mut self, text_changed: bool, window: &Window) {
        if text_changed {
            window.notify_text_input_changed(&self.focus_handle);
            self.value.set(self.content.clone());
        } else {
            window.notify_text_selection_changed(&self.focus_handle);
        }
        self.reveal = true;
        self.revision.update(|r| *r += 1);
    }

    /// Takes over a value written to the signal from outside. The cursor stays
    /// where it is in the text, as an app may tidy up what is being typed.
    fn adopt(&mut self, external: String) {
        if self.content != external {
            let cursor = place_after(&self.content, &external, self.cursor_offset());
            self.content = external;
            self.reveal = true;
            self.selected_range = cursor..cursor;
            self.selection_reversed = false;
            self.marked_range = None;
            self.goal_x = None;
            // A programmatic value (a cleared composer, a loaded draft) starts a new history.
            self.history = History::default();
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            content: self.content.clone(),
            selection: self.selected_range.clone(),
            reversed: self.selection_reversed,
        }
    }

    fn restore(&mut self, s: Snapshot, window: &Window) {
        self.content = s.content;
        self.selected_range = s.selection;
        self.selection_reversed = s.reversed;
        self.marked_range = None;
        self.goal_x = None;
        self.changed(true, window);
    }

    /// Replaces `range` with `text`, recording an undo step.
    fn edit(&mut self, range: Range<usize>, text: &str, kind: EditKind, window: &Window) {
        if self.mode.read_only() || (range.is_empty() && text.is_empty()) {
            return;
        }
        self.history.record(self.snapshot(), kind);
        self.content.replace_range(range.clone(), text);
        let cursor = range.start + text.len();
        self.selected_range = cursor..cursor;
        self.selection_reversed = false;
        self.marked_range = None;
        self.goal_x = None;
        self.changed(true, window);
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, _: &mut Context<Self>) {
        if self.mode.read_only() {
            return;
        }
        if let Some(previous) = self.history.undo.pop() {
            self.history.redo.push(self.snapshot());
            self.history.break_run();
            self.restore(previous, window);
        }
    }

    fn redo(&mut self, _: &Redo, window: &mut Window, _: &mut Context<Self>) {
        if self.mode.read_only() {
            return;
        }
        if let Some(next) = self.history.redo.pop() {
            self.history.undo.push(self.snapshot());
            self.history.break_run();
            self.restore(next, window);
        }
    }

    fn insert_newline(&mut self, window: &mut Window, _: &mut Context<Self>) {
        self.edit(self.selected_range.clone(), "\n", EditKind::Other, window);
    }

    // ----- movement ---------------------------------------------------------

    fn left(&mut self, _: &Left, window: &mut Window, _: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), window);
        } else {
            self.move_to(self.selected_range.start, window)
        }
    }

    fn right(&mut self, _: &Right, window: &mut Window, _: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), window);
        } else {
            self.move_to(self.selected_range.end, window)
        }
    }

    fn word_left(&mut self, _: &WordLeft, window: &mut Window, _: &mut Context<Self>) {
        self.move_to(self.previous_word(self.cursor_offset()), window);
    }

    fn word_right(&mut self, _: &WordRight, window: &mut Window, _: &mut Context<Self>) {
        self.move_to(self.next_word(self.cursor_offset()), window);
    }

    /// A page up (`-1`) or down (`1`): as many rows as the field shows, less one.
    fn page(&mut self, direction: i32, select: bool, window: &mut Window, cx: &mut Context<Self>) {
        let rows = match (self.layout.as_ref(), self.last_bounds) {
            (Some(layout), Some(bounds)) if self.mode.multiline() && layout.height() > bounds.size.height => {
                ((bounds.size.height / layout.line_height) as i32 - 1).max(1)
            }
            // All of it is in view: for what is around the field.
            _ => return cx.propagate(),
        };
        let target = self.vertical(direction * rows);
        self.move_keeping_goal(target, select, window);
    }

    fn up(&mut self, _: &Up, window: &mut Window, _: &mut Context<Self>) {
        let target = self.vertical(-1);
        self.move_keeping_goal(target, false, window);
    }

    fn down(&mut self, _: &Down, window: &mut Window, _: &mut Context<Self>) {
        let target = self.vertical(1);
        self.move_keeping_goal(target, false, window);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, _: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), window);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, _: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), window);
    }

    fn select_word_left(&mut self, _: &SelectWordLeft, window: &mut Window, _: &mut Context<Self>) {
        self.select_to(self.previous_word(self.cursor_offset()), window);
    }

    fn select_word_right(&mut self, _: &SelectWordRight, window: &mut Window, _: &mut Context<Self>) {
        self.select_to(self.next_word(self.cursor_offset()), window);
    }

    fn select_up(&mut self, _: &SelectUp, window: &mut Window, _: &mut Context<Self>) {
        let target = self.vertical(-1);
        self.move_keeping_goal(target, true, window);
    }

    fn select_down(&mut self, _: &SelectDown, window: &mut Window, _: &mut Context<Self>) {
        let target = self.vertical(1);
        self.move_keeping_goal(target, true, window);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, _: &mut Context<Self>) {
        self.move_to(0, window);
        self.select_to(self.content.len(), window)
    }

    fn home(&mut self, _: &Home, window: &mut Window, _: &mut Context<Self>) {
        self.move_to(self.row_start(self.cursor_offset()), window);
    }

    fn end(&mut self, _: &End, window: &mut Window, _: &mut Context<Self>) {
        self.move_to(self.row_end(self.cursor_offset()), window);
    }

    fn select_home(&mut self, _: &SelectHome, window: &mut Window, _: &mut Context<Self>) {
        self.select_to(self.row_start(self.cursor_offset()), window);
    }

    fn select_end(&mut self, _: &SelectEnd, window: &mut Window, _: &mut Context<Self>) {
        self.select_to(self.row_end(self.cursor_offset()), window);
    }

    fn doc_start(&mut self, _: &DocStart, window: &mut Window, _: &mut Context<Self>) {
        self.move_to(0, window);
    }

    fn doc_end(&mut self, _: &DocEnd, window: &mut Window, _: &mut Context<Self>) {
        self.move_to(self.content.len(), window);
    }

    fn select_doc_start(&mut self, _: &SelectDocStart, window: &mut Window, _: &mut Context<Self>) {
        self.select_to(0, window);
    }

    fn select_doc_end(&mut self, _: &SelectDocEnd, window: &mut Window, _: &mut Context<Self>) {
        self.select_to(self.content.len(), window);
    }

    // ----- deletion ---------------------------------------------------------

    fn backspace(&mut self, _: &Backspace, window: &mut Window, _: &mut Context<Self>) {
        let range = if self.selected_range.is_empty() {
            self.previous_boundary(self.cursor_offset())..self.cursor_offset()
        } else {
            self.selected_range.clone()
        };
        self.edit(range, "", EditKind::Deleting, window)
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, _: &mut Context<Self>) {
        let range = if self.selected_range.is_empty() {
            self.cursor_offset()..self.next_boundary(self.cursor_offset())
        } else {
            self.selected_range.clone()
        };
        self.edit(range, "", EditKind::Deleting, window)
    }

    fn delete_word_left(&mut self, _: &DeleteWordLeft, window: &mut Window, _: &mut Context<Self>) {
        let range = if self.selected_range.is_empty() {
            self.previous_word(self.cursor_offset())..self.cursor_offset()
        } else {
            self.selected_range.clone()
        };
        self.edit(range, "", EditKind::Other, window)
    }

    fn delete_word_right(&mut self, _: &DeleteWordRight, window: &mut Window, _: &mut Context<Self>) {
        let range = if self.selected_range.is_empty() {
            self.cursor_offset()..self.next_word(self.cursor_offset())
        } else {
            self.selected_range.clone()
        };
        self.edit(range, "", EditKind::Other, window)
    }

    fn delete_to_line_start(&mut self, _: &DeleteToLineStartMac, window: &mut Window, _: &mut Context<Self>) {
        let range = if self.selected_range.is_empty() {
            self.row_start(self.cursor_offset())..self.cursor_offset()
        } else {
            self.selected_range.clone()
        };
        self.edit(range, "", EditKind::Other, window)
    }

    // ----- mouse ------------------------------------------------------------

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, _: &mut Context<Self>) {
        window.request_virtual_keyboard();
        let index = self.index_for_mouse_position(event.position);
        if event.modifiers.shift {
            let fixed =
                if self.selection_reversed { self.selected_range.end } else { self.selected_range.start };
            self.drag = Some(Drag { by: Unit::Character, from: fixed..fixed });
            return self.select_to(index, window);
        }
        let by = match event.click_count {
            0 | 1 => Unit::Character,
            2 => Unit::Word,
            _ => Unit::Line,
        };
        let from = self.unit_at(by, index);
        self.move_to(from.start, window);
        self.select_to(from.end, window);
        self.drag = Some(Drag { by, from });
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            self.offer_selected(cx);
        }
    }

    /// The pointer moved, in the field or anywhere else in the window.
    fn on_mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window) {
        let Some(Drag { by, from }) = self.drag.clone() else { return };
        // Released where no one told us, such as outside the window.
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            return;
        }
        // The text may have been replaced since the press.
        let inside = |at: usize| self.content.floor_char_boundary(at.min(self.content.len()));
        let from = inside(from.start)..inside(from.end);
        let to = self.unit_at(by, self.index_for_mouse_position(event.position));
        let (fixed, moving) =
            if to.start < from.start { (from.end, to.start) } else { (from.start, to.end.max(from.end)) };
        let (range, reversed) = (fixed.min(moving)..fixed.max(moving), moving < fixed);
        if (&range, reversed) != (&self.selected_range, self.selection_reversed) {
            self.move_to(fixed, window);
            self.select_to(moving, window);
        }
    }

    /// The part of the text around `index` that is selected at once.
    fn unit_at(&self, unit: Unit, index: usize) -> Range<usize> {
        match unit {
            Unit::Character => index..index,
            Unit::Word => {
                let (start, end) = self.word_at(index);
                start..end
            }
            Unit::Line => self.line_start(index)..self.line_end(index),
        }
    }

    /// What is selected with the mouse can be pasted with its middle button,
    /// where that is the custom.
    fn offer_selected(&self, _cx: &mut Context<Self>) {
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        if !self.masked && !self.selected_range.is_empty() {
            let text = self.content[self.selected_range.clone()].to_string();
            _cx.write_to_primary(ClipboardItem::new_string(text));
        }
    }

    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    fn paste_selected(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.index_for_mouse_position(event.position);
        self.move_to(index, window);
        if let Some(text) = cx.read_from_primary().and_then(|item| item.text()) {
            let text = self.accepted(&text);
            self.edit(index..index, &text, EditKind::Other, window);
        }
    }

    fn on_scroll_wheel(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(layout), Some(bounds)) = (self.layout.as_ref(), self.last_bounds) else { return };
        let delta = event.delta.pixel_delta(layout.line_height);
        let before = self.scroll;
        if self.mode.multiline() {
            let max = (layout.height() - bounds.size.height).max(px(0.));
            self.scroll.y = (self.scroll.y - delta.y).clamp(px(0.), max);
        } else {
            let max = (layout.width() - bounds.size.width).max(px(0.));
            let d = if delta.x != px(0.) { delta.x } else { delta.y };
            self.scroll.x = (self.scroll.x - d).clamp(px(0.), max);
        }
        if self.scroll != before {
            cx.stop_propagation();
            window.refresh();
        }
    }

    // ----- clipboard --------------------------------------------------------

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let text = self.accepted(&text);
            self.edit(self.selected_range.clone(), &text, EditKind::Other, window);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.masked && !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.masked && !self.mode.read_only() && !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.edit(self.selected_range.clone(), "", EditKind::Other, window)
        }
    }

    // ----- selection primitives --------------------------------------------

    fn move_to(&mut self, offset: usize, window: &Window) {
        self.goal_x = None;
        self.history.break_run();
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.changed(false, window);
    }

    fn select_to(&mut self, offset: usize, window: &Window) {
        self.goal_x = None;
        self.extend_to(offset, window);
    }

    fn extend_to(&mut self, offset: usize, window: &Window) {
        self.history.break_run();
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        self.changed(false, window);
    }

    /// Up/Down: keeps the remembered column across lines of different length.
    fn move_keeping_goal(&mut self, target: Option<(usize, Pixels)>, select: bool, window: &Window) {
        let Some((offset, goal)) = target else { return };
        if select {
            self.extend_to(offset, window);
        } else {
            self.history.break_run();
            self.selected_range = offset..offset;
            self.selection_reversed = false;
            self.changed(false, window);
        }
        self.goal_x = Some(goal);
    }

    /// The offset some visual rows up (`-1`) or down (`1`), and the column to keep.
    /// Past the first or last row it goes to the start or end of the text.
    fn vertical(&self, direction: i32) -> Option<(usize, Pixels)> {
        let cursor = self.cursor_offset();
        let Some(layout) = self.layout.as_ref().filter(|_| self.layout_is_current()) else {
            return Some((if direction < 0 { 0 } else { self.content.len() }, px(0.)));
        };
        let here = layout.position(self.to_display(cursor));
        let goal = self.goal_x.unwrap_or(here.x);
        let y = here.y + layout.line_height * direction as f32 + layout.line_height / 2.;
        if y < px(0.) {
            return Some((0, goal));
        }
        if y >= layout.height() {
            return Some((self.content.len(), goal));
        }
        Some((self.display_to_text(layout.index_at(point(goal, y))), goal))
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed { self.selected_range.start } else { self.selected_range.end }
    }

    fn line_start(&self, offset: usize) -> usize {
        self.content[..offset].rfind('\n').map_or(0, |i| i + 1)
    }

    fn line_end(&self, offset: usize) -> usize {
        self.content[offset..].find('\n').map_or(self.content.len(), |i| offset + i)
    }

    /// Where the visual row with `offset` starts: a line may wrap to several.
    fn row_start(&self, offset: usize) -> usize {
        self.in_row(offset, |layout, row| layout.index_at(point(px(0.), row)))
            .unwrap_or(0)
            .max(self.line_start(offset))
    }

    /// Where the visual row with `offset` ends.
    fn row_end(&self, offset: usize) -> usize {
        let line_end = self.line_end(offset);
        let end = self.in_row(offset, |layout, row| {
            let end = layout.index_at(point(px(1e6), row));
            // The end of a row that wraps is the start of the next.
            if layout.position(end).y <= row {
                end
            } else {
                self.to_display(self.previous_boundary(self.display_to_text(end)))
            }
        });
        end.map_or(line_end, |end| end.clamp(offset, line_end))
    }

    /// Asks the layout about the middle of the row with `offset`, if it is
    /// that of this text.
    fn in_row(&self, offset: usize, f: impl FnOnce(&TextLayout, Pixels) -> usize) -> Option<usize> {
        let layout = self.layout.as_ref().filter(|_| !self.content.is_empty() && self.layout_is_current())?;
        let row = layout.position(self.to_display(offset)).y + layout.line_height / 2.;
        Some(self.display_to_text(f(layout, row)))
    }

    // ----- display text (masking) ------------------------------------------

    fn display_text(&self) -> String {
        if self.masked {
            std::iter::repeat_n(BULLET, self.content.chars().count()).collect()
        } else if matches!(self.mode, Mode::SingleLine) {
            // A second line would be out of sight, and the cursor with it.
            self.content.replace(['\n', '\r'], " ")
        } else {
            self.content.clone()
        }
    }

    /// Content byte offset -> display byte offset.
    fn to_display(&self, offset: usize) -> usize {
        if self.masked { self.content[..offset].chars().count() * BULLET.len_utf8() } else { offset }
    }

    /// Display byte offset -> content byte offset.
    fn display_to_text(&self, index: usize) -> usize {
        if self.masked {
            let n = index / BULLET.len_utf8();
            self.content.char_indices().nth(n).map_or(self.content.len(), |(i, _)| i)
        } else {
            // The layout may be older than the text: stay on a character.
            self.content.floor_char_boundary(index.min(self.content.len()))
        }
    }

    fn layout_is_current(&self) -> bool {
        // The layout of an empty field shapes the placeholder, not the content.
        self.layout.as_ref().is_some_and(|l| {
            let shaped: usize =
                l.lines.iter().map(|l| l.line.len()).sum::<usize>() + l.lines.len().saturating_sub(1);
            self.content.is_empty() || shaped == self.display_text().len()
        })
    }

    /// The text origin in window coordinates.
    fn origin(&self) -> Option<Point<Pixels>> {
        self.last_bounds.map(|b| b.origin - self.scroll)
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        let (Some(origin), Some(layout)) = (self.origin(), self.layout.as_ref()) else { return 0 };
        self.display_to_text(layout.index_at(position - origin))
    }

    // ----- UTF-16 conversions (platform text APIs speak UTF-16) ------------

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let (mut utf8, mut utf16) = (0, 0);
        for ch in self.content.chars() {
            if utf16 >= offset {
                break;
            }
            utf16 += ch.len_utf16();
            utf8 += ch.len_utf8();
        }
        utf8
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let (mut utf16, mut utf8) = (0, 0);
        for ch in self.content.chars() {
            if utf8 >= offset {
                break;
            }
            utf8 += ch.len_utf8();
            utf16 += ch.len_utf16();
        }
        utf16
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    /// A platform range (UTF-16, maybe reversed or past the end) as an
    /// ordered byte range on character boundaries.
    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let (a, b) = (self.offset_from_utf16(range.start), self.offset_from_utf16(range.end));
        a.min(b)..a.max(b)
    }

    /// Text as this field accepts it: no line breaks in a single line.
    fn accepted(&self, text: &str) -> String {
        if self.mode.multiline() {
            text.replace("\r\n", "\n")
        } else {
            text.replace("\r\n", " ").replace(['\r', '\n'], " ")
        }
    }

    // ----- boundaries -------------------------------------------------------

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).rev().find_map(|(i, _)| (i < offset).then_some(i)).unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(i, _)| (i > offset).then_some(i))
            .unwrap_or(self.content.len())
    }

    /// Start of the word before `offset`, skipping whitespace and punctuation.
    fn previous_word(&self, offset: usize) -> usize {
        if self.masked {
            return 0;
        }
        self.content[..offset]
            .split_word_bound_indices()
            .rev()
            .find(|(_, w)| is_word(w))
            .map_or(0, |(i, _)| i)
    }

    /// End of the word after `offset`, skipping whitespace and punctuation.
    fn next_word(&self, offset: usize) -> usize {
        if self.masked {
            return self.content.len();
        }
        self.content[offset..]
            .split_word_bound_indices()
            .find(|(_, w)| is_word(w))
            .map_or(self.content.len(), |(i, w)| offset + i + w.len())
    }

    /// The word (or run of other characters) around `offset`, for double-click.
    fn word_at(&self, offset: usize) -> (usize, usize) {
        if self.masked {
            return (0, self.content.len());
        }
        // A press on the right half of a word's last letter is at its end,
        // and still on the word.
        let mut before = None;
        for (i, w) in self.content.split_word_bound_indices() {
            if is_word(w) && offset == i + w.len() {
                before = Some((i, offset));
            } else if offset >= i && offset < i + w.len() {
                return before.filter(|_| !is_word(w)).unwrap_or((i, i + w.len()));
            }
        }
        before.unwrap_or((offset, offset))
    }
}

/// A press in the text, and what was selected by it: moving on selects more.
#[derive(Clone)]
struct Drag {
    by: Unit,
    from: Range<usize>,
}

/// How much a click selects: the second a word, the third a line.
#[derive(Clone, Copy)]
enum Unit {
    Character,
    Word,
    Line,
}

/// Where a cursor at `cursor` in `old` is in `new`, going by what both start
/// and end with.
fn place_after(old: &str, new: &str, cursor: usize) -> usize {
    let (before, after) = old.split_at(cursor);
    // At the end it stays there, whatever the new text is.
    if new.ends_with(after) && new.len() >= after.len() {
        return new.len() - after.len();
    }
    if new.starts_with(before) {
        return cursor;
    }
    // As many characters from the end: the rest was changed as it stands, to
    // capitals for example.
    let kept = after.chars().count();
    new.char_indices().rev().nth(kept.saturating_sub(1)).map_or(0, |(i, _)| i)
}

fn is_word(segment: &str) -> bool {
    segment.chars().any(char::is_alphanumeric)
}

impl EntityInputHandler for InputState {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        // Input methods and dictation read the text here: not a password.
        if self.masked {
            return None;
        }
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        self.changed(false, window);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range.as_ref().map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, _: &mut Context<Self>) {
        self.marked_range = None;
        self.changed(false, window);
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        if self.mode.read_only() {
            return;
        }
        let composing = self.marked_range.is_some();
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let new_text = self.accepted(new_text);
        if composing {
            // The composition's start was already recorded: commit without a new step.
            self.content.replace_range(range.clone(), &new_text);
            let cursor = range.start + new_text.len();
            self.selected_range = cursor..cursor;
            self.selection_reversed = false;
            self.marked_range = None;
            self.changed(true, window);
        } else {
            let kind =
                if new_text.chars().any(char::is_whitespace) { EditKind::Other } else { EditKind::Typing };
            self.edit(range, &new_text, kind, window);
            // A word boundary ends the run, so undo removes one word at a time.
            if kind == EditKind::Other {
                self.history.break_run();
            }
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        if self.mode.read_only() {
            return;
        }
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let new_text = self.accepted(new_text);
        let new_text = new_text.as_str();
        if self.marked_range.is_none() {
            self.history.record(self.snapshot(), EditKind::Other);
        }
        self.content.replace_range(range.clone(), new_text);
        self.marked_range = (!new_text.is_empty()).then(|| range.start..range.start + new_text.len());
        let start16 = self.offset_to_utf16(range.start);
        let len16 = new_text.encode_utf16().count();
        self.selected_range = new_selected_range_utf16
            .map(|s| self.range_from_utf16(&(start16 + s.start.min(len16)..start16 + s.end.min(len16))))
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.selection_reversed = false;
        self.changed(true, window);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if !self.layout_is_current() {
            return None;
        }
        let layout = self.layout.as_ref()?;
        let origin = self.origin()?;
        let range = self.range_from_utf16(&range_utf16);
        let start = layout.position(self.to_display(range.start));
        let end = layout.position(self.to_display(range.end));
        Some(Bounds::from_corners(
            origin + start,
            origin + point(end.x.max(start.x), start.y + layout.line_height),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range_utf16, bounds, window, cx).into_iter().collect()
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        if !self.layout_is_current() {
            return None;
        }
        let local = point - self.origin()?;
        let index = self.layout.as_ref()?.index_at(local);
        Some(self.offset_to_utf16(self.display_to_text(index)))
    }
}

// ===========================================================================
// Text element: shapes the text, paints selection, text and cursor
// ===========================================================================

const CURSOR_WIDTH: Pixels = px(2.);

/// How far below its top a field shows the baseline of its first line, for
/// text of this font, size and line height. To edit text in place, put an
/// [`in_place`](TextArea::in_place) field this far above the text's own
/// baseline.
pub fn first_baseline(font: &gpui::Font, size: Pixels, line_height: Pixels, window: &Window) -> Pixels {
    // From a shaped line, as it is painted: the font's own numbers differ in
    // sign between systems.
    let run = TextRun {
        len: 1,
        font: font.clone(),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window.text_system().shape_line("x".into(), size, &[run], None);
    (line_height - line.ascent - line.descent) / 2. + line.ascent
}

struct TextElement {
    input: Entity<InputState>,
    placeholder: SharedString,
    placeholder_color: Hsla,
    cursor_color: Hsla,
    selection_color: Hsla,
    in_place: bool,
}

struct PrepaintState {
    layout: Option<TextLayout>,
    cursor: Option<PaintQuad>,
    selections: Vec<PaintQuad>,
    origin: Point<Pixels>,
}

impl TextElement {
    fn text_and_runs(&self, input: &InputState, style: &TextStyle) -> (SharedString, Vec<TextRun>) {
        let display = input.display_text();
        let (text, color) = if display.is_empty() {
            (self.placeholder.clone(), self.placeholder_color)
        } else {
            (SharedString::from(display), style.color)
        };
        let run = TextRun {
            len: text.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = match input.marked_range.as_ref().filter(|_| !input.content.is_empty()) {
            Some(marked) => {
                let (start, end) = (input.to_display(marked.start), input.to_display(marked.end));
                vec![
                    TextRun { len: start, ..run.clone() },
                    TextRun {
                        len: end - start,
                        underline: Some(UnderlineStyle {
                            color: Some(color),
                            thickness: px(1.),
                            wavy: false,
                        }),
                        ..run.clone()
                    },
                    TextRun { len: text.len() - end, ..run },
                ]
                .into_iter()
                .filter(|r| r.len > 0)
                .collect()
            }
            None => vec![run],
        };
        (text, runs)
    }
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let input = self.input.read(cx);
        match input.mode {
            Mode::SingleLine => {
                style.size.height = window.line_height().into();
                (window.request_layout(style, [], cx), ())
            }
            Mode::MultiLine { .. } | Mode::ReadOnly => {
                let (min_rows, max_rows) = match input.mode {
                    Mode::MultiLine { min_rows, max_rows } => (min_rows, max_rows),
                    _ => (1, usize::MAX),
                };
                let read_only = input.mode.read_only();
                if read_only {
                    // Shrink to the text, like a plain text element.
                    style.size.width = gpui::Length::Auto;
                }
                // The height depends on how the text wraps at the width we get.
                let text_style = window.text_style();
                let (text, runs) = self.text_and_runs(input, &text_style);
                let shaped = input.shaped.clone();
                let layout_id =
                    window.request_measured_layout(style, move |known, available, window, _cx| {
                        let width = known.width.or(match available.width {
                            AvailableSpace::Definite(w) => Some(w),
                            _ => None,
                        });
                        let layout = shaped.shape(&text, &runs, &text_style, width, window);
                        let rows = layout.rows.clamp(min_rows, max_rows);
                        let wide = match (known.width, width) {
                            // As wide as its text, not as what it could have.
                            (None, Some(most)) if read_only => layout.width().ceil().min(most),
                            _ => width.unwrap_or_else(|| layout.width().ceil()),
                        };
                        size(wide, layout.line_height * rows as f32)
                    });
                (layout_id, ())
            }
        }
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let style = window.text_style();
        let (layout, scroll, cursor_pos, selections) = {
            let input = self.input.read(cx);
            let (text, runs) = self.text_and_runs(input, &style);
            let wrap = input.mode.multiline().then_some(bounds.size.width);
            let layout = input.shaped.shape(&text, &runs, &style, wrap, window);
            // A single line leaves room for the cursor after it.
            let beside = if wrap.is_some() { px(0.) } else { CURSOR_WIDTH };
            let width =
                (bounds.size.width - beside).max(if wrap.is_some() { px(0.) } else { layout.width() });
            let layout = layout.align(style.text_align, width);

            let selected =
                input.to_display(input.selected_range.start)..input.to_display(input.selected_range.end);
            let cursor_pos = if input.content.is_empty() {
                // Where the text will start, not the placeholder.
                let part = match style.text_align {
                    gpui::TextAlign::Left => 0.,
                    gpui::TextAlign::Center => 0.5,
                    gpui::TextAlign::Right => 1.,
                };
                point(width * part, px(0.))
            } else {
                layout.position(input.to_display(input.cursor_offset()))
            };
            let selections = if selected.is_empty() || input.content.is_empty() {
                Vec::new()
            } else {
                selection_rects(&layout, selected, bounds.size.width.max(layout.width()))
            };

            // Bring the cursor into view after an edit, a move or a resize; the
            // wheel may scroll away from it.
            let mut scroll = input.scroll;
            let reveal = input.reveal || input.last_bounds.is_none_or(|b| b.size != bounds.size);
            let lh = layout.line_height;
            if input.mode.multiline() {
                let max = (layout.height() - bounds.size.height).max(px(0.));
                if reveal && cursor_pos.y < scroll.y {
                    scroll.y = cursor_pos.y;
                } else if reveal && cursor_pos.y + lh > scroll.y + bounds.size.height {
                    scroll.y = cursor_pos.y + lh - bounds.size.height;
                }
                scroll.y = scroll.y.clamp(px(0.), max);
                scroll.x = px(0.);
            } else {
                let margin = px(2.);
                let max = (layout.width() + margin - bounds.size.width).max(px(0.));
                if reveal && cursor_pos.x < scroll.x {
                    scroll.x = cursor_pos.x;
                } else if reveal && cursor_pos.x + margin > scroll.x + bounds.size.width {
                    scroll.x = cursor_pos.x + margin - bounds.size.width;
                }
                scroll.x = scroll.x.clamp(px(0.), max);
                scroll.y = px(0.);
            }
            (layout, scroll, cursor_pos, selections)
        };
        self.input.update(cx, |input, _| {
            input.scroll = scroll;
            input.reveal = false;
        });

        let origin = bounds.origin - scroll;
        let lh = layout.line_height;
        // At the end of a full line, inside the field rather than cut off.
        let last = bounds.right() - CURSOR_WIDTH;
        let mut at = origin + cursor_pos;
        if !self.in_place && at.x > last {
            at.x = last.max(bounds.left());
        }
        let cursor = fill(Bounds::new(at, size(CURSOR_WIDTH, lh)), self.cursor_color);
        let selections = selections
            .into_iter()
            .map(|r| fill(Bounds::new(origin + r.origin, r.size), self.selection_color))
            .collect::<Vec<_>>();
        let has_selection = !selections.is_empty();
        PrepaintState { layout: Some(layout), cursor: (!has_selection).then_some(cursor), selections, origin }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (focus_handle, read_only) = {
            let input = self.input.read(cx);
            (input.focus_handle.clone(), input.mode.read_only())
        };
        if !read_only {
            window.handle_input(&focus_handle, ElementInputHandler::new(bounds, self.input.clone()), cx);
        }
        let state = self.input.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == gpui::DispatchPhase::Bubble && state.read(cx).drag.is_some() {
                state.update(cx, |s, _| s.on_mouse_move(event, window));
            }
        });
        let layout = prepaint.layout.take().expect("prepaint shaped the text");
        let origin = prepaint.origin;
        let mut seen = bounds;
        if self.in_place {
            // What sticks out of the text's box, as slanted letters do, and
            // the cursor after a full line. Unless there is more to scroll to.
            let over = window.text_style().font_size.to_pixels(window.rem_size()) * 0.3 + CURSOR_WIDTH;
            let fits = layout.height() <= bounds.size.height + px(0.5);
            let over = point(over, if fits { over } else { px(0.) });
            seen = Bounds::from_corners(bounds.origin - over, bounds.bottom_right() + over);
        }
        window.with_content_mask(Some(ContentMask { bounds: seen }), |window| {
            for selection in prepaint.selections.drain(..) {
                window.paint_quad(selection)
            }
            for l in &layout.lines {
                let line_origin = origin + point(px(0.), l.y);
                let aligned_in = Bounds::new(line_origin, size(layout.width, layout.height()));
                // Skip lines entirely outside the field.
                if line_origin.y > bounds.bottom()
                    || line_origin.y + layout.line_height * (l.rows as f32) < bounds.top()
                {
                    continue;
                }
                l.line
                    .paint(line_origin, layout.line_height, layout.align, Some(aligned_in), window, cx)
                    .expect("text paint failed");
            }
            if focus_handle.is_focused(window)
                && !read_only
                && let Some(cursor) = prepaint.cursor.take()
            {
                window.paint_quad(cursor);
            }
        });
        self.input.update(cx, |input, _| {
            input.layout = Some(layout);
            input.last_bounds = Some(bounds);
        });
    }
}

/// Rectangles covering the display range `selected`, one per visual row,
/// relative to the text origin. Middle rows span `full_width`.
fn selection_rects(layout: &TextLayout, selected: Range<usize>, full_width: Pixels) -> Vec<Bounds<Pixels>> {
    let lh = layout.line_height;
    let start = layout.position(selected.start);
    let end = layout.position(selected.end);
    if start.y == end.y {
        return vec![Bounds::from_corners(start, point(end.x, end.y + lh))];
    }
    let mut rects = vec![Bounds::from_corners(start, point(full_width, start.y + lh))];
    let mut y = start.y + lh;
    while y < end.y {
        rects.push(Bounds::new(point(px(0.), y), size(full_width, lh)));
        y += lh;
    }
    rects.push(Bounds::from_corners(point(layout.row_left(end.y), end.y), point(end.x, end.y + lh)));
    rects
}

/// `FluentBuilder::when` without the import, for the accessibility chain.
trait WhenAria: Sized {
    fn when_aria(self, condition: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if condition { f(self) } else { self }
    }
}
impl<T> WhenAria for T {}

#[cfg(test)]
mod fuzz {
    //! Random edits, moves and IME calls with awkward text; every step must
    //! leave the editor consistent.
    use super::*;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n.max(1) as u64) as usize
        }
    }

    const PIECES: &[&str] = &[
        "a",
        "Z",
        " ",
        "é",
        "e\u{301}",
        "👩‍👩‍👧",
        "🇮🇳",
        "中文",
        "مرحبا",
        "\n",
        "\r\n",
        "--",
        "😀",
        "\u{200d}",
        "ab cd",
        "",
    ];

    fn check(s: &InputState, step: usize, op: &str) {
        let len = s.content.len();
        let r = &s.selected_range;
        let ctx =
            || format!("step {step} after {op}: {:?} sel {:?} marked {:?}", s.content, r, s.marked_range);
        assert!(r.start <= r.end && r.end <= len, "selection out of order or bounds, {}", ctx());
        assert!(s.content.is_char_boundary(r.start) && s.content.is_char_boundary(r.end), "{}", ctx());
        if let Some(m) = &s.marked_range {
            assert!(m.start <= m.end && m.end <= len, "marked range out of bounds, {}", ctx());
            assert!(s.content.is_char_boundary(m.start) && s.content.is_char_boundary(m.end), "{}", ctx());
        }
        if !s.mode.multiline() {
            assert!(!s.content.contains(['\n', '\r']), "newline in a single-line field, {}", ctx());
        }
        assert_eq!(s.value.get_untracked(), s.content, "signal out of sync, {}", ctx());
    }

    fn run(cx: &mut gpui::TestAppContext, mode: Mode, masked: bool, seed: u64) {
        let cx = cx.add_empty_window();
        let (_root, value) = ripplet_reactive::Root::new(|| signal(String::new()));
        let state = cx.update(|_, cx| {
            cx.new(|cx| InputState {
                focus_handle: cx.focus_handle(),
                content: String::new(),
                selected_range: 0..0,
                selection_reversed: false,
                marked_range: None,
                goal_x: None,
                layout: None,
                shaped: Shaped::default(),
                last_bounds: None,
                scroll: point(px(0.), px(0.)),
                reveal: true,
                drag: None,
                masked,
                mode,
                history: History::default(),
                value,
                revision: signal(0),
            })
        });
        let mut rng = Rng(seed);
        for step in 0..3000 {
            let op = rng.below(24);
            let piece = PIECES[rng.below(PIECES.len())].to_string();
            let len16 = state.read_with(cx, |s, _| s.content.encode_utf16().count());
            // Ranges a platform IME might send: in bounds, past the end, or reversed.
            let mut r = || {
                let a = rng.below(len16 + 3);
                let b = rng.below(len16 + 3);
                if rng.below(4) == 0 { a.max(b)..a.min(b) } else { a.min(b)..a.max(b) }
            };
            let (r1, r2) = (r(), r());
            let name = format!("op {op} {piece:?} {r1:?} {r2:?}");
            cx.update(|window, cx| {
                state.update(cx, |s, cx| match op {
                    0..=3 => s.replace_text_in_range(None, &piece, window, cx),
                    4 => s.replace_text_in_range(Some(r1), &piece, window, cx),
                    5 => s.replace_and_mark_text_in_range(Some(r1), &piece, Some(r2), window, cx),
                    6 => s.replace_and_mark_text_in_range(None, &piece, None, window, cx),
                    7 => s.unmark_text(window, cx),
                    8 => s.set_selected_text_range(r1, window, cx),
                    9 => {
                        let mut actual = None;
                        let _ = s.text_for_range(r1, &mut actual, window, cx);
                    }
                    10 => s.left(&Left, window, cx),
                    11 => s.right(&Right, window, cx),
                    12 => s.word_left(&WordLeft, window, cx),
                    13 => s.word_right(&WordRight, window, cx),
                    14 => s.select_left(&SelectLeft, window, cx),
                    15 => s.select_word_right(&SelectWordRight, window, cx),
                    16 => s.backspace(&Backspace, window, cx),
                    17 => s.delete(&Delete, window, cx),
                    18 => s.delete_word_left(&DeleteWordLeft, window, cx),
                    19 => s.select_all(&SelectAll, window, cx),
                    20 => s.undo(&Undo, window, cx),
                    21 => s.redo(&Redo, window, cx),
                    22 => s.home(&Home, window, cx),
                    _ => s.end(&End, window, cx),
                })
            });
            state.read_with(cx, |s, _| check(s, step, &name));
            let read = cx
                .update(|window, cx| state.update(cx, |s, cx| s.text_for_range(0..1, &mut None, window, cx)));
            assert_eq!(read.is_none(), masked, "input methods can't read a password");
        }
        // Undoing everything and redoing everything returns to the end state.
        cx.update(|window, cx| state.update(cx, |s, cx| s.unmark_text(window, cx)));
        let end = state.read_with(cx, |s, _| s.content.clone());
        let steps = state.read_with(cx, |s, _| s.history.undo.len());
        for _ in 0..steps {
            cx.update(|window, cx| state.update(cx, |s, cx| s.undo(&Undo, window, cx)));
        }
        for _ in 0..steps {
            cx.update(|window, cx| state.update(cx, |s, cx| s.redo(&Redo, window, cx)));
        }
        state.read_with(cx, |s, _| {
            assert_eq!(s.content, end, "seed {seed}: undo all then redo all");
            check(s, usize::MAX, "undo/redo round trip");
        });
    }

    #[gpui::test]
    fn single_line_survives_random_editing(cx: &mut gpui::TestAppContext) {
        for seed in 1..=8u64 {
            run(cx, Mode::SingleLine, false, seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        }
    }

    #[gpui::test]
    fn multi_line_survives_random_editing(cx: &mut gpui::TestAppContext) {
        for seed in 1..=8u64 {
            run(
                cx,
                Mode::MultiLine { min_rows: 1, max_rows: 10 },
                false,
                seed.wrapping_mul(0xD1B5_4A32_D192_ED03),
            );
        }
    }

    #[gpui::test]
    fn masked_field_survives_random_editing(cx: &mut gpui::TestAppContext) {
        for seed in 1..=4u64 {
            run(cx, Mode::SingleLine, true, seed.wrapping_mul(0x94D0_49BB_1331_11EB));
        }
    }
}
