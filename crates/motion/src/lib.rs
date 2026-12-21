//! Interruptible spring animation for GPUI, parameterized SwiftUI-style by
//! `response` (seconds) and `damping` fraction (0–1), plus fixed-duration [`Tween`]s.
//!
//! Integration uses GPUI's analytic [`SpringConfig::step`], so a step is exact
//! for any frame delta and retargeting keeps both position and velocity.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::{Bounds, Hsla, Pixels, Point, Size, SpringConfig, SpringState, Window, point, px, size};

/// A spring described by how fast it responds and how much it oscillates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    /// Period of the undamped oscillation, in seconds.
    pub response: f32,
    /// Damping fraction: 1.0 is critically damped, lower values overshoot.
    pub damping: f32,
}

impl Spring {
    /// button press (linear() spring fit).
    pub const PRESS: Spring = Spring::new(0.15, 0.70);
    /// route indicator, accordion.
    pub const SNAPPY: Spring = Spring::new(0.18, 1.0);
    /// Hover tints, screen/scrim/dialog fades: ~80 ms to 80%, ~130 ms to 95%.
    pub const QUICK: Spring = Spring::new(0.16, 1.0);
    /// sheet curve fitted to a spring.
    pub const SMOOTH: Spring = Spring::new(0.24, 1.0);
    /// default layout spring.
    pub const MORPH: Spring = Spring::new(0.38, 0.75);
    /// island small-change bounce.
    pub const BOUNCY: Spring = Spring::new(0.35, 0.55);
    /// dock magnification.
    pub const FOLLOW: Spring = Spring::new(0.26, 0.92);
    /// boing / doodle; heart burst only.
    pub const JELLY: Spring = Spring::new(0.39, 0.25);

    pub const fn new(response: f32, damping: f32) -> Self {
        Self { response, damping }
    }

    /// Physical parameters with unit mass.
    pub fn config(self) -> SpringConfig {
        let omega = std::f32::consts::TAU / self.response.max(1e-3);
        SpringConfig::new(omega * omega, 2.0 * self.damping.clamp(0.0, 1.0) * omega, 1.0)
    }
}

// ---------- global settings (time-scale debug toggle, reduced motion) ----------

static TIME_SCALE_BITS: AtomicU32 = AtomicU32::new(0x3f80_0000); // 1.0f32
static REDUCED: AtomicBool = AtomicBool::new(false);

/// Global slow-motion factor (`stiffness / r`): 0.2 plays every spring at 1/5 speed.
pub fn set_time_scale(scale: f32) {
    TIME_SCALE_BITS.store(scale.clamp(0.01, 10.0).to_bits(), Ordering::Relaxed);
}
pub fn time_scale() -> f32 {
    f32::from_bits(TIME_SCALE_BITS.load(Ordering::Relaxed))
}
/// When set, transform animations snap and fades become 120 ms linear crossfades.
pub fn set_reduced_motion(reduced: bool) {
    REDUCED.store(reduced, Ordering::Relaxed);
}
pub fn reduced_motion() -> bool {
    REDUCED.load(Ordering::Relaxed)
}

/// Duration of the reduced-motion crossfade.
pub const REDUCED_FADE: Duration = Duration::from_millis(120);
/// Longest frame delta fed to a spring; larger gaps (window hidden, debugger) are clamped.
pub(crate) const MAX_DT: f32 = 1.0 / 20.0;

mod tween;
pub use tween::{Ease, Tween, ms};

// ---------- animatable values ----------

/// A value made of up to four independently sprung lanes.
pub trait Animatable: Copy + 'static {
    const LANES: usize;
    /// Settle tolerance in the value's own unit.
    const EPSILON: f32;
    fn to_lanes(self) -> [f32; 4];
    fn from_lanes(lanes: [f32; 4]) -> Self;
    /// Adjust a target relative to the current value (e.g. shortest hue path).
    fn adjust_target(_current: [f32; 4], target: [f32; 4]) -> [f32; 4] {
        target
    }
}

