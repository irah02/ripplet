//! Frame-driven animation primitives: springs, tweens, easing and a frame
//! clock. They are plain values you step once per frame, which keeps them
//! deterministic and easy to test.
//!
//! ```no_run
//! # use ripplet::animation::{FrameClock, Spring};
//! # fn draw_at(_: f32) {}
//! # fn main() {
//! # let mut clock = FrameClock::new();
//! let mut zoom = Spring::new(100.0);
//! zoom.set_target(20.0);               // e.g. on scroll
//! // every frame (call window.request_animation_frame() to keep going):
//! let dt = clock.tick();
//! zoom.step(dt);
//! draw_at(zoom.value);
//! # }
//! ```

use std::time::Instant;

/// Easing curves mapping `t` in `0..=1` to progress.
pub mod ease {
    /// No easing: progress proportional to time.
    pub fn linear(t: f32) -> f32 {
        t
    }
    /// Fast start, gentle stop (cubic). Good for things entering.
    pub fn out_cubic(t: f32) -> f32 {
        1.0 - (1.0 - t).powi(3)
    }
    /// Gentle start and stop (cubic). Good for moves between two places.
    pub fn in_out_cubic(t: f32) -> f32 {
        if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
    }
    /// Gentle start and stop (sine): softer than [`in_out_cubic`].
    pub fn in_out_sine(t: f32) -> f32 {
        -((std::f32::consts::PI * t).cos() - 1.0) / 2.0
    }
    /// Slight overshoot, then settle.
    pub fn out_back(t: f32) -> f32 {
        let (c1, c3) = (1.70158, 2.70158);
        1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
    }
}

/// Measures the time between frames, clamped so a stall (window hidden,
/// debugger pause) doesn't make animations jump.
#[derive(Debug, Default, Clone, Copy)]
pub struct FrameClock {
    last: Option<Instant>,
}

impl FrameClock {
    /// The longest step [`tick`](Self::tick) reports, in seconds: a stall (a hidden
    /// window, a debugger pause) advances animations by at most this much.
    pub const MAX_DT: f32 = 1.0 / 15.0;

    /// A clock whose first [`tick`](Self::tick) returns 0.
    pub fn new() -> Self {
        Self::default()
    }

    /// Seconds since the previous call (0 on the first call).
    pub fn tick(&mut self) -> f32 {
        let now = Instant::now();
        let dt = self.last.map_or(0.0, |last| (now - last).as_secs_f32());
        self.last = Some(now);
        dt.min(Self::MAX_DT)
    }
}

/// A damped spring that chases `target`. Retargeting mid-flight keeps the
/// current velocity, which is what makes interactions feel fluid.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct Spring {
    /// The current position.
    pub value: f32,
    /// The current speed, in units per second.
    pub velocity: f32,
    /// Where the spring is heading.
    pub target: f32,
    /// Angular frequency squared (higher = faster).
    pub stiffness: f32,
    /// 1.0 = critically damped, < 1 bounces, > 1 is sluggish.
    pub damping_ratio: f32,
}

impl Spring {
    /// A critically damped spring that settles in roughly half a second.
    pub fn new(value: f32) -> Self {
        Self::with_params(value, 90.0, 1.0)
    }

    /// A spring with explicit [`stiffness`](Self::stiffness) and
    /// [`damping_ratio`](Self::damping_ratio).
    pub fn with_params(value: f32, stiffness: f32, damping_ratio: f32) -> Self {
        Spring { value, velocity: 0.0, target: value, stiffness, damping_ratio }
    }

    /// Sets a new target, keeping the current velocity for a smooth retarget.
    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    /// Jumps to `value` with no motion.
    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    /// Advances by `dt` seconds (sub-stepped for stability).
    pub fn step(&mut self, dt: f32) {
        const SUBSTEP: f32 = 1.0 / 240.0;
        let mut remaining = dt.max(0.0);
        let damping = 2.0 * self.damping_ratio * self.stiffness.sqrt();
        while remaining > 0.0 {
            let h = remaining.min(SUBSTEP);
            let accel = self.stiffness * (self.target - self.value) - damping * self.velocity;
            self.velocity += accel * h; // semi-implicit Euler
            self.value += self.velocity * h;
            remaining -= h;
        }
        if self.is_settled() {
            self.snap(self.target);
        }
    }

