//! Pure frame and render-time bookkeeping for the Performance tab and HUD.
//!
//! Kept free of GPUI and thread-local state so the accounting rules (window
//! trimming, averages, budget counts and grouping by component) are unit
//! tested directly.

use std::collections::{HashMap, VecDeque};
use std::panic::Location;
use std::time::{Duration, Instant};

pub(super) type Loc = &'static Location<'static>;

/// 60 fps frame budget: 16.7 ms.
pub(super) const FRAME_BUDGET: Duration = Duration::from_micros(16_700);
/// Frame statistics cover the last two seconds.
pub(super) const FRAME_WINDOW: Duration = Duration::from_secs(2);
/// Per-component render-time statistics cover the last second.
pub(super) const RENDER_WINDOW: Duration = Duration::from_secs(1);

/// One rendered frame: when it started, how much render time it spent, and
/// how many component renders ran in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FrameSample {
    pub at: Instant,
    pub duration: Duration,
    pub renders: usize,
}

/// Frame-time statistics over the recent window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct FrameSummary {
    pub last: Option<Duration>,
    pub average: Option<Duration>,
    pub worst: Option<Duration>,
    pub over_budget: usize,
    pub frames: usize,
    pub renders_per_frame: f32,
}

/// Recent frame samples, kept for [`FRAME_WINDOW`].
#[derive(Debug, Default)]
pub(super) struct FrameHistory {
    samples: VecDeque<FrameSample>,
}

impl FrameHistory {
    /// Adds a frame and drops samples that fell out of the window.
    pub(super) fn record(&mut self, at: Instant, duration: Duration, renders: usize) {
        self.samples.push_back(FrameSample { at, duration, renders });
        self.trim(at);
    }

    /// Drops samples older than [`FRAME_WINDOW`].
    pub(super) fn trim(&mut self, now: Instant) {
        while self.samples.front().is_some_and(|s| now.saturating_duration_since(s.at) > FRAME_WINDOW) {
            self.samples.pop_front();
        }
    }

    /// Summary of the stored samples plus `current`, the frame still in
    /// progress, if any.
    pub(super) fn summary(&self, now: Instant, current: Option<FrameSample>) -> FrameSummary {
        summarize_frames(self.samples.iter().chain(current.iter()), now)
    }
}

/// Summarises `samples` that fall within [`FRAME_WINDOW`] of `now`.
pub(super) fn summarize_frames<'a>(
    samples: impl IntoIterator<Item = &'a FrameSample>,
    now: Instant,
) -> FrameSummary {
    let mut frames = 0usize;
    let mut total = Duration::ZERO;
    let mut last = None;
    let mut worst: Option<Duration> = None;
    let mut over_budget = 0usize;
    let mut renders = 0usize;
    for sample in samples {
        if now.saturating_duration_since(sample.at) > FRAME_WINDOW {
            continue;
        }
        frames += 1;
        total += sample.duration;
        last = Some(sample.duration);
        worst = Some(worst.map_or(sample.duration, |w| w.max(sample.duration)));
        if sample.duration > FRAME_BUDGET {
            over_budget += 1;
        }
        renders += sample.renders;
    }
    if frames == 0 {
        return FrameSummary::default();
    }
    FrameSummary {
        last,
        average: Some(total / frames as u32),
        worst,
        over_budget,
        frames,
        renders_per_frame: renders as f32 / frames as f32,
    }
}

/// One component render closure completion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RenderEvent {
    pub at: Instant,
    pub location: Loc,
    pub duration: Duration,
    /// Nothing the component reads had changed: an ancestor re-rendered it.
    pub wasted: bool,
}

/// Time one component definition site spent rendering in the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ComponentTime {
    pub location: Loc,
    pub time: Duration,
    pub renders: usize,
    /// Renders in the window where nothing the component reads had changed.
    pub wasted: usize,
}

/// Sums `events` within [`RENDER_WINDOW`] of `now` by component location,
/// slowest first.
pub(super) fn summarize_components<'a>(
    events: impl IntoIterator<Item = &'a RenderEvent>,
    now: Instant,
) -> Vec<ComponentTime> {
    let mut totals: HashMap<Loc, (Duration, usize, usize)> = HashMap::new();
    for event in events {
        if now.saturating_duration_since(event.at) > RENDER_WINDOW {
            continue;
        }
        let entry = totals.entry(event.location).or_default();
        entry.0 += event.duration;
        entry.1 += 1;
        entry.2 += usize::from(event.wasted);
    }
    let mut list: Vec<ComponentTime> = totals
        .into_iter()
        .map(|(location, (time, renders, wasted))| ComponentTime { location, time, renders, wasted })
        .collect();
    list.sort_by(|a, b| {
        b.time
            .cmp(&a.time)
            .then_with(|| b.renders.cmp(&a.renders))
            .then_with(|| location_order(a.location, b.location))
    });
    list
}

