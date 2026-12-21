//! The motion vocabulary. Every component moves with one of these, so the whole app has one
//! hand. Sources: references/design-notes/HANDCRAFTED.md.
//!
//! - Springs for anything the pointer or keyboard drives (they retarget mid-flight).
//! - Tweens for designed entrances and exits: ease-out in, faster ease-in out (exit about half).
//! - Things that move layout never bounce; only small objects get a little life.

use std::time::Duration;

use gpui_kit::{App, ElementId, IntoElement, ParentElement, Styled, Window, div};
use motion::{Ease, Spring, Tween, ms};

use crate::zoom::px;

/// Selection highlights, tab / segmented thumbs, rail indicator: lands immediately, no bounce
/// (a machined slider; Rauno's route indicator ≈ critically damped 0.22 s).
pub const INDICATOR: Spring = Spring::new(0.2, 1.0);
/// Layout that moves (heights, columns following the pointer): calm, never overshoots.
pub const LAYOUT: Spring = Spring::new(0.3, 1.0);
/// Small new objects (chips, hearts, badges): a breath of overshoot (Family's pop, 0.44 / 0.71).
pub const POP: Spring = Spring::new(0.44, 0.71);
/// Switch knobs, checkmarks.
pub const KNOB: Spring = Spring::new(0.2, 0.7);

/// (duration, curve) pairs.
pub type Curve = (Duration, Ease);
/// Content swapping in place (chat to chat, tab to tab, results): in 140, out 70.
pub const SWAP_IN: Curve = (ms(140), Ease::Out(3));
pub const SWAP_OUT: Curve = (ms(70), Ease::In(2));
/// How far swapped-in content rises into place.
pub const RISE: f32 = 6.;
/// Columns and side panels.
pub const PANEL: Curve = (ms(280), Ease::PANEL);
/// Menus and popovers unfurl; their close is a short fade.
pub const MENU_IN: Curve = (ms(200), Ease::OutCirc);
pub const MENU_OUT: Curve = (ms(120), Ease::In(2));
/// The palette: quick, it's opened all day.
pub const PALETTE_IN: Curve = (ms(170), Ease::Out(4));
pub const PALETTE_OUT: Curve = (ms(110), Ease::In(2));
pub const DIALOG_IN: Curve = (ms(200), Ease::Out(3));
pub const DIALOG_OUT: Curve = (ms(130), Ease::In(2));
pub const TOAST_IN: Curve = (ms(260), Ease::Out(3));
pub const TOAST_OUT: Curve = (ms(160), Ease::In(2));
/// A list's height following its contents.
pub const RESIZE: Curve = (ms(160), Ease::Out(3));

/// Fade `el` in with a small rise whenever `key` changes (not on its first paint unless
/// `first` is set). The lever for "every swap is animated": wrap the content, pass what it shows.
pub fn appear(id: impl Into<ElementId>, key: u64, first: bool, el: impl IntoElement, window: &mut Window, cx: &mut App) -> gpui_kit::Div {
    let st = window.use_keyed_state(id.into(), cx, move |_, _| {
        let mut t = Tween::fade(if first { 0.0f32 } else { 1. });
        if first {
            t.animate_to(1., SWAP_IN.0, SWAP_IN.1);
        }
        (key, t)
    });
    let (p, moving) = st.update(cx, |(k, t), _| {
        if *k != key {
            *k = key;
            t.snap(0.);
            t.animate_to(1., SWAP_IN.0, SWAP_IN.1);
        }
        let m = t.tick();
        (t.value(), m)
    });
    motion::drive(window, moving);
    let rise = if motion::reduced_motion() { 0. } else { RISE * (1. - p) };
    div().relative().top(px(rise)).opacity(p).child(el)
}

/// First appearance of a list row when its data lands: fade + 6 px rise, 180 ms, `index` staggers
/// it 24 ms after the one before (capped, so long lists don't trickle). Only once per element.
pub fn enter(id: impl Into<ElementId>, index: usize, el: impl IntoElement, window: &mut Window, cx: &mut App) -> gpui_kit::Div {
    let st = window.use_keyed_state(id.into(), cx, move |_, _| {
        let mut t = Tween::fade(0.0f32);
        t.animate_after(1., ms(24 * index.min(10) as u64), ms(180), Ease::Out(3));
        t
    });
    let (p, moving) = st.update(cx, |t, _| {
        let m = t.tick();
        (t.value(), m)
    });
    motion::drive(window, moving);
    let rise = if motion::reduced_motion() { 0. } else { RISE * (1. - p) };
    div().relative().top(px(rise)).opacity(p).child(el)
}