    /// `true` once the spring is at its target and (nearly) still.
    pub fn is_settled(&self) -> bool {
        // Both by the size of the target: an `f32` near 1000 can't come closer
        // than its own steps, and the pull would keep it moving forever.
        let size = self.target.abs().max(1.0);
        (self.target - self.value).abs() < 1e-4 * size && self.velocity.abs() < 1e-3 * size
    }
}

/// A fixed-duration interpolation from `from` to `to` with an easing curve.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct Tween {
    /// The starting value.
    pub from: f32,
    /// The ending value.
    pub to: f32,
    /// Length in seconds.
    pub duration: f32,
    /// Seconds advanced so far.
    pub elapsed: f32,
    /// Maps linear progress (0 to 1) to eased progress, e.g. [`ease::out_cubic`].
    pub easing: fn(f32) -> f32,
}

impl Tween {
    /// A tween from `from` to `to` over `duration` seconds, shaped by `easing`.
    pub fn new(from: f32, to: f32, duration: f32, easing: fn(f32) -> f32) -> Self {
        Tween { from, to, duration, elapsed: 0.0, easing }
    }

    /// A finished tween resting at `value`.
    pub fn idle(value: f32) -> Self {
        Tween { from: value, to: value, duration: 0.0, elapsed: 0.0, easing: ease::linear }
    }

    /// Advances by `dt` seconds, stopping at the end.
    pub fn step(&mut self, dt: f32) {
        self.elapsed = (self.elapsed + dt).min(self.duration);
    }

    /// Linear progress in `0..=1`.
    pub fn progress(&self) -> f32 {
        if self.duration <= 0.0 { 1.0 } else { (self.elapsed / self.duration).clamp(0.0, 1.0) }
    }

    /// Eased progress in `0..=1` (may overshoot with `ease::out_back`).
    pub fn eased(&self) -> f32 {
        (self.easing)(self.progress())
    }

    /// The eased value at the current time.
    pub fn value(&self) -> f32 {
        self.from + (self.to - self.from) * self.eased()
    }

    /// `true` once the full duration has elapsed.
    pub fn is_done(&self) -> bool {
        self.progress() >= 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_settles_on_target_and_keeps_velocity_when_retargeted() {
        let mut s = Spring::new(0.0);
        s.set_target(10.0);
        for _ in 0..30 {
            s.step(1.0 / 60.0);
        }
        let moving = s.velocity;
        assert!(moving > 0.0 && s.value > 0.0 && s.value < 10.0);
        s.set_target(-5.0);
        s.step(0.001);
        assert!((s.velocity - moving).abs() < moving * 0.5, "velocity is continuous, not reset");
        for _ in 0..600 {
            s.step(1.0 / 60.0);
        }
        assert_eq!(s.value, -5.0);
        assert!(s.is_settled());
    }

    #[test]
    fn a_spring_settles_on_targets_of_any_size() {
        for target in [0.5, 260., 1000., 5000., -50_000.] {
            for rate in [60., 144., 240.] {
                let mut s = Spring::new(0.0);
                s.set_target(target);
                let frames = (0..5 * rate as usize).take_while(|_| {
                    s.step(1. / rate);
                    !s.is_settled()
                });
                assert!(frames.count() < 3 * rate as usize, "{target} at {rate}");
                assert_eq!(s.value, target);
            }
        }
    }

    #[test]
    fn critically_damped_spring_does_not_overshoot() {
        let mut s = Spring::new(0.0);
        s.set_target(1.0);
        for _ in 0..600 {
            s.step(1.0 / 120.0);
            assert!(s.value <= 1.0 + 1e-3);
        }
    }

    #[test]
    fn tween_hits_endpoints() {
        let mut t = Tween::new(2.0, 4.0, 1.0, ease::in_out_cubic);
        assert_eq!(t.value(), 2.0);
        t.step(0.5);
        assert!((t.value() - 3.0).abs() < 1e-5);
        t.step(5.0);
        assert_eq!(t.value(), 4.0);
        assert!(t.is_done());
        assert!(Tween::idle(7.0).is_done());
    }

    #[test]
    fn easings_map_unit_interval() {
        for f in [ease::linear, ease::out_cubic, ease::in_out_cubic, ease::in_out_sine, ease::out_back] {
            assert!(f(0.0).abs() < 1e-5);
            assert!((f(1.0) - 1.0).abs() < 1e-5);
        }
    }
}
