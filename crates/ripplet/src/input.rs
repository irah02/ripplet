//! Single-line text input bound to a `Signal<String>`.
//!
//! ```ignore
//! let name = signal(String::new());
//! // in render:
//! text_input(name).placeholder("Your name").on_submit(move |text| save(text))
//! ```
//!
//! The editing logic (grapheme-aware cursor movement, selection, IME
//! composition, clipboard) follows GPUI's reference `examples/input.rs`.

use std::ops::Range;
use std::panic::Location;
use std::rc::Rc;

use gpui::{
    App, AppContext, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, FocusHandle, GlobalElementId, Hsla, InteractiveElement, IntoElement,
    KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad,
    ParentElement, Pixels, Point, ShapedLine, SharedString, StatefulInteractiveElement, Style, Styled,
    TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill, point, px, relative, size,
};
use ripplet_reactive::{Signal, signal};
use unicode_segmentation::UnicodeSegmentation;

use crate::component::Component;
use crate::ui::use_theme;

actions!(
    ripplet_input,
    [Backspace, Delete, Left, Right, SelectLeft, SelectRight, SelectAll, Home, End, Paste, Cut, Copy, Submit]
);

pub(crate) const KEY_CONTEXT: &str = "RippletInput";

/// `cmd-` on macOS, `ctrl-` elsewhere (GPUI's `secondary-` needs OS info
/// that `KeyBinding::new` does not pass).
macro_rules! secondary {
    ($key:literal) => {
        if cfg!(target_os = "macos") { concat!("cmd-", $key) } else { concat!("ctrl-", $key) }
    };
}
const BULLET: char = '•';

/// Registers the input key bindings. Called by [`crate::init`].
pub(crate) fn bind_keys(cx: &mut App) {
    let ctx = Some(KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, ctx),
        KeyBinding::new("delete", Delete, ctx),
        KeyBinding::new("left", Left, ctx),
        KeyBinding::new("right", Right, ctx),
        KeyBinding::new("shift-left", SelectLeft, ctx),
        KeyBinding::new("shift-right", SelectRight, ctx),
        KeyBinding::new("home", Home, ctx),
        KeyBinding::new("end", End, ctx),
        KeyBinding::new(secondary!("a"), SelectAll, ctx),
        KeyBinding::new(secondary!("v"), Paste, ctx),
        KeyBinding::new(secondary!("c"), Copy, ctx),
        KeyBinding::new(secondary!("x"), Cut, ctx),
        KeyBinding::new("enter", Submit, ctx),
    ]);
}

// ===========================================================================
// Public builder
// ===========================================================================

/// A text field whose content is `value`. Typing updates the signal;
/// setting the signal updates the field.
#[track_caller]
pub fn text_input(value: Signal<String>) -> TextInput {
    TextInput {
        value,
        location: Location::caller(),
        key: None,
        placeholder: SharedString::default(),
        masked: false,
        autofocus: false,
        on_submit: None,
    }
}

/// Builder returned by [`text_input`]. Usable directly as a child element.
pub struct TextInput {
    value: Signal<String>,
    location: &'static Location<'static>,
    key: Option<ElementId>,
    placeholder: SharedString,
    masked: bool,
    autofocus: bool,
    on_submit: Option<Rc<dyn Fn(String)>>,
}

impl TextInput {
    /// Grey hint text shown while the field is empty.
    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// Shows bullets instead of the text, and disables copy and cut.
    pub fn password(mut self) -> Self {
        self.masked = true;
        self
    }

    /// Focuses the field when it first appears.
    pub fn autofocus(mut self) -> Self {
        self.autofocus = true;
        self
    }

    /// Called with the current text when the user presses Enter.
    pub fn on_submit(mut self, f: impl Fn(String) + 'static) -> Self {
        self.on_submit = Some(Rc::new(f));
        self
    }