impl Animatable for f32 {
    const LANES: usize = 1;
    const EPSILON: f32 = 0.001;
    fn to_lanes(self) -> [f32; 4] {
        [self, 0., 0., 0.]
    }
    fn from_lanes(l: [f32; 4]) -> Self {
        l[0]
    }
}

impl Animatable for Pixels {
    const LANES: usize = 1;
    const EPSILON: f32 = 0.05;
    fn to_lanes(self) -> [f32; 4] {
        [self.as_f32(), 0., 0., 0.]
    }
    fn from_lanes(l: [f32; 4]) -> Self {
        px(l[0])
    }
}

impl Animatable for Point<Pixels> {
    const LANES: usize = 2;
    const EPSILON: f32 = 0.05;
    fn to_lanes(self) -> [f32; 4] {
        [self.x.as_f32(), self.y.as_f32(), 0., 0.]
    }
    fn from_lanes(l: [f32; 4]) -> Self {
        point(px(l[0]), px(l[1]))
    }
}

impl Animatable for Size<Pixels> {
    const LANES: usize = 2;
    const EPSILON: f32 = 0.05;
    fn to_lanes(self) -> [f32; 4] {
        [self.width.as_f32(), self.height.as_f32(), 0., 0.]
    }
    fn from_lanes(l: [f32; 4]) -> Self {
        size(px(l[0]), px(l[1]))
    }
}

impl Animatable for Bounds<Pixels> {
    const LANES: usize = 4;
    const EPSILON: f32 = 0.05;
    fn to_lanes(self) -> [f32; 4] {
        [
            self.origin.x.as_f32(),
            self.origin.y.as_f32(),
            self.size.width.as_f32(),
            self.size.height.as_f32(),
        ]
    }
    fn from_lanes(l: [f32; 4]) -> Self {
        Bounds::new(point(px(l[0]), px(l[1])), size(px(l[2]), px(l[3])))
    }
}

impl Animatable for Hsla {
    const LANES: usize = 4;
    const EPSILON: f32 = 0.001;
    fn to_lanes(self) -> [f32; 4] {
        [self.h, self.s, self.l, self.a]
    }
    fn from_lanes(l: [f32; 4]) -> Self {
        Hsla { h: l[0].rem_euclid(1.0), s: l[1].clamp(0., 1.), l: l[2].clamp(0., 1.), a: l[3].clamp(0., 1.) }
    }
    fn adjust_target(current: [f32; 4], mut target: [f32; 4]) -> [f32; 4] {
        // Hue is circular: travel the short way round.
        let d = (target[0] - current[0]).rem_euclid(1.0);
        target[0] = current[0] + if d > 0.5 { d - 1.0 } else { d };
        target
    }
}

// ---------- the animated value ----------

#[derive(Clone, Copy, Debug)]
enum Mode {
    Spring,
    /// Reduced-motion linear fade from `from` over `REDUCED_FADE`.
    Linear { from: [f32; 4], elapsed: f32 },
}

/// A value that springs toward its target and can be retargeted at any time.
#[derive(Clone, Debug)]
pub struct Animated<T: Animatable> {
    lanes: [SpringState; 4],
    target: [f32; 4],
    spring: Spring,
    config: SpringConfig,
    mode: Mode,
    /// Fades (opacity-like values) crossfade under reduced motion; others snap.
    is_fade: bool,
    settled: bool,
    last_tick: Option<Instant>,
    _marker: std::marker::PhantomData<T>,
}

impl<T: Animatable> Animated<T> {
    /// A transform-like value (position, scale, size): snaps under reduced motion.
    pub fn new(value: T, spring: Spring) -> Self {
        let lanes = value.to_lanes();
        Self {
            lanes: lanes.map(|p| SpringState { position: p, velocity: 0. }),
            target: lanes,
            spring,
            config: spring.config(),
            mode: Mode::Spring,
            is_fade: false,
            settled: true,
            last_tick: None,
            _marker: std::marker::PhantomData,
        }
    }

    /// An appearance value (opacity, color): becomes a 120 ms crossfade under reduced motion.
    pub fn fade(value: T, spring: Spring) -> Self {
        Self { is_fade: true, ..Self::new(value, spring) }
    }

