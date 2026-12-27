# Pro controls

Creative and technical tools need more than buttons and text fields. Ripplet's
`widgets` module has the controls image editors, audio tools and CAD apps are
built from. Each one is bound to a signal: it shows the signal's value and
writes edits back, so the rest of the app just reads the signal.

```rust,no_run
use ripplet::prelude::*;

component(|| {
    let size = signal(24.0f32);
    let opacity = signal(100.0f32);
    let color = signal(hsla(0.6, 0.8, 0.5, 1.0));
    move |_, _| {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(slider("size", size, 1.0..=500.0).step(1.0))
            .child(number_field("opacity", opacity).label("Opacity").range(0.0, 100.0).suffix("%"))
            .child(color_picker("color", color))
    }
})
# ;
```

## Numbers: `slider` and `number_field`

`slider(id, value, range)` drags across a range; `.step(s)` snaps to multiples
of `s`. Arrow keys move it by a step.

`number_field(id, value)` is the compact field of pro tools:

* `.label("Size")` shows a label inside the field. **Drag the label to scrub**
  the value, as in Photoshop or Blender.
* `.range(min, max)` clamps, `.step(s)` sets the arrow-key and scrub increment,
  `.precision(digits)` the decimals shown, `.suffix("px")` a unit.
* Typing a value and pressing Enter (or leaving the field) commits it.

Both take any `Signal<f32>`. For an integer or `f64` setting, keep an `f32`
signal for the control and convert where you use it, or use a
[property inspector](inspector.md), which does that for you.

## Colour: `color_picker`

`color_picker(id, color)` edits a `Signal<Hsla>` with a saturation/value
field, hue and alpha strips and a hex field. `.no_alpha()` hides the alpha
strip for opaque colours.

## Curves and gradients

`curves(id, points)` edits a tone curve: a `Signal<Vec<(f32, f32)>>` of
control points in `0..=1`, kept sorted. Click to add a point, drag to move
it, drag it off the edge to remove it. The curve between points is monotone,
so it never overshoots; evaluate it yourself with `curve_eval(&points, x)`.

* `.histogram(move || bins())` draws a histogram behind the curve, read when it renders.
* `.color(c)` tints the curve (for per-channel curves), `.size(px)` sets its size.

`gradient_editor(id, stops, selected)` edits a `Signal<Vec<GradientStop>>`:
drag stops, click the bar to add one, select one to recolour it. Sample the
result with `gradient_sample(&stops, t)`.

## Undo

Every control here takes `.history(history, "label")`. Each gesture, such as a
whole slider drag, a scrub, or a curve point move, becomes **one** undo step in
that [`UndoHistory`](commands.md), however many values it passed through.

```rust,no_run
# use ripplet::prelude::*;
# struct Brush { size: Signal<f32> }
# let brush = Brush { size: signal(1.) };
# let history = UndoHistory::new();
slider("size", brush.size, 1.0..=500.0).history(history, "Brush size")
# ;
```

## Your own controls: `drag_area`

For controls Ripplet doesn't have, `drag_area(id, on_drag)` gives you pointer
drags that keep tracking when the pointer leaves the element:

```rust,no_run
# use ripplet::prelude::*;
# let (grab, angle) = (signal(0.0f32), signal(0.0f32));
drag_area("dial", move |e: &DragEvent, _, _| match e.phase {
    DragPhase::Start => grab.set(angle.get()),
    DragPhase::Move => angle.set(grab.get() + f32::from(e.local.x - e.start.x)),
    DragPhase::End => {}
    _ => {}
})
.size(px(64.))
# ;
```

A `DragEvent` carries the phase, button, window and local positions, where
the drag started, the movement since the last event, the area's bounds, the
modifier keys and the click count. `DragPhase` may grow, so keep a `_` arm.