    /// Explicit identity, for inputs rendered in a list.
    pub fn key(mut self, key: impl Into<ElementId>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Converts the builder into a [`Component`].
    pub fn into_component(self) -> Component {
        let TextInput { value, location, key, placeholder, masked, autofocus, on_submit } = self;
        let component = Component::build(location, move |window: &mut Window, cx: &mut App| {
            let revision = signal(0u64);
            let state = cx.new(|cx| {
                let content = value.get_untracked();
                let end = content.len();
                InputState {
                    focus_handle: cx.focus_handle().tab_stop(true),
                    content,
                    selected_range: end..end,
                    selection_reversed: false,
                    marked_range: None,
                    last_layout: None,
                    last_bounds: None,
                    is_selecting: false,
                    masked,
                    value,
                    revision,
                }
            });
            let focus_handle = state.read(cx).focus_handle.clone();
            if autofocus {
                window.focus(&focus_handle, cx);
            }

            move |window: &mut Window, cx: &mut App| {
                // Re-render on any edit, and adopt external writes to `value`.
                revision.track();
                let external = value.get();
                state.update(cx, |s, _| s.adopt(external));

                let theme = use_theme();
                let focused = focus_handle.is_focused(window);
                let submit = {
                    let state = state.clone();
                    let on_submit = on_submit.clone();
                    move |_: &Submit, _: &mut Window, cx: &mut App| {
                        if let Some(on_submit) = &on_submit {
                            let text = state.read(cx).content.clone();
                            on_submit(text);
                        }
                    }
                };
                let mouse_down = {
                    let state = state.clone();
                    let focus_handle = focus_handle.clone();
                    move |event: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                        window.focus(&focus_handle, cx);
                        state.update(cx, |s, cx| s.on_mouse_down(event, window, cx));
                    }
                };

                div()
                    .id("ripplet-text-input")
                    .key_context(KEY_CONTEXT)
                    .track_focus(&focus_handle)
                    .role(gpui::Role::TextInput)
                    .when_aria(!placeholder.is_empty(), |d| d.aria_placeholder(placeholder.clone()))
                    .when_aria(!masked, |d| d.aria_value(state.read(cx).content.clone()))
                    .cursor(CursorStyle::IBeam)
                    .on_action(act(&state, InputState::backspace))
                    .on_action(act(&state, InputState::delete))
                    .on_action(act(&state, InputState::left))
                    .on_action(act(&state, InputState::right))
                    .on_action(act(&state, InputState::select_left))
                    .on_action(act(&state, InputState::select_right))
                    .on_action(act(&state, InputState::select_all))
                    .on_action(act(&state, InputState::home))
                    .on_action(act(&state, InputState::end))
                    .on_action(act(&state, InputState::paste))
                    .on_action(act(&state, InputState::cut))
                    .on_action(act(&state, InputState::copy))
                    .on_action(submit)
                    .on_mouse_down(MouseButton::Left, mouse_down)
                    .on_mouse_up(MouseButton::Left, act(&state, InputState::on_mouse_up))
                    .on_mouse_up_out(MouseButton::Left, act(&state, InputState::on_mouse_up))
                    .on_mouse_move(act(&state, InputState::on_mouse_move))
                    .flex()
                    .items_center()
                    .w_full()
                    .h(px(36.))
                    .px_3()
                    .rounded_md()
                    .border_1()
                    .border_color(if focused { theme.accent } else { theme.border })
                    .bg(theme.surface)
                    .text_color(theme.text)
                    .text_sm()
                    .child(TextElement {
                        input: state.clone(),
                        placeholder: placeholder.clone(),
                        placeholder_color: theme.muted,
                        cursor_color: theme.accent,
                        selection_color: theme.accent.opacity(0.3),
                    })
            }
        });
        match key {
            Some(key) => component.key(key),
            None => component,
        }
    }
}

impl IntoElement for TextInput {
    type Element = <Component as IntoElement>::Element;