    pub fn value(&self) -> T {
        T::from_lanes(self.lanes.map(|s| s.position))
    }
    pub fn target(&self) -> T {
        T::from_lanes(self.target)
    }
    pub fn velocity(&self) -> [f32; 4] {
        self.lanes.map(|s| s.velocity)
    }
    pub fn spring(&self) -> Spring {
        self.spring
    }
    pub fn is_settled(&self) -> bool {
        self.settled
    }

    /// Retarget. Position and velocity carry over, so interrupting is smooth.
    pub fn animate_to(&mut self, target: T) {
        let current = self.lanes.map(|s| s.position);
        let target = T::adjust_target(current, target.to_lanes());
        if target == self.target && self.settled {
            return;
        }
        self.target = target;
        if reduced_motion() {
            if self.is_fade {
                self.mode = Mode::Linear { from: current, elapsed: 0. };
                self.settled = false;
            } else {
                self.snap_lanes(target);
                return;
            }
        } else {
            self.mode = Mode::Spring;
            self.settled = false;
        }
        if self.last_tick.is_none() {
            self.last_tick = Some(Instant::now());
        }
    }

    /// Retarget with a different spring for this flight.
    pub fn animate_to_with(&mut self, target: T, spring: Spring) {
        self.set_spring(spring);
        self.animate_to(target);
    }

    pub fn set_spring(&mut self, spring: Spring) {
        if spring != self.spring {
            self.spring = spring;
            self.config = spring.config();
        }
    }

    /// Seed velocity (e.g. from a gesture release), in units per second.
    pub fn set_velocity(&mut self, velocity: T) {
        let v = velocity.to_lanes();
        for i in 0..T::LANES {
            self.lanes[i].velocity = v[i];
        }
        self.settled = false;
    }

    /// Jump to a value with zero velocity.
    pub fn snap(&mut self, value: T) {
        self.snap_lanes(value.to_lanes());
    }

    fn snap_lanes(&mut self, lanes: [f32; 4]) {
        self.lanes = lanes.map(|p| SpringState { position: p, velocity: 0. });
        self.target = lanes;
        self.mode = Mode::Spring;
        self.settled = true;
        self.last_tick = None;
    }

    /// Advance by wall-clock time since the last tick (scaled by the global time-scale).
    /// Returns `true` while still moving.
    pub fn tick(&mut self) -> bool {
        if self.settled {
            self.last_tick = None;
            return false;
        }
        let now = Instant::now();
        let dt = self.last_tick.map_or(0., |t| (now - t).as_secs_f32());
        self.last_tick = Some(now);
        self.step(dt.min(MAX_DT) * time_scale())
    }

    /// Advance by an explicit delta in seconds. Returns `true` while still moving.
    pub fn step(&mut self, dt: f32) -> bool {
        if self.settled {
            return false;
        }
        match &mut self.mode {
            Mode::Linear { from, elapsed } => {
                *elapsed += dt;
                let t = (*elapsed / REDUCED_FADE.as_secs_f32()).min(1.0);
                for i in 0..T::LANES {
                    self.lanes[i] = SpringState { position: from[i] + (self.target[i] - from[i]) * t, velocity: 0. };
                }
                if t >= 1.0 {
                    self.snap_lanes(self.target);
                }
            }
            Mode::Spring => {
                let mut done = true;
                for i in 0..T::LANES {
                    self.lanes[i] = self.config.step(self.lanes[i], self.target[i], dt);
                    done &= self.config.is_settled(self.lanes[i], self.target[i], T::EPSILON);
                }
                if done {
                    self.snap_lanes(self.target);
                }
            }
        }
        !self.settled
    }
}

/// Tick every animation, then keep frames coming only while something moves.
/// Call from `render`; when everything has settled no frame is requested, so idle CPU is ~0.
pub fn drive(window: &mut Window, moving: bool) {
    if moving {
        window.request_animation_frame();
    }
}

#[cfg(test)]
mod tests;
