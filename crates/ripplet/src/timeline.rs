//! A timeline of clips on tracks, for video, sound and animation.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # fn main() {
//! component(|| {
//!     let time = Timeline::new();
//!     let clips = signal(vec![
//!         Clip::new(1, 0, 0.0, 4.0, "Intro"),
//!         Clip::new(2, 1, 1.5, 6.0, "Music"),
//!     ]);
//!     let history = UndoHistory::new();
//!     history.track(clips);
//!     move |_, _| timeline("edit", time, clips, ["Video", "Sound"]).frame_rate(24.).history(history)
//! })
//! # ;
//! # }
//! ```
//!
//! Drag clips to move them, also between tracks, and their ends to trim
//! them. They snap to other clips and the playhead; hold Alt for free
//! movement. Click or drag in the ruler to move the playhead, or use ← and
//! → for a frame at a time. The wheel moves through time and, with Ctrl or
//! ⌘, zooms. Delete removes the selected clip.
//!
//! By keyboard, ↑ and ↓ select the clip before and after, in order of time;
//! Alt with an arrow moves it by a frame or a track, and \[ and \] trim its
//! start and end to the playhead. Shift makes steps of ten frames. A screen
//! reader is told what was selected.
//!
//! Clips may overlap; what that means is up to the app.

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, Bounds, CursorStyle, ElementId, Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, Pixels, Point, RenderOnce, ScrollDelta, ScrollEvent, SharedString,
    StatefulInteractiveElement, Styled, Window, canvas, div, fill, point, px, size,
};
use ripplet_reactive::{Signal, signal};

use crate::focus::focus_ring;
use crate::history::UndoHistory;
use crate::pointer::{DragEvent, DragPhase, drag_area};
use crate::ui::{Theme, use_theme};
use crate::widgets::Recorder;

const RULER: f32 = 24.;
const HEADS: f32 = 110.;
/// How near an end a press trims instead of moves.
const EDGE: f32 = 6.;

/// Something on a track from one moment to another.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Clip {
    /// Unique among the timeline's clips.
    pub id: u64,
    /// The track's number, from the top.
    pub track: usize,
    /// When it begins, in seconds.
    pub start: f32,
    /// How long it is, in seconds.
    pub length: f32,
    /// What it says.
    pub label: SharedString,
    /// Its colour; the theme's accent if not set.
    pub color: Option<Hsla>,
}

impl Clip {
    /// A clip on `track` from `start`, `length` seconds long.
    pub fn new(id: u64, track: usize, start: f32, length: f32, label: impl Into<SharedString>) -> Clip {
        Clip { id, track, start, length, label: label.into(), color: None }
    }

    /// Sets its colour.
    pub fn color(mut self, color: Hsla) -> Clip {
        self.color = Some(color);
        self
    }

