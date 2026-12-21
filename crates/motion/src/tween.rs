//! Fixed-duration eased tweens, next to the springs. Springs stay for pointer-driven and small
//! physical controls; tweens carry everything with a designed duration (panels, folds, menus,
//! dialogs, toasts, swaps). Same rules as springs: retarget from the current value, slow-motion
//! scale applies, reduced motion makes moves instant and caps fades at 120 ms.

use std::time::{Duration, Instant};

use crate::{Animatable, MAX_DT, REDUCED_FADE, reduced_motion, time_scale};

/// Easing curves (CSS / anime.js names).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ease {
    Linear,
    /// Power ease-out: `out(3)` = cubic.
    Out(i32),
    In(i32),
    InOut(i32),
    OutCirc,
    InCirc,
    OutQuint,
    /// CSS `cubic-bezier(x1, y1, x2, y2)`.
    Bezier(f32, f32, f32, f32),
}

impl Ease {
    /// Column / panel moves: cubic-bezier(.22, 1, .36, 1).
    pub const PANEL: Ease = Ease::Bezier(0.22, 1.0, 0.36, 1.0);
    pub const OUT_CUBIC: Ease = Ease::Out(3);

    /// Eased progress for linear progress `t` in 0..=1.
    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0., 1.);
        match self {
            Ease::Linear => t,
            Ease::Out(n) => 1. - (1. - t).powi(n),
            Ease::In(n) => t.powi(n),
            Ease::InOut(n) if t < 0.5 => 0.5 * (2. * t).powi(n),
            Ease::InOut(n) => 1. - 0.5 * (2. - 2. * t).powi(n),
            Ease::OutCirc => (1. - (t - 1.).powi(2)).sqrt(),
            Ease::InCirc => 1. - (1. - t * t).sqrt(),
            Ease::OutQuint => 1. - (1. - t).powi(5),
            Ease::Bezier(x1, y1, x2, y2) => bezier(x1, y1, x2, y2, t),
        }
    }
}

/// Solve x(s) = t for s (Newton, then bisection), return y(s).
fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let coord = |a: f32, b: f32, s: f32| 3. * a * s * (1. - s).powi(2) + 3. * b * s * s * (1. - s) + s * s * s;
    let slope = |a: f32, b: f32, s: f32| 3. * a * (1. - s).powi(2) + 6. * (b - a) * s * (1. - s) + 3. * (1. - b) * s * s;
    let mut s = t;
    for _ in 0..8 {
        let d = slope(x1, x2, s);
        if d.abs() < 1e-6 {
            break;
        }
        s -= (coord(x1, x2, s) - t) / d;
    }
    if !(0. ..=1.).contains(&s) || (coord(x1, x2, s) - t).abs() > 1e-4 {
        let (mut lo, mut hi) = (0., 1.);
        s = t;
        for _ in 0..30 {
            if coord(x1, x2, s) < t { lo = s } else { hi = s }
            s = (lo + hi) / 2.;
        }
    }
    coord(y1, y2, s)
}

/// A value that tweens to its target over a fixed duration with a curve.
#[derive(Clone, Debug)]
pub struct Tween<T: Animatable> {
    from: [f32; 4],
    to: [f32; 4],
    now: [f32; 4],
    /// Seconds into the flight (negative while a delay runs).
    elapsed: f32,
    duration: f32,
    ease: Ease,
    is_fade: bool,
    settled: bool,
    last_tick: Option<Instant>,
    _marker: std::marker::PhantomData<T>,
}

impl<T: Animatable> Tween<T> {
    /// A transform-like value (position, size): instant under reduced motion.
    pub fn new(value: T) -> Self {
        let v = value.to_lanes();
        Self { from: v, to: v, now: v, elapsed: 0., duration: 0., ease: Ease::Linear, is_fade: false, settled: true, last_tick: None, _marker: std::marker::PhantomData }
    }

