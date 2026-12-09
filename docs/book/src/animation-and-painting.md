# Animation and custom pixels

## Springs and tweens

`ripplet::animation` has the building blocks for motion:

```rust
use ripplet::animation::{FrameClock, Spring, Tween, ease};

let mut clock = FrameClock::new();
let mut zoom = Spring::new(1.0);        // critically damped by default
zoom.set_target(3.0);

// each frame (e.g. in a canvas paint callback):
let dt = clock.tick();                  // seconds, clamped after stalls
zoom.step(dt);
if !zoom.is_settled() { window.request_animation_frame(); }
```

* `Spring::with_params(value, stiffness, damping_ratio)` for bouncier motion.
* `Tween::new(from, to, seconds, ease::in_out_cubic)` for fixed-duration moves.
* Respect `cx.reduce_motion()`: skip or shorten animations when it's set.

## Drawing your own pixels

Charts, image viewers, ray tracers and video frames produce pixels on the CPU.
GPUI uploads each image you paint to the GPU and keeps it until it's freed, so
painting a new image every frame leaks memory unless you free the old ones.
`paint::FrameImages` does that bookkeeping and skips re-rendering unchanged
images:

```rust
use ripplet::paint::{FrameImages, PixelBuffer, key};

// keep `images` in your view state; in a canvas paint callback:
let k = key(&(zoom.to_bits(), width_px, height_px));
images.paint(window, k, || {
    let pixels = render(width_px, height_px);            // only when `k` changed
    Some((PixelBuffer::from_rgba(width_px, height_px, pixels)?, bounds))
});
images.finish(window);   // frees images not painted this frame
```

The key should capture everything that affects the pixels. If it matches the
previous frame's, the old image is reused and nothing is rendered or uploaded.
