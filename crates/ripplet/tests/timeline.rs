//! Clips on tracks.

use std::cell::Cell;
use std::rc::Rc;

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{click, drag, mount, press, settle};

fn sized(child: impl IntoElement) -> Div {
    div().w(px(600.)).h(px(400.)).child(child)
}

#[gpui::test]
fn timeline_clips_move_snap_trim_and_undo(cx: &mut TestAppContext) {
    let clips = signal(vec![Clip::new(1, 0, 0., 2., "A"), Clip::new(2, 1, 4., 1., "B")]);
    let history = UndoHistory::new();
    history.track(clips);
    let slot = Rc::new(Cell::new(None));
    let out = slot.clone();
    let cx = mount(cx, move || {
        component(move || {
            let time = Timeline::new();
            out.set(Some(time));
            move |_, _| {
                sized(timeline("time", time, clips, ["Video", "Sound"]).frame_rate(10.).history(history))
            }
        })
    });
    settle(cx);
    let time = slot.get().unwrap();
    // 60 px a second. B is 60 px wide; -1.93 of its widths brings it near A's end.
    drag(cx, "time-clip-2", (0.5, 0.5), (0.5 - 1.93, -0.6), 6);
    let b = clips.with_untracked(|c| c[1].clone());
    assert_eq!((b.start, b.track, b.length), (2., 0, 1.), "snapped to A's end, on its track");
    assert_eq!(history.steps().len(), 1, "one drag is one step");
    // Trim A's end by half a second.
    drag(cx, "time-clip-1", (0.98, 0.5), (0.73, 0.5), 6);
    let a = clips.with_untracked(|c| c[0].clone());
    assert!(a.start == 0. && (a.length - 1.5).abs() < 0.05, "{a:?}");
    history.undo();
    history.undo();
    assert_eq!(clips.with_untracked(|c| (c[0].length, c[1].start, c[1].track)), (2., 4., 1));

    drag(cx, "time-ruler", (0.0, 0.5), (0.5, 0.5), 4);
    let ruler = f32::from(cx.debug_bounds("time-ruler").unwrap().size.width);
    assert!((time.playhead().get_untracked() - ruler / 120.).abs() < 0.11);
    click(cx, "time-clip-1");
    press(cx, "home right right");
    assert!((time.playhead().get_untracked() - 0.2).abs() < 1e-4);
    press(cx, "delete");
    assert_eq!(clips.with_untracked(Vec::len), 1);
    history.undo();
    assert_eq!(clips.with_untracked(Vec::len), 2);
}