    /// An appearance value (opacity, colour): a fade of at most 120 ms under reduced motion.
    pub fn fade(value: T) -> Self {
        Self { is_fade: true, ..Self::new(value) }
    }

    pub fn value(&self) -> T {
        T::from_lanes(self.now)
    }
    pub fn target(&self) -> T {
        T::from_lanes(self.to)
    }
    pub fn is_settled(&self) -> bool {
        self.settled
    }
    /// Linear progress of the current flight, 0..=1 (1 when settled).
    pub fn progress(&self) -> f32 {
        if self.settled || self.duration <= 0. { 1. } else { (self.elapsed / self.duration).clamp(0., 1.) }
    }

    /// Start a flight from wherever the value is now.
    pub fn animate_to(&mut self, target: T, duration: Duration, ease: Ease) {
        self.animate_after(target, Duration::ZERO, duration, ease);
    }

    /// Same, starting after `delay` (fold choreography: content fades in after the space opens).
    pub fn animate_after(&mut self, target: T, delay: Duration, duration: Duration, ease: Ease) {
        let to = T::adjust_target(self.now, target.to_lanes());
        if to == self.to && (self.settled || self.ease == ease) {
            return;
        }
        let (mut delay, mut duration) = (delay.as_secs_f32(), duration.as_secs_f32());
        if reduced_motion() {
            if !self.is_fade {
                return self.snap(target);
            }
            delay = 0.;
            duration = duration.min(REDUCED_FADE.as_secs_f32());
        }
        if duration <= 0. && delay <= 0. {
            return self.snap(target);
        }
        self.from = self.now;
        self.to = to;
        self.elapsed = -delay;
        self.duration = duration;
        self.ease = if reduced_motion() { Ease::Linear } else { ease };
        self.settled = false;
        if self.last_tick.is_none() {
            self.last_tick = Some(Instant::now());
        }
    }

    pub fn snap(&mut self, value: T) {
        let v = value.to_lanes();
        (self.from, self.to, self.now) = (v, v, v);
        self.settled = true;
        self.last_tick = None;
    }

    /// Advance by wall-clock time (slow-motion scaled). Returns `true` while moving.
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

    /// Advance by `dt` seconds. Returns `true` while moving.
    pub fn step(&mut self, dt: f32) -> bool {
        if self.settled {
            return false;
        }
        self.elapsed += dt;
        let p = if self.duration <= 0. { 1. } else { (self.elapsed / self.duration).clamp(0., 1.) };
        let e = self.ease.apply(p);
        for i in 0..T::LANES {
            self.now[i] = self.from[i] + (self.to[i] - self.from[i]) * e;
        }
        if self.elapsed >= self.duration {
            self.now = self.to;
            self.settled = true;
            self.last_tick = None;
        }
        !self.settled
    }
}

/// Milliseconds, for tween call sites: `ms(280)`.
pub const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_hit_their_ends() {
        for e in [Ease::Linear, Ease::Out(3), Ease::In(2), Ease::InOut(2), Ease::OutCirc, Ease::InCirc, Ease::OutQuint, Ease::PANEL] {
            assert!(e.apply(0.).abs() < 1e-3 && (e.apply(1.) - 1.).abs() < 1e-3, "{e:?}");
        }
        // ease-out-quint style bezier is well past halfway at a third of the time.
        assert!(Ease::PANEL.apply(0.33) > 0.7);
    }

    #[test]
    fn tween_lands_and_retargets_from_current() {
        let mut t = Tween::new(0.0f32);
        t.animate_to(100., ms(200), Ease::Linear);
        t.step(0.1);
        assert!((t.value() - 50.).abs() < 0.01);
        t.animate_to(0., ms(100), Ease::Linear);
        t.step(0.05);
        assert!((t.value() - 25.).abs() < 0.01);
        t.step(1.);
        assert!(t.is_settled() && t.value() == 0.);
    }
}
