//! Smooth mouse-wheel scrolling for every scroll view at once: a wheel notch is swallowed at the
//! window (capture phase) and replayed as small pixel steps over the next frames, easing out.
//! Trackpads already send fine-grained (precise) deltas and pass through untouched.
//!
//! Also middle-click autoscroll, like a browser: press the wheel and move away from that spot to
//! scroll the view under it, faster the further you go. A quick click stays on until the next click
//! or Esc; holding scrolls until you let go.

use std::cell::{Cell, RefCell};
use std::time::Instant;

use gpui_kit::{
    AnyElement, App, DispatchPhase, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, PlatformInput, Point, ScrollDelta,
    ScrollEvent, Styled, TouchPhase, Transformation, Window, canvas, div, point, prelude::FluentBuilder, px, radians,
};

/// Time constant of the glide: ~95% of a notch lands within 3× this.
const TAU: f32 = 0.045;

#[derive(Default)]
struct Glide {
    /// Pixels still to scroll.
    left: Point<f32>,
    at: Point<Pixels>,
    last: Option<Instant>,
    running: bool,
}

/// Autoscroll: no speed within this many px of the anchor, then px/s per px further, capped.
const DEAD_ZONE: f32 = 12.;
const SPEED_PER_PX: f32 = 9.;
const MAX_SPEED: f32 = 5000.;
/// A press released this fast without moving stays on ("sticky"), like Chrome.
const STICKY_MS: u128 = 250;
const STICKY_SLOP: f32 = 6.;

#[derive(Clone, Copy)]
struct Auto {
    anchor: Point<Pixels>,
    /// Where the pointer really is (a replayed scroll moves gpui's own idea of it to the anchor).
    cursor: Point<Pixels>,
    pressed: Instant,
    sticky: bool,
    last: Option<Instant>,
}

thread_local! {
    static AUTO: Cell<Option<Auto>> = const { Cell::new(None) };
    static GLIDE: RefCell<Glide> = RefCell::default();
    /// Set while we dispatch our own steps, so the capture listener lets them through.
    static REPLAYING: Cell<bool> = const { Cell::new(false) };
}