    fn into_element(self) -> Self::Element {
        self.into_component().into_element()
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
// Editing state
// ===========================================================================

struct InputState {
    focus_handle: FocusHandle,
    content: String,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
    masked: bool,
    value: Signal<String>,
    revision: Signal<u64>,
}

impl InputState {
    /// Publishes a change: writes the bound signal (if the text changed) and
    /// bumps the revision so the component re-renders.
    fn changed(&mut self, text_changed: bool, window: &Window) {
        if text_changed {
            window.notify_text_input_changed(&self.focus_handle);
            self.value.set_if_changed(self.content.clone());
        } else {
            window.notify_text_selection_changed(&self.focus_handle);
        }
        self.revision.update(|r| *r += 1);
    }

    /// Takes over a value written to the signal from outside.
    fn adopt(&mut self, external: String) {
        if self.content != external {
            self.content = external;
            let end = self.content.len();
            self.selected_range = end..end;
            self.selection_reversed = false;
            self.marked_range = None;
        }
    }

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

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, _: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), window);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, _: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), window);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, _: &mut Context<Self>) {
        self.move_to(0, window);
        self.select_to(self.content.len(), window)
    }

    fn home(&mut self, _: &Home, window: &mut Window, _: &mut Context<Self>) {
        self.move_to(0, window);
    }

    fn end(&mut self, _: &End, window: &mut Window, _: &mut Context<Self>) {
        self.move_to(self.content.len(), window);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let prev = self.previous_boundary(self.cursor_offset());
            if self.cursor_offset() == prev {
                return;
            }
            self.select_to(prev, window)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let next = self.next_boundary(self.cursor_offset());
            if self.cursor_offset() == next {
                return;
            }
            self.select_to(next, window)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = true;
        window.request_virtual_keyboard();
        let index = self.index_for_mouse_position(event.position);
        if event.modifiers.shift { self.select_to(index, window) } else { self.move_to(index, window) }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, _: &mut Context<Self>) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), window);
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text.replace('\n', " "), window, cx);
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
        if !self.masked && !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.replace_text_in_range(None, "", window, cx)
        }
    }

    fn move_to(&mut self, offset: usize, window: &Window) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.changed(false, window);
    }

    fn select_to(&mut self, offset: usize, window: &Window) {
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

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed { self.selected_range.start } else { self.selected_range.end }
    }

    // ----- display text (masking) ------------------------------------------

    fn display_text(&self) -> String {
        if self.masked {
            std::iter::repeat_n(BULLET, self.content.chars().count()).collect()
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
            index
        }
    }

    fn layout_is_current(&self) -> bool {
        self.last_layout.as_ref().is_some_and(|l| l.text.as_ref() == self.display_text())
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref()) else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        self.display_to_text(line.closest_index_for_x(position.x - bounds.left()))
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

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).rev().find_map(|(i, _)| (i < offset).then_some(i)).unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(i, _)| (i > offset).then_some(i))
            .unwrap_or(self.content.len())
    }
}

impl EntityInputHandler for InputState {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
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
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        self.content = self.content[..range.start].to_owned() + new_text + &self.content[range.end..];
        let cursor = range.start + new_text.len();
        self.selected_range = cursor..cursor;
        self.selection_reversed = false;
        self.marked_range = None;
        self.changed(true, window);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        self.content = self.content[..range.start].to_owned() + new_text + &self.content[range.end..];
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
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if !self.layout_is_current() {
            return None;
        }
        let line = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        Some(Bounds::from_corners(
            point(bounds.left() + line.x_for_index(self.to_display(range.start)), bounds.top()),
            point(bounds.left() + line.x_for_index(self.to_display(range.end)), bounds.bottom()),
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
        let local = self.last_bounds?.localize(&point)?;
        if !self.layout_is_current() {
            return None;
        }
        let index = self.last_layout.as_ref()?.closest_index_for_x(local.x);
        Some(self.offset_to_utf16(self.display_to_text(index)))
    }
}

// ===========================================================================
// Text element: shapes the line, paints selection, text and cursor
// ===========================================================================

struct TextElement {
    input: Entity<InputState>,
    placeholder: SharedString,
    placeholder_color: Hsla,
    cursor_color: Hsla,
    selection_color: Hsla,
}

struct PrepaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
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
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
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
        let input = self.input.read(cx);
        let style = window.text_style();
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

        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window.text_system().shape_line(text, font_size, &runs, None);

        let selected =
            input.to_display(input.selected_range.start)..input.to_display(input.selected_range.end);
        let (selection, cursor) = if selected.is_empty() {
            let x = if input.content.is_empty() {
                px(0.)
            } else {
                line.x_for_index(input.to_display(input.cursor_offset()))
            };
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + x, bounds.top()),
                        size(px(2.), bounds.bottom() - bounds.top()),
                    ),
                    self.cursor_color,
                )),
            )
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        point(bounds.left() + line.x_for_index(selected.start), bounds.top()),
                        point(bounds.left() + line.x_for_index(selected.end), bounds.bottom()),
                    ),
                    self.selection_color,
                )),
                None,
            )
        };
        PrepaintState { line: Some(line), cursor, selection }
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
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(&focus_handle, ElementInputHandler::new(bounds, self.input.clone()), cx);
        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection)
        }
        let line = prepaint.line.take().expect("prepaint shaped the line");
        line.paint(bounds.origin, window.line_height(), gpui::TextAlign::Left, None, window, cx)
            .expect("text paint failed");
        if focus_handle.is_focused(window)
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }
        self.input.update(cx, |input, _| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
        });
    }
}

/// `FluentBuilder::when` without the import, for the accessibility chain.
trait WhenAria: Sized {
    fn when_aria(self, condition: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if condition { f(self) } else { self }
    }
}
impl<T> WhenAria for T {}
