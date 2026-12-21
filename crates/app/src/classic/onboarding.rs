//! First-run walkthrough: welcome, sign in, your accounts (add more, pick the default), where the
//! cache goes, done.
//! Replayable from More. Everything moves once and rests: staggered "confident pop" entrances,
//! a glow field that glides to a new arrangement per step, one jelly pop when you're signed in.

use std::time::{Duration, Instant};

use gpui_kit::{AnyElement, Context, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, Styled, Window, div};
use motion::Spring;
use ui::{Pressable, Type, TypeExt, icon, px, radius, theme};

use crate::classic::{
    shell::{AppView, TITLE_H},
    widgets::{spring_to, user_avatar},
};

/// family.co's "confident pop" for entrances.
const POP: Spring = Spring::new(0.44, 0.71);
/// The glow field's slow glide between steps.
const GLIDE: Spring = Spring::new(1.3, 0.95);
const STAGGER_MS: u64 = 55;
const STEPS: u8 = 5;
const WORD: &str = "taqueria";
/// Its own warm palette, whatever your accent: salsa, amber, lime. Cream for the main button.
/// Hosted by the new interface, the same roles come from its theme (accent, primary button).
fn pick(classic: u32, ink: fn(&ui::ink::Ink) -> Hsla) -> Hsla {
    if ui::ink::theme::hosting() { ink(&ui::ink::ink()) } else { gpui_kit::rgb(classic).into() }
}
fn salsa() -> Hsla {
    pick(0xe8553d, |i| i.accent)
}
fn amber() -> Hsla {
    pick(0xf2a541, |i| i.ring_story[1])
}
fn lime() -> Hsla {
    pick(0x9ccc65, |i| i.ring_story[2])
}
fn cream() -> Hsla {
    pick(0xf3ede2, |i| i.primary)
}
fn ink_on_cream() -> Hsla {
    pick(0x161412, |i| i.on_primary)
}

/// Glow pools per step: (x, y) as fractions of the window, radius as a fraction of its shorter side.
const SPOTS: [[(f32, f32, f32); 3]; STEPS as usize] = [
    [(0.18, 0.22, 0.62), (0.86, 0.30, 0.48), (0.55, 0.95, 0.55)],
    [(0.30, 0.10, 0.50), (0.92, 0.70, 0.60), (0.08, 0.85, 0.42)],
    [(0.75, 0.12, 0.55), (0.12, 0.50, 0.50), (0.70, 0.92, 0.50)],
    [(0.15, 0.75, 0.60), (0.85, 0.15, 0.50), (0.60, 0.55, 0.40)],
    [(0.50, 0.40, 0.70), (0.10, 0.10, 0.40), (0.92, 0.90, 0.45)],
];

fn id(s: String) -> ElementId {
    ElementId::Name(s.into())
}

/// 0 → 1 on `spring`, starting `delay_ms` after `key` first rendered (state resets once it isn't).
fn staged(key: String, delay_ms: u64, spring: Spring, window: &mut Window, cx: &mut gpui_kit::App) -> f32 {
    let since = *window.use_keyed_state(id(format!("{key}-t")), cx, |_, _| Instant::now()).read(cx);
    let go = since.elapsed() >= Duration::from_millis(delay_ms);
    if !go {
        motion::drive(window, true);
    }
    spring_to(id(key), 0., if go { 1. } else { 0. }, spring, false, window, cx)
}

/// Rise 14 px into place while fading in.
fn lift(p: f32, child: impl IntoElement) -> gpui_kit::Div {
    div().relative().top(px((1. - p) * 14.)).opacity(p.clamp(0., 1.)).child(child)
}

fn signed_in(cx: &gpui_kit::App) -> Option<mock::User> {
    let me = crate::classic::data::user(cx, 0);
    (!me.username.is_empty() && me.username != "you").then(|| me.clone())
}

fn go(step: Option<u8>, this: &mut AppView, cx: &mut Context<AppView>) {
    // When the next step's button lands under the cursor, the same click reaches it too: one step per 350 ms.
    thread_local!(static LAST: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) });
    if LAST.with(|l| l.get().is_some_and(|t| t.elapsed() < Duration::from_millis(350))) {
        return;
    }
    LAST.with(|l| l.set(Some(Instant::now())));
    crate::classic::settings::set_onboard_step(step);
    this.onboard = step;
    cx.notify();
}