/// An invisible element for the window root; it installs the wheel listener each frame.
pub fn hook() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |_, _, window, _| {
            window.on_mouse_event(|e: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                if AUTO.get().is_some() {
                    // Any click ends autoscroll, and is used up doing so.
                    stop_autoscroll(window);
                    cx.stop_propagation();
                } else if e.button == MouseButton::Middle {
                    AUTO.set(Some(Auto { anchor: e.position, cursor: e.position, pressed: Instant::now(), sticky: false, last: None }));
                    cx.stop_propagation();
                    window.refresh();
                    window.on_next_frame(auto_step);
                }
            });
            window.on_mouse_event(|e: &MouseUpEvent, phase, window, _| {
                if phase != DispatchPhase::Capture || e.button != MouseButton::Middle {
                    return;
                }
                let Some(mut a) = AUTO.get().filter(|a| !a.sticky) else { return };
                let moved = (e.position.x - a.anchor.x).as_f32().hypot((e.position.y - a.anchor.y).as_f32());
                if a.pressed.elapsed().as_millis() < STICKY_MS && moved < STICKY_SLOP {
                    a.sticky = true;
                    AUTO.set(Some(a));
                } else {
                    stop_autoscroll(window);
                }
            });
            window.on_mouse_event(|e: &MouseMoveEvent, phase, _, _| {
                if phase == DispatchPhase::Capture
                    && let Some(mut a) = AUTO.get()
                {
                    a.cursor = e.position;
                    AUTO.set(Some(a));
                }
            });
            window.on_mouse_event(|e: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || REPLAYING.get() || e.delta.precise() || e.modifiers.control {
                    return;
                }
                cx.stop_propagation();
                let d = e.delta.pixel_delta(window.line_height());
                let start = GLIDE.with_borrow_mut(|g| {
                    // A reversed notch cancels what's left instead of fighting it.
                    if g.left.y * d.y.as_f32() < 0. || g.left.x * d.x.as_f32() < 0. {
                        g.left = point(0., 0.);
                    }
                    g.left.x += d.x.as_f32();
                    g.left.y += d.y.as_f32();
                    g.at = e.position;
                    !std::mem::replace(&mut g.running, true)
                });
                if start {
                    // No timestamp: the first step assumes a 60 Hz frame so the notch moves on the very next frame.
                    GLIDE.with_borrow_mut(|g| g.last = None);
                    window.on_next_frame(step);
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// End autoscroll (Esc, a click, the window losing focus). `false` if it wasn't on.
pub fn stop_autoscroll(window: &mut Window) -> bool {
    let on = AUTO.take().is_some();
    if on {
        window.refresh();
    }
    on
}

/// One frame of autoscroll: scroll the view under the anchor by speed × frame time.
fn auto_step(window: &mut Window, cx: &mut App) {
    let Some(mut a) = AUTO.get() else { return };
    if !window.is_window_active() {
        stop_autoscroll(window);
        return;
    }
    let now = Instant::now();
    let dt = a.last.map_or(1. / 60., |t| (now - t).as_secs_f32()).clamp(0.001, 0.05);
    a.last = Some(now);
    AUTO.set(Some(a));
    let dy = (a.cursor.y - a.anchor.y).as_f32();
    let speed = ((dy.abs() - DEAD_ZONE).max(0.) * SPEED_PER_PX).min(MAX_SPEED);
    if speed > 0. {
        // Pointer below the anchor scrolls down: a negative wheel delta.
        let e = ScrollEvent { position: a.anchor, delta: ScrollDelta::Pixels(point(px(0.), px(-dy.signum() * speed * dt))), touch_phase: TouchPhase::Moved, ..Default::default() };
        REPLAYING.set(true);
        window.dispatch_event(PlatformInput::Scroll(e), cx);
        REPLAYING.set(false);
    }
    // Keep frames coming even inside the dead zone, where nothing else redraws.
    window.refresh();
    window.on_next_frame(auto_step);
}

/// The autoscroll origin marker: a ring with up / down chevrons, fading in.
pub fn indicator(window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let a = AUTO.get()?;
    let t = ui::theme(cx).clone();
    let p = crate::classic::widgets::enter("autoscroll-in", motion::Spring::QUICK, window, cx);
    const SIZE: f32 = 28.;
    let chevron = |up: bool| ui::icon("chevron-down", 12., t.text).when(up, |s| s.with_transformation(Transformation::rotate(radians(std::f32::consts::PI))));
    Some(
        div()
            .absolute()
            .left(a.anchor.x - px(SIZE / 2.))
            .top(a.anchor.y - px(SIZE / 2.))
            .size(px(SIZE))
            .opacity(p.clamp(0., 1.))
            .rounded_full()
            .bg(t.surface2.opacity(0.92))
            .border_1()
            .border_color(t.border)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(chevron(true))
            .child(chevron(false))
            .into_any_element(),
    )
}

fn step(window: &mut Window, cx: &mut App) {
    let (delta, at, more) = GLIDE.with_borrow_mut(|g| {
        let now = Instant::now();
        let dt = g.last.map_or(1. / 60., |t| (now - t).as_secs_f32()).clamp(0.001, 0.05);
        g.last = Some(now);
        let k = 1. - (-dt / TAU).exp();
        let mut d = point(g.left.x * k, g.left.y * k);
        // The tail: finish instead of crawling sub-pixel steps.
        if g.left.x.abs() < 1.0 && g.left.y.abs() < 1.0 {
            d = g.left;
        }
        g.left.x -= d.x;
        g.left.y -= d.y;
        let more = g.left.x.abs() >= 0.01 || g.left.y.abs() >= 0.01;
        g.running = more;
        (d, g.at, more)
    });
    if delta.x != 0. || delta.y != 0. {
        let e = ScrollEvent { position: at, delta: ScrollDelta::Pixels(point(px(delta.x), px(delta.y))), touch_phase: TouchPhase::Moved, ..Default::default() };
        REPLAYING.set(true);
        window.dispatch_event(PlatformInput::Scroll(e), cx);
        REPLAYING.set(false);
    }
    if more {
        window.on_next_frame(step);
    }
}