/// A stable order for component definition sites, independent of map
/// iteration order.
pub(super) fn location_order(a: Loc, b: Loc) -> std::cmp::Ordering {
    a.file().cmp(b.file()).then_with(|| a.line().cmp(&b.line())).then_with(|| a.column().cmp(&b.column()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn loc() -> Loc {
        Location::caller()
    }

    #[test]
    fn frames_report_last_average_worst_and_budget() {
        let base = Instant::now();
        let samples = [
            FrameSample { at: base, duration: Duration::from_millis(8), renders: 4 },
            FrameSample {
                at: base + Duration::from_millis(500),
                duration: Duration::from_millis(16),
                renders: 6,
            },
            FrameSample {
                at: base + Duration::from_millis(1000),
                duration: Duration::from_millis(24),
                renders: 2,
            },
        ];
        let summary = summarize_frames(&samples, base + Duration::from_millis(1500));
        assert_eq!(summary.frames, 3);
        assert_eq!(summary.last, Some(Duration::from_millis(24)));
        assert_eq!(summary.average, Some(Duration::from_millis(16)));
        assert_eq!(summary.worst, Some(Duration::from_millis(24)));
        assert_eq!(summary.over_budget, 1, "only the 24 ms frame exceeds 16.7 ms");
        assert_eq!(summary.renders_per_frame, 4.0);
    }

    #[test]
    fn budget_boundary_is_inclusive_and_empty_windows_have_no_numbers() {
        let base = Instant::now();
        let on_budget = [FrameSample { at: base, duration: FRAME_BUDGET, renders: 1 }];
        let summary = summarize_frames(&on_budget, base);
        assert_eq!(summary.over_budget, 0);
        assert_eq!(summary.last, Some(FRAME_BUDGET));

        let over = [FrameSample { at: base, duration: FRAME_BUDGET + Duration::from_nanos(1), renders: 1 }];
        assert_eq!(summarize_frames(&over, base).over_budget, 1);

        let empty = summarize_frames(std::iter::empty::<&FrameSample>(), base);
        assert_eq!(empty, FrameSummary::default());
        assert_eq!(empty.average, None);
        assert_eq!(empty.renders_per_frame, 0.0);
    }

    #[test]
    fn frame_history_keeps_only_the_last_two_seconds() {
        let base = Instant::now();
        let mut history = FrameHistory::default();
        history.record(base, Duration::from_millis(40), 3);
        history.record(base + Duration::from_secs(1), Duration::from_millis(10), 5);

        let summary = history.summary(base + Duration::from_secs(2) + Duration::from_nanos(1), None);
        assert_eq!(summary.frames, 1, "the first frame is older than 2 s");
        assert_eq!(summary.last, Some(Duration::from_millis(10)));
        assert_eq!(summary.renders_per_frame, 5.0);

        let current = FrameSample {
            at: base + Duration::from_secs(2),
            duration: Duration::from_millis(12),
            renders: 7,
        };
        let summary = history.summary(base + Duration::from_secs(2), Some(current));
        assert_eq!(summary.frames, 3, "a frame exactly 2 s old is still in the window");
        assert_eq!(summary.last, Some(Duration::from_millis(12)));

        history.trim(base + Duration::from_secs(2) + Duration::from_nanos(1));
        assert_eq!(history.samples.len(), 1);
        history.trim(base + Duration::from_secs(3) + Duration::from_nanos(1));
        assert!(history.samples.is_empty());
    }

    #[test]
    fn components_group_render_time_within_the_last_second() {
        let base = Instant::now();
        let first = loc();
        let second = loc();
        let events = [
            RenderEvent { at: base, location: first, duration: Duration::from_millis(9), wasted: false },
            RenderEvent {
                at: base + Duration::from_millis(100),
                location: first,
                duration: Duration::from_millis(3),
                wasted: true,
            },
            RenderEvent {
                at: base + Duration::from_millis(200),
                location: second,
                duration: Duration::from_millis(2),
                wasted: false,
            },
            RenderEvent {
                at: base + Duration::from_millis(300),
                location: first,
                duration: Duration::from_millis(4),
                wasted: false,
            },
        ];
        let now = base + Duration::from_millis(1100);
        let list = summarize_components(events.iter(), now);
        assert_eq!(list.len(), 2, "the event at base is older than 1 s");
        assert_eq!(
            list[0],
            ComponentTime { location: first, time: Duration::from_millis(7), renders: 2, wasted: 1 }
        );
        assert_eq!(
            list[1],
            ComponentTime { location: second, time: Duration::from_millis(2), renders: 1, wasted: 0 }
        );
    }

    #[test]
    fn component_times_break_ties_by_renders_then_location() {
        let base = Instant::now();
        let first = loc();
        let second = loc();
        let events = [
            RenderEvent { at: base, location: first, duration: Duration::from_millis(2), wasted: false },
            RenderEvent { at: base, location: second, duration: Duration::from_millis(1), wasted: false },
            RenderEvent { at: base, location: second, duration: Duration::from_millis(1), wasted: false },
        ];
        let list = summarize_components(events.iter(), base);
        assert_eq!(list[0].location, second, "same total time: more renders first");
        assert_eq!(list[0].time, Duration::from_millis(2));
        assert_eq!(list[0].renders, 2);
        assert_eq!(list[1].location, first);
        assert_eq!(list[1].renders, 1);
    }
}