pub fn view(step: u8, window: &mut Window, cx: &mut Context<AppView>) -> AnyElement {
    let t = theme(cx).clone();
    let vp = ui::zoom::viewport(window);
    let (vw, vh) = (f32::from(vp.width), f32::from(vp.height) - TITLE_H);
    let shown = crate::classic::widgets::enter("ob-in", Spring::SMOOTH, window, cx);

    // Glow field: three soft pools (stacked translucent discs fake the falloff), each gliding to
    // its spot for this step, tinted from your accent.
    let mut glow = div().absolute().inset_0().overflow_hidden();
    for (i, tint) in [salsa(), amber(), lime()].into_iter().enumerate() {
        let (x, y, r) = SPOTS[step as usize][i];
        let gx = spring_to(id(format!("ob-gx{i}")), x, x, GLIDE, false, window, cx);
        let gy = spring_to(id(format!("ob-gy{i}")), y, y, GLIDE, false, window, cx);
        let gr = spring_to(id(format!("ob-gr{i}")), r * 0.6, r, GLIDE, false, window, cx);
        let (cxp, cyp, rad) = (gx * vw, gy * vh, gr * vw.min(vh));
        let color: Hsla = tint;
        // Many faint discs: each step is too small to read as a band.
        const RINGS: usize = 40;
        let strength = if i == 0 { 0.30 } else { 0.20 };
        for k in 0..RINGS {
            let rr = rad * (1. - k as f32 / RINGS as f32);
            glow = glow.child(div().absolute().left(px(cxp - rr)).top(px(cyp - rr)).size(px(rr * 2.)).rounded(radius::FULL).bg(color.opacity(strength / RINGS as f32 * shown)));
        }
    }

    // Progress: the active step's pill stretches.
    let mut dots = div().flex().flex_row().items_center().gap(px(6.));
    for i in 0..STEPS {
        let on = spring_to(id(format!("ob-dot{i}")), 0., if i == step { 1. } else { 0. }, Spring::MORPH, false, window, cx);
        let done = i < step;
        dots = dots.child(div().h(px(6.)).w(px(6. + 22. * on.max(0.))).rounded(radius::FULL).bg(if i == step || done { cream() } else { t.text_tertiary.opacity(0.5) }));
    }

    let primary = |key: &'static str, label: &'static str| {
        Pressable::new(key).radius(radius::FULL).fill(cream()).w(px(300.)).h(px(50.)).flex().items_center().justify_center().child(div().type_style(Type::BodyStrong).text_color(ink_on_cream()).child(label))
    };
    let quiet = |key: &'static str, label: &'static str| {
        Pressable::new(key).radius(radius::FULL).px(px(16.)).h(px(36.)).flex().items_center().justify_center().child(div().type_style(Type::Body).text_color(t.text_secondary).child(label))
    };
    let title = |s: &str| div().type_style(Type::Title1).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(s.to_owned());
    let body = |s: String| div().max_w(px(400.)).type_style(Type::Body).text_color(t.text_secondary).text_center().child(s);

    // Each step's pieces, staggered in order.
    let mut parts: Vec<AnyElement> = Vec::new();
    match step {
        0 => {
            let mut word = div().flex().flex_row().items_end();
            for (i, ch) in WORD.chars().enumerate() {
                let p = staged(format!("ob0-l{i}"), 120 + i as u64 * 50, POP, window, cx);
                word = word.child(div().relative().top(px((1. - p) * 40.)).opacity(p.clamp(0., 1.)).type_style(Type::Display).text_size(px(84.)).line_height(px(96.)).font_weight(FontWeight::BOLD).text_color(t.text).child(ch.to_string()));
            }
            let line = staged("ob0-line".into(), 120 + WORD.len() as u64 * 50 + 80, Spring::MORPH, window, cx);
            parts.push(div().flex().flex_col().items_center().gap(px(6.)).child(word).child(div().h(px(5.)).w(px(180. * line.max(0.))).rounded(radius::FULL).bg(salsa())).into_any_element());
            parts.push(div().type_style(Type::Title2).text_color(t.text).child("Instagram, made for your PC.").into_any_element());
            parts.push(body("Opens instantly, stays light on memory next to your games, and rings when someone calls.".into()).into_any_element());
            parts.push(primary("ob-start", "Get started").on_click(cx.listener(|this, _, _, cx| go(Some(1), this, cx))).into_any_element());
            parts.push(div().type_style(Type::Caption).text_color(t.text_tertiary).child("Takes about a minute.").into_any_element());
        }
        1 => match signed_in(cx) {
            Some(me) => {
                // The one celebratory moment: the avatar jelly-pops with a ripple.
                let pop = staged("ob1-pop".into(), 60, Spring::JELLY, window, cx);
                let ring = staged("ob1-ring".into(), 160, Spring::new(0.9, 1.0), window, cx).clamp(0., 1.);
                let size = 96.;
                parts.push(
                    div()
                        .relative()
                        .size(px(size))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().absolute().left(px(-ring * 28.)).top(px(-ring * 28.)).size(px(size + ring * 56.)).rounded(radius::FULL).border_2().border_color(salsa().opacity(1. - ring)))
                        .child(div().size(px(size * pop.max(0.))).rounded(radius::FULL).overflow_hidden().child(user_avatar(&me, size * pop.max(0.01), window, cx)))
                        .into_any_element(),
                );
                parts.push(title(&format!("Hey, {}", me.username)).into_any_element());
                parts.push(body("You're signed in. Instagram keeps the session in a sealed WebView2 profile for this account only.".into()).into_any_element());
                parts.push(primary("ob-next1", "Continue").on_click(cx.listener(|this, _, _, cx| go(Some(2), this, cx))).into_any_element());
            }
            None => {
                parts.push(div().size(px(96.)).rounded(radius::FULL).bg(t.surface3).flex().items_center().justify_center().child(icon("lock", 36., t.text)).into_any_element());
                parts.push(title("Sign in to Instagram").into_any_element());
                parts.push(body("Sign in on Instagram in your browser. taqueria picks up the session from there and never sees your password.".into()).into_any_element());
                parts.push(primary("ob-login", "Sign in with your browser").on_click(cx.listener(|_, _, _, cx| cx.global::<crate::classic::data::Data>().0.clone().log_in())).into_any_element());
                parts.push(div().type_style(Type::Caption).text_color(t.text_tertiary).child("This moves on by itself once you're in.").into_any_element());
            }
        },
        2 => {
            parts.push(title("Your accounts").into_any_element());
            parts.push(body("Add every account you use. The default one opens when taqueria starts with Windows.".into()).into_any_element());
            let (current, default) = (crate::classic::settings::account(), crate::classic::settings::default_account());
            let me = signed_in(cx);
            let mut list = div().w(px(360.)).p(px(6.)).rounded(radius::XL).bg(t.surface2.opacity(0.85)).flex().flex_col();
            for (i, (acct, username)) in crate::classic::settings::accounts().into_iter().enumerate() {
                let p = staged(format!("ob2-row{i}"), 200 + i as u64 * STAGGER_MS, POP, window, cx);
                let here = acct == current;
                let name = match (&me, here) {
                    (Some(m), true) => m.username.to_string(),
                    _ if !username.is_empty() => username,
                    _ => "Not signed in yet".into(),
                };
                let is_default = acct == default;
                let face = match (&me, here) {
                    (Some(m), true) => user_avatar(m, 40., window, cx).into_any_element(),
                    _ => div().size(px(40.)).rounded(radius::FULL).bg(t.surface3).flex().items_center().justify_center().type_style(Type::BodyStrong).text_color(t.text).child(name.chars().next().unwrap_or('?').to_uppercase().to_string()).into_any_element(),
                };
                let pick = acct.clone();
                let badge = if is_default {
                    div().px(px(10.)).h(px(26.)).rounded(radius::FULL).bg(salsa().opacity(0.18)).flex().items_center().type_style(Type::Caption).font_weight(FontWeight::SEMIBOLD).text_color(salsa()).child("Default").into_any_element()
                } else {
                    Pressable::new(id(format!("ob-def-{acct}")))
                        .radius(radius::FULL)
                        .px(px(10.))
                        .h(px(26.))
                        .flex()
                        .items_center()
                        .child(div().type_style(Type::Caption).text_color(t.text_secondary).child("Make default"))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            crate::classic::settings::set_str("default_account", &pick);
                            cx.notify();
                        }))
                        .into_any_element()
                };
                list = list.child(lift(p, div().h(px(56.)).px(px(10.)).flex().flex_row().items_center().gap(px(12.)).child(face).child(div().flex_1().min_w_0().truncate().type_style(Type::BodyStrong).text_color(t.text).child(name)).child(badge)));
            }
            let n = crate::classic::settings::accounts().len() as u64;
            let p = staged("ob2-add".into(), 200 + n * STAGGER_MS, POP, window, cx);
            list = list.child(lift(
                p,
                Pressable::new("ob-add")
                    .radius(radius::LG)
                    .h(px(52.))
                    .px(px(10.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.))
                    .child(div().size(px(40.)).rounded(radius::FULL).border_1().border_color(t.border).flex().items_center().justify_center().child(icon("plus", 18., cream())))
                    .child(div().type_style(Type::BodyStrong).text_color(t.text).child("Add another account"))
                    // Accounts are one process each: restart as the new one, which resumes here after signing in.
                    .on_click(|_, _, cx| {
                        let new_id = format!("a{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0));
                        crate::classic::settings::set_onboard_step(Some(1));
                        match crate::classic::settings::switch_to(&new_id) {
                            Ok(()) => cx.quit(),
                            Err(e) => crate::classic::shell::toast(cx, "Couldn't add an account", e.to_string(), 3),
                        }
                    }),
            ));
            parts.push(list.into_any_element());
            parts.push(primary("ob-next2", "Continue").on_click(cx.listener(|this, _, _, cx| go(Some(3), this, cx))).into_any_element());
        }
        3 => {
            parts.push(div().size(px(96.)).rounded(radius::FULL).bg(t.surface3).flex().items_center().justify_center().child(icon("hard-drive", 36., t.text)).into_any_element());
            parts.push(title("Where should the cache live?").into_any_element());
            parts.push(body("taqueria keeps images and your inbox on disk so it opens instantly. Put it on whichever drive has room.".into()).into_any_element());
            let dir = crate::classic::settings::cache_dir();
            parts.push(
                Pressable::new("ob-cache")
                    .radius(radius::XL)
                    .fill(t.surface2.opacity(0.85))
                    .w(px(360.))
                    .h(px(56.))
                    .px(px(14.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.))
                    .child(icon("folder", 20., amber()))
                    .child(div().flex_1().min_w_0().truncate().type_style(Type::Callout).text_color(t.text).child(dir.display().to_string()))
                    .child(div().type_style(Type::Caption).font_weight(FontWeight::SEMIBOLD).text_color(t.text_secondary).child("Change"))
                    .on_click(|_, _, cx| crate::classic::shell::move_cache(true, cx))
                    .into_any_element(),
            );
            parts.push(primary("ob-next3", "Continue").on_click(cx.listener(|this, _, _, cx| go(Some(4), this, cx))).into_any_element());
        }
        _ => {
            let pop = staged("ob3-pop".into(), 60, Spring::JELLY, window, cx);
            parts.push(div().size(px(96.)).flex().items_center().justify_center().child(div().size(px(96. * pop.max(0.))).rounded(radius::FULL).bg(cream()).flex().items_center().justify_center().child(icon("circle-check", 44. * pop.max(0.01), ink_on_cream()))).into_any_element());
            parts.push(title("You're all set").into_any_element());
            let tips = [("Ctrl K", "Jump to anyone or anything"), ("Ctrl R", "Refresh the feed"), ("F1", "Every shortcut"), ("×", "Closing keeps taqueria in the tray, so calls still ring")];
            let mut col = div().w(px(360.)).flex().flex_col().gap(px(8.));
            for (i, (key, what)) in tips.into_iter().enumerate() {
                let p = staged(format!("ob3-tip{i}"), 220 + i as u64 * STAGGER_MS, POP, window, cx);
                col = col.child(lift(
                    p,
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.))
                        .child(div().min_w(px(64.)).h(px(28.)).px(px(8.)).rounded(radius::MD).bg(t.surface3).border_1().border_color(t.border_subtle).flex().items_center().justify_center().type_style(Type::Caption).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(key))
                        .child(div().flex_1().type_style(Type::Body).text_color(t.text_secondary).child(what)),
                ));
            }
            parts.push(col.into_any_element());
            parts.push(body("You can replay this any time from More.".into()).into_any_element());
            parts.push(primary("ob-done", "Start using taqueria").on_click(cx.listener(|this, _, _, cx| go(None, this, cx))).into_any_element());
        }
    }
    if (1..STEPS).contains(&step) {
        parts.push(quiet("ob-back", "Back").on_click(cx.listener(move |this, _, _, cx| go(Some(step - 1), this, cx))).into_any_element());
    }

    let mut column = div().w(px(460.)).flex().flex_col().items_center().gap(px(18.));
    for (i, part) in parts.into_iter().enumerate() {
        // Step 0's wordmark staggers its own letters.
        let p = if step == 0 && i == 0 { 1. } else { staged(format!("ob{step}-p{i}"), 80 + i as u64 * STAGGER_MS * 2, POP, window, cx) };
        column = column.child(lift(p, part));
    }

    div()
        .id("onboarding")
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .top(px(TITLE_H))
        .occlude()
        .bg(t.bg_app)
        .opacity(shown)
        .child(glow)
        .child(div().absolute().inset_0().flex().flex_col().items_center().justify_center().child(column))
        .child(div().absolute().left_0().right_0().bottom(px(32.)).flex().justify_center().child(dots))
        .into_any_element()
}
