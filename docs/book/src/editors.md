# Canvases, timelines and data grids

The big pieces of creative and technical tools. Each has a state value you
create in setup, and a function you call in render.

## A canvas to zoom and pan

`Viewport` holds the zoom and position; `viewport` shows content through it:

```rust,no_run
# use ripplet::prelude::*;
# component(|| {
# let picture = std::path::PathBuf::new();
let view = Viewport::new(1600., 1000.); // the content's size

move |_, _| viewport("canvas", view, |map| {
    let page = map.rect(0., 0., 1600., 1000.);
    div().absolute().left(page.left()).top(page.top()).w(page.size.width).h(page.size.height)
        .child(image(picture.clone()))
})
.rulers()
# });
```

* The content gets a `ViewportMap` and places itself with it. `map.point` and
  `map.rect` go from content units to pixels, `map.to_content` the other way,
  for pointer events.
* The wheel pans; Ctrl, ⌘ or Alt with the wheel, or a pinch, zooms around the
  pointer; the middle button drags the view, also over the content.
* It starts with everything in sight and stays so when resized, until someone
  zooms or pans. `view.fit()` goes back to that.
* With `.rulers()`, guides are dragged out of the rulers and back onto them.
  `view.snap(GuideAxis::X, x, 6.)` moves a position onto a guide within six
  pixels. `view.guides()` is a signal to save or track for undo.

## Text on the canvas

`in_place()` turns a `text_area` or `text_input` into the text and nothing
else: no frame, no padding, exactly as tall as its lines. Give it the look the
text has on the canvas, times the zoom, and it edits the text where it stands:

```rust,no_run
# use ripplet::prelude::*;
# use ripplet::gpui::{TextAlign, black, font};
# component(|| {
# let text = signal(String::new());
# let view = Viewport::new(1600., 1000.);
move |_, _| viewport("canvas", view, move |map| {
    let zoom = map.rect(0., 0., 1., 1.).size.width;
    let place = map.rect(100., 80., 400., 0.);
    div().absolute().left(place.left()).top(place.top()).w(place.size.width).child(
        text_area(text)
            .in_place()
            .font(font("Georgia"))
            .text_size(zoom * 24.)
            .line_height(zoom * 32.)
            .text_color(black())
            .text_align(TextAlign::Center),
    )
})
# });
```

If you know where the text's baseline is rather than its top, as in a PDF, put
the field `first_baseline(font, size, line_height, window)` above it.

## A timeline

```rust,no_run
# use ripplet::prelude::*;
# component(|| {
# let history = UndoHistory::new();
let time = Timeline::new();
let clips = signal(vec![Clip::new(1, 0, 0.0, 4.0, "Intro"), Clip::new(2, 1, 1.5, 6.0, "Music")]);
history.track(clips);

move |_, _| timeline("edit", time, clips, ["Video", "Sound"]).frame_rate(24.).history(history)
# });
```

Clips move, also between tracks, and trim at their ends. They snap to each
other and to the playhead, unless Alt is held. Each drag is one undo step. To
play, add each frame's `animation::FrameClock::tick` to `time.playhead()`, or
set it from your decoder's clock.

## A data grid

```rust,no_run
# use ripplet::prelude::*;
# #[derive(Clone, PartialEq)]
# struct Person { name: String, score: u32 }
# component(|| {
# let people = signal(Vec::<Person>::new());
let grid = DataGrid::new(people, [
    Column::new("Name", |p: &Person| p.name.clone())
        .width(220.)
        .sortable()
        .editable(move |row, text| people.update(|all| all[row].name = text)),
    Column::new("Score", |p: &Person| p.score.to_string())
        .align_right()
        .sort_by(|a, b| a.score.cmp(&b.score)),
]);

move |_, _| div().h_full().child(grid.view("people"))
# });
```

* Only the rows in view are built. The source is a signal or memo of a `Vec`,
  as for `virtual_list`; to filter, pass a memo of the matching rows.
* Rows are numbered as in the source, however the grid is sorted.
* Arrows, Page Up and Down, Home and End move the cell cursor. Enter, F2 or a
  double click edits, Escape gives up, and Ctrl or ⌘ C copies the cell.
* `grid.sort()`, `grid.widths()` and `grid.selected()` are signals.
* `Column::view` draws cells your own way; the column's text is still what is
  copied and edited.