    /// When it ends, in seconds.
    pub fn end(&self) -> f32 {
        self.start + self.length
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Grip {
    Move,
    Start,
    End,
}

/// The clip being dragged, as it was, and where it was taken.
#[derive(Clone, PartialEq)]
struct Held {
    clip: Clip,
    grip: Grip,
    from: Point<Pixels>,
    /// Whether it went far enough to be a drag and not a click.
    moved: bool,
}

/// How far the pointer moves before a press becomes a drag.
const SLACK: f32 = 3.;

/// Changes a clip in place.
type Change = Box<dyn FnOnce(&mut Clip)>;

/// The state of a [`timeline`]. Create it in setup. A cheap handle: copies
/// share the same state.
#[derive(Clone, Copy)]
pub struct Timeline {
    playhead: Signal<f32>,
    zoom: Signal<f32>,
    scroll: Signal<f32>,
    selected: Signal<Option<u64>>,
    held: Signal<Option<Held>>,
    width: Signal<f32>,
}

impl Timeline {
    /// Starts at 0, showing 60 pixels per second.
    #[allow(clippy::new_without_default)] // it creates signals
    pub fn new() -> Timeline {
        Timeline {
            playhead: signal(0.),
            zoom: signal(60.),
            scroll: signal(0.),
            selected: signal(None),
            held: signal(None),
            width: signal(0.),
        }
    }

    /// The current time in seconds. Set it to seek, or from a clock to play.
    pub fn playhead(&self) -> Signal<f32> {
        self.playhead
    }

    /// Pixels per second.
    pub fn zoom(&self) -> Signal<f32> {
        self.zoom
    }

    /// The time at the left edge, in seconds.
    pub fn scroll(&self) -> Signal<f32> {
        self.scroll
    }

    /// The selected clip's id.
    pub fn selected(&self) -> Signal<Option<u64>> {
        self.selected
    }

    fn zoom_around(&self, zoom: f32, x: f32) {
        let (old, scroll) = (self.zoom.get_untracked(), self.scroll.get_untracked());
        let zoom = zoom.clamp(0.5, 4000.);
        self.zoom.set(zoom);
        self.scroll.set((scroll + x / old - x / zoom).max(0.));
    }

    /// Zooms and scrolls so that everything from 0 to `length` seconds shows.
    pub fn fit(&self, length: f32) {
        let width = self.width.get_untracked();
        if width > 0. && length > 0. {
            self.zoom.set((width * 0.95 / length).clamp(0.5, 4000.));
            self.scroll.set(0.);
        }
    }
}

/// Clips on named tracks. Call in render.
pub fn timeline<S: Into<SharedString>>(
    id: impl Into<SharedString>,
    state: Timeline,
    clips: Signal<Vec<Clip>>,
    tracks: impl IntoIterator<Item = S>,
) -> TimelineView {
    let (zoom, scroll, width) = (state.zoom.get(), state.scroll.get(), state.width.get());
    // The dragged one stays, or its drag would end at the view's edge.
    let held = state.held.with_untracked(|h| h.as_ref().map(|h| h.clip.id));
    let in_view = |c: &Clip| (c.end() - scroll) * zoom >= 0. && (c.start - scroll) * zoom <= width;
    // Only those are copied: this runs on every frame while it plays.
    let shown = clips.with(|all| all.iter().filter(|c| in_view(c) || held == Some(c.id)).cloned().collect());
    TimelineView {
        id: id.into(),
        state,
        clips,
        tracks: tracks.into_iter().map(Into::into).collect(),
        height: 40.,
        fps: 30.,
        recorder: Recorder(None),
        shown,
        playhead: state.playhead.get(),
        zoom,
        scroll,
        selected: state.selected.get(),
        width,
        theme: use_theme(),
    }
}

/// Builder returned by [`timeline`].
#[derive(IntoElement)]
pub struct TimelineView {
    id: SharedString,
    state: Timeline,
    clips: Signal<Vec<Clip>>,
    tracks: Vec<SharedString>,
    height: f32,
    fps: f32,
    recorder: Recorder,
    /// The clips in view. Read when built: `render` runs later, outside the component.
    shown: Vec<Clip>,
    playhead: f32,
    zoom: f32,
    scroll: f32,
    selected: Option<u64>,
    width: f32,
    theme: Theme,
}

impl TimelineView {
    /// Times are rounded to frames of this rate (30 a second if not set).
    pub fn frame_rate(mut self, fps: f32) -> Self {
        self.fps = fps.max(0.01);
        self
    }
    /// The height of a track in pixels (40 if not set).
    pub fn track_height(mut self, height: f32) -> Self {
        self.height = height.max(12.);
        self
    }
    /// Makes each drag and deletion one undo step. The history needs to
    /// track the clips.
    pub fn history(mut self, history: UndoHistory) -> Self {
        self.recorder = Recorder(Some((history, crate::i18n::tr("Edit clip"))));
        self
    }
}

/// `clip` as dragged `dx` seconds and `rows` tracks, with its ends snapped to
/// `marks` within `reach` seconds.
fn dragged(held: &Held, dx: f32, rows: i64, tracks: usize, fps: f32, marks: &[f32], reach: f32) -> Clip {
    let frame = 1. / fps;
    let on_frame = |t: f32| (t * fps).round() / fps;
    // How far to the nearest mark, if one is in reach.
    let pull = |t: f32| {
        let distances = marks.iter().map(|m| m - t).filter(|d| d.abs() <= reach);
        distances.min_by(|a, b| a.abs().total_cmp(&b.abs()))
    };
    let mut clip = held.clip.clone();
    match held.grip {
        Grip::Move => {
            let start = clip.start + dx;
            let pulls = [pull(start), pull(start + clip.length)].into_iter().flatten();
            let snapped = pulls.min_by(|a, b| a.abs().total_cmp(&b.abs()));
            clip.start = snapped.map_or_else(|| on_frame(start), |d| start + d).max(0.);
            let track = (clip.track as i64 + rows).clamp(0, tracks.saturating_sub(1) as i64);
            clip.track = track as usize;
        }
        Grip::Start => {
            let end = clip.end();
            let start = clip.start + dx;
            let start = pull(start).map_or_else(|| on_frame(start), |d| start + d);
            clip.start = start.clamp(0., (end - frame).max(0.));
            clip.length = end - clip.start;
        }
        Grip::End => {
            let end = clip.end() + dx;
            let end = pull(end).map_or_else(|| on_frame(end), |d| end + d);
            clip.length = (end - clip.start).max(frame);
        }
    }
    clip
}

/// Seconds between labelled marks, at least 70 pixels apart.
fn mark_step(zoom: f32) -> f32 {
    const STEPS: [f32; 16] =
        [0.1, 0.2, 0.5, 1., 2., 5., 10., 15., 30., 60., 120., 300., 600., 1800., 3600., 7200.];
    STEPS.into_iter().find(|s| s * zoom >= 70.).unwrap_or(14400.)
}

fn clock(seconds: f32, step: f32) -> String {
    // Rounded before it is taken apart: 1.97 is 2.0, not 1 and 10 tenths.
    let tenths = (f64::from(seconds) * 10.).round() as i64;
    let whole = if step < 1. { tenths / 10 } else { seconds.floor() as i64 };
    let (minutes, rest) = (whole / 60, whole % 60);
    if step < 1. { format!("{minutes}:{rest:02}.{}", tenths % 10) } else { format!("{minutes}:{rest:02}") }
}

impl RenderOnce for TimelineView {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let TimelineView {
            id,
            state,
            clips,
            tracks,
            height,
            fps,
            recorder,
            shown,
            playhead,
            zoom,
            scroll,
            selected,
            width,
            theme: t,
        } = self;
        let selector = id.to_string();
        let x_of = move |time: f32| (time - scroll) * zoom;
        let step = mark_step(zoom);
        let first = (scroll / step).floor() as i64;
        let last = ((scroll + width / zoom) / step).ceil() as i64;
        let count = tracks.len();

        let ruler = drag_area(ElementId::Name(format!("{id}-ruler").into()), move |e: &DragEvent, _, _| {
            if e.button == MouseButton::Left && e.phase != DragPhase::End {
                let time = scroll + f32::from(e.local.x) / zoom;
                state.playhead.set(((time * fps).round() / fps).max(0.));
            }
        })
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(px(RULER))
        .bg(t.surface)
        .border_b_1()
        .border_color(t.border)
        .text_size(px(10.))
        .text_color(t.muted)
        .cursor_pointer()
        .children((first..=last).map(|i| {
            let time = i as f32 * step;
            let mark = div().absolute().left(px(x_of(time))).top_0().h_full().pl_1().border_l_1();
            mark.border_color(t.border).child(clock(time, step))
        }));

        let lanes = canvas(
            |_, _, _| {},
            move |b, _, window, _| {
                for track in 0..count {
                    let top = b.top() + px(track as f32 * height + height - 1.);
                    let line = Bounds::new(point(b.left(), top), size(b.size.width, px(1.)));
                    window.paint_quad(fill(line, t.border));
                }
                for i in first..=last {
                    let line = Bounds::new(
                        point(b.left() + px(x_of(i as f32 * step).round()), b.top()),
                        size(px(1.), b.size.height),
                    );
                    window.paint_quad(fill(line, t.border.opacity(0.5)));
                }
            },
        )
        .absolute()
        .top(px(RULER))
        .left_0()
        .w_full()
        .h(px(count as f32 * height));

        let clip_id = id.clone();
        let clip_recorder = recorder.clone();
        let boxes = shown.into_iter().map(|clip| {
            let color = clip.color.unwrap_or(t.accent);
            let on = selected == Some(clip.id);
            let wide = clip.length * zoom;
            let key = format!("{clip_id}-clip-{}", clip.id);
            let recorder = clip_recorder.clone();
            let (label, track, start) = (clip.label.clone(), clip.track, clip.start);
            let edge = || div().absolute().top_0().h_full().w(px(EDGE)).cursor(CursorStyle::ResizeLeftRight);
            drag_area(ElementId::Name(key.clone().into()), move |e: &DragEvent, _, _| match e.phase {
                DragPhase::Start if e.button == MouseButton::Left => {
                    let x = f32::from(e.local.x);
                    // On a tiny clip the ends would leave nothing to move it by.
                    let grip = match wide > 3. * EDGE {
                        true if x < EDGE => Grip::Start,
                        true if x > wide - EDGE => Grip::End,
                        _ => Grip::Move,
                    };
                    state.selected.set(Some(clip.id));
                    state.held.set(Some(Held { clip: clip.clone(), grip, from: e.position, moved: false }));
                }
                DragPhase::Move => {
                    let Some(held) = state.held.get_untracked() else { return };
                    let moved = e.position - held.from;
                    if !held.moved {
                        if f32::from(moved.x).hypot(moved.y.into()) < SLACK {
                            return;
                        }
                        state.held.set(Some(Held { moved: true, ..held.clone() }));
                    }
                    let mut marks = Vec::new();
                    if !e.modifiers.alt {
                        marks.extend([0., state.playhead.get_untracked()]);
                        clips.with_untracked(|all| {
                            for c in all.iter().filter(|c| c.id != held.clip.id) {
                                marks.extend([c.start, c.end()]);
                            }
                        });
                    }
                    let rows = (f32::from(moved.y) / height).round() as i64;
                    let dx = f32::from(moved.x) / zoom;
                    let new = dragged(&held, dx, rows, count, fps, &marks, 8. / zoom);
                    let now = clips.with_untracked(|all| all.iter().find(|c| c.id == new.id).cloned());
                    if now.is_some_and(|now| now != new) {
                        recorder.edit(&key, || {
                            clips.update(|all| {
                                if let Some(c) = all.iter_mut().find(|c| c.id == new.id) {
                                    *c = new;
                                }
                            })
                        });
                    }
                }
                DragPhase::End if state.held.get_untracked().is_some() => {
                    state.held.set(None);
                    recorder.end();
                }
                _ => {}
            })
            .absolute()
            .left(px(x_of(start)))
            .top(px(RULER + track as f32 * height + 3.))
            .w(px(wide.max(2.)))
            .h(px(height - 7.))
            .overflow_hidden()
            .rounded_sm()
            .bg(color.opacity(0.35))
            .border_1()
            .border_color(if on { t.text } else { color })
            .px_2()
            .flex()
            .items_center()
            .text_xs()
            .text_color(t.text)
            .cursor(CursorStyle::OpenHand)
            .child(div().truncate().child(label))
            .when(wide > 3. * EDGE, |d| d.child(edge().left_0()).child(edge().right_0()))
        });
        let boxes = boxes.collect::<Vec<_>>();

        let head = div()
            .absolute()
            .left(px(x_of(playhead).round()))
            .top_0()
            .w(px(1.))
            .h(px(RULER + count as f32 * height))
            .bg(t.danger)
            .child(div().absolute().top_0().left(px(-4.)).size(px(9.)).rounded_full().bg(t.danger));

        let corner = Rc::new(Cell::new(px(0.)));
        let left = corner.clone();
        let content = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .on_scroll(move |e: &ScrollEvent, window, cx| {
                let line = f32::from(window.line_height());
                let (dx, dy) = match e.delta {
                    ScrollDelta::Pixels(p) => (p.x.into(), p.y.into()),
                    ScrollDelta::Lines(l) => (line * l.x, line * l.y),
                };
                if e.modifiers.secondary(cx) || e.modifiers.control {
                    let x = f32::from(e.position.x - left.get());
                    state.zoom_around(state.zoom.get_untracked() * (dy / 160.).exp(), x);
                } else {
                    let d = if dx == 0. { dy } else { dx };
                    state.scroll.update(|s| *s = (*s - d / zoom).max(0.));
                }
                cx.stop_propagation();
            })
            .child(
                canvas(
                    move |b, _, _| {
                        corner.set(b.left());
                        if state.width.is_alive() {
                            state.width.set(b.size.width.into());
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .when(width > 0., |d| {
                d.child(lanes).children(boxes).child(ruler).children((x_of(playhead) >= 0.).then_some(head))
            });

        let heads = tracks.clone();
        let names = div()
            .flex_none()
            .w(px(HEADS))
            .border_r_1()
            .border_color(t.border)
            .bg(t.surface)
            .text_xs()
            .child(div().h(px(RULER)).border_b_1().border_color(t.border))
            .children(tracks.into_iter().map(|name| {
                let row = div().flex().items_center().h(px(height)).px_2().border_b_1();
                row.border_color(t.border).text_color(t.muted).child(div().truncate().child(name))
            }));

        div()
            .id(ElementId::Name(id))
            .debug_selector(move || selector.clone())
            .focusable()
            .tab_stop(true)
            .role(gpui::Role::Group)
            .aria_label(crate::i18n::tr("Timeline"))
            .focus_visible(move |s| focus_ring(s, &t))
            .on_key_down(move |e: &KeyDownEvent, window, cx| {
                let frames = if e.keystroke.modifiers.shift { 10. } else { 1. };
                let key = e.keystroke.key.as_str();
                let edit = |change: Change| {
                    let Some(id) = state.selected.get_untracked() else { return };
                    recorder.edit("key-clip", || {
                        clips.update(|all| {
                            if let Some(clip) = all.iter_mut().find(|c| c.id == id) {
                                change(clip);
                            }
                        })
                    });
                    recorder.end();
                };
                match key {
                    "left" | "right" if e.keystroke.modifiers.alt => {
                        let by = if key == "left" { -frames } else { frames };
                        edit(Box::new(move |c| c.start = (((c.start * fps).round() + by) / fps).max(0.)));
                    }
                    "up" if e.keystroke.modifiers.alt => {
                        edit(Box::new(|c| c.track = c.track.saturating_sub(1)));
                    }
                    "down" if e.keystroke.modifiers.alt => {
                        edit(Box::new(move |c| c.track = (c.track + 1).min(count.saturating_sub(1))));
                    }
                    "up" | "down" => {
                        let mut all = clips.get_untracked();
                        all.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.track.cmp(&b.track)));
                        let at = all.iter().position(|c| Some(c.id) == state.selected.get_untracked());
                        let next = match at {
                            None => 0,
                            Some(at) if key == "up" => at.saturating_sub(1),
                            Some(at) => (at + 1).min(all.len().saturating_sub(1)),
                        };
                        let Some(clip) = all.get(next) else { return };
                        state.selected.set(Some(clip.id));
                        let track = heads.get(clip.track).cloned().unwrap_or_default();
                        crate::announce::announce(format!(
                            "{}, {track}, {} to {}",
                            clip.label,
                            clock(clip.start, 0.1),
                            clock(clip.end(), 0.1)
                        ));
                    }
                    "[" | "]" => {
                        let to = state.playhead.get_untracked();
                        let first = key == "[";
                        edit(Box::new(move |c| {
                            let (start, end) = if first { (to, c.end()) } else { (c.start, to) };
                            // Only where something of it is left.
                            if end - start >= 0.5 / fps {
                                (c.start, c.length) = (start, end - start);
                            }
                        }));
                    }
                    "left" => state.playhead.update(|p| *p = (((*p * fps).round() - frames) / fps).max(0.)),
                    "right" => state.playhead.update(|p| *p = ((*p * fps).round() + frames) / fps),
                    "home" => {
                        state.playhead.set(0.);
                        state.scroll.set(0.);
                    }
                    "delete" | "backspace" => {
                        let Some(gone) = state.selected.get_untracked() else { return };
                        recorder.edit("delete-clip", || clips.update(|all| all.retain(|c| c.id != gone)));
                        recorder.end();
                        state.selected.set(None);
                    }
                    _ => return,
                }
                window.prevent_default();
                cx.stop_propagation();
            })
            .flex()
            .w_full()
            .h(px(RULER + count as f32 * height))
            .overflow_hidden()
            .bg(t.background)
            .child(names)
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_rounded_as_a_whole() {
        for (seconds, shown) in [(0., "0:00.0"), (1.97, "0:02.0"), (59.96, "1:00.0"), (61.24, "1:01.2")] {
            assert_eq!(clock(seconds, 0.1), shown);
        }
        assert_eq!(clock(59.9, 1.), "0:59");
    }
}
