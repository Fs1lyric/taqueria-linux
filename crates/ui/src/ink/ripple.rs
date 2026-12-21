//! Press feedback: a circle grows from the pointer (650 ms outQuint) and fades 200 ms after
//! release, clipped to the surface's rounded shape. Never a shrink. GPUI clips only to rectangles,
//! so the wave is intersected with the rounded rect here and painted as a path.

use std::time::Instant;

use gpui_kit::{App, Bounds, ElementId, Entity, Hsla, InteractiveElement, MouseButton, ParentElement, PathBuilder, Pixels, Styled, Window, canvas, div, point};

use crate::zoom::px;

const GROW: f32 = 0.65;
const FADE: f32 = 0.20;
const REDUCED_FADE: f32 = 0.12;

struct Wave {
    at: (f32, f32),
    born: Instant,
    released: Option<Instant>,
}

#[derive(Default)]
pub struct RippleState {
    waves: Vec<Wave>,
    bounds: Option<Bounds<Pixels>>,
}

fn secs(t: Instant) -> f32 {
    t.elapsed().as_secs_f32() * motion::time_scale()
}

impl RippleState {
    fn press(&mut self, pos: gpui_kit::Point<Pixels>) {
        let Some(b) = self.bounds else { return };
        self.waves.push(Wave { at: ((pos.x - b.origin.x).as_f32(), (pos.y - b.origin.y).as_f32()), born: Instant::now(), released: None });
    }
    fn release(&mut self) {
        for w in &mut self.waves {
            w.released.get_or_insert_with(Instant::now);
        }
    }
    /// Drop finished waves; true while any is still drawing.
    fn alive(&mut self) -> bool {
        let fade = if motion::reduced_motion() { REDUCED_FADE } else { FADE };
        self.waves.retain(|w| w.released.is_none_or(|r| secs(r) < fade));
        !self.waves.is_empty()
    }
}

/// Add the ripple to `el` (call before adding its children, so content paints above the wave).
/// `radius` is the surface's corner radius in layout px.
pub fn ripple<E: InteractiveElement + ParentElement>(el: E, id: impl Into<ElementId>, radius: f32, color: Hsla, window: &mut Window, cx: &mut App) -> E {
    let state: Entity<RippleState> = window.use_keyed_state(id.into(), cx, |_, _| RippleState::default());
    if state.update(cx, |s, _| s.alive()) {
        window.request_animation_frame();
    }
    let (down, up, out) = (state.clone(), state.clone(), state.clone());
    let paint_state = state.clone();
    let radius = px(radius).as_f32();
    el.on_mouse_down(MouseButton::Left, move |e, _, cx| {
        down.update(cx, |s, cx| {
            s.press(e.position);
            cx.notify();
        })
    })
    .on_mouse_up(MouseButton::Left, move |_, _, cx| up.update(cx, |s, _| s.release()))
    .on_mouse_up_out(MouseButton::Left, move |_, _, cx| out.update(cx, |s, _| s.release()))
    .child(
        div().absolute().inset_0().child(
            canvas(
                move |bounds, _, cx| {
                    state.update(cx, |s, _| s.bounds = Some(bounds));
                },
                move |bounds, _, window, cx| {
                    let reduced = motion::reduced_motion();
                    let s = paint_state.read(cx);
                    let (w, h) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
                    let shape = rounded_rect(w, h, radius.min(w / 2.).min(h / 2.));
                    for wave in &s.waves {
                        let far = [(0., 0.), (w, 0.), (0., h), (w, h)].iter().map(|c: &(f32, f32)| ((c.0 - wave.at.0).powi(2) + (c.1 - wave.at.1).powi(2)).sqrt()).fold(0., f32::max);
                        let grow = if reduced { 1. } else { motion::Ease::OutQuint.apply(secs(wave.born) / GROW) };
                        let alpha = match wave.released {
                            None => 1.,
                            Some(r) => 1. - (secs(r) / if reduced { REDUCED_FADE } else { FADE }).min(1.),
                        };
                        let poly = clip(circle(wave.at, (far * grow).max(1.)), &shape);
                        if poly.len() < 3 || alpha <= 0. {
                            continue;
                        }
                        let mut path = PathBuilder::fill();
                        let o = bounds.origin;
                        path.move_to(point(o.x + gpui_kit::px(poly[0].0), o.y + gpui_kit::px(poly[0].1)));
                        for p in &poly[1..] {
                            path.line_to(point(o.x + gpui_kit::px(p.0), o.y + gpui_kit::px(p.1)));
                        }
                        path.close();
                        if let Ok(path) = path.build() {
                            window.paint_path(path, color.opacity(color.a * alpha));
                        }
                    }
                },
            )
            .size_full(),
        ),
    )
}

type P = (f32, f32);

fn circle(c: P, r: f32) -> Vec<P> {
    (0..48).map(|i| i as f32 / 48. * std::f32::consts::TAU).map(|a| (c.0 + r * a.cos(), c.1 + r * a.sin())).collect()
}

/// Rounded rect as a convex polygon, same winding as `circle`.
fn rounded_rect(w: f32, h: f32, r: f32) -> Vec<P> {
    let mut v = Vec::new();
    let corners = [(w - r, h - r, 0.), (r, h - r, 0.25), (r, r, 0.5), (w - r, r, 0.75)];
    for (cx, cy, start) in corners {
        for i in 0..=6 {
            let a = (start + i as f32 / 6. * 0.25) * std::f32::consts::TAU;
            v.push((cx + r * a.cos(), cy + r * a.sin()));
        }
    }
    v
}

/// Sutherland–Hodgman: `subject` clipped by the convex polygon `by`.
fn clip(subject: Vec<P>, by: &[P]) -> Vec<P> {
    let cross = |a: P, b: P, p: P| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
    let hit = |p: P, q: P, a: P, b: P| {
        let (d1, d2) = (cross(a, b, p), cross(a, b, q));
        let t = d1 / (d1 - d2);
        (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t)
    };
    let mut out = subject;
    for i in 0..by.len() {
        let (a, b) = (by[i], by[(i + 1) % by.len()]);
        if out.is_empty() {
            break;
        }
        let input = std::mem::take(&mut out);
        for j in 0..input.len() {
            let (cur, prev) = (input[j], input[(j + input.len() - 1) % input.len()]);
            let (ci, pi) = (cross(a, b, cur) >= 0., cross(a, b, prev) >= 0.);
            if ci {
                if !pi {
                    out.push(hit(prev, cur, a, b));
                }
                out.push(cur);
            } else if pi {
                out.push(hit(prev, cur, a, b));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wave_never_leaves_the_rounded_shape() {
        let shape = rounded_rect(100., 40., 10.);
        let poly = clip(circle((2., 2.), 500.), &shape);
        assert!(poly.len() >= shape.len() - 2);
        // The rect's corner itself is outside the rounded shape.
        assert!(poly.iter().all(|p| !(p.0 < 2. && p.1 < 2.)));
        // A small wave in the middle is untouched.
        assert_eq!(clip(circle((50., 20.), 5.), &shape).len(), 48);
    }
}
