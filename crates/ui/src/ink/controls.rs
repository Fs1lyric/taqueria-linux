//! Controls (DESIGN.md 5.3-5.5): buttons, icon buttons, fields, segmented, switch, checkbox,
//! pills, avatars, story ring, skeleton, typing dots, tooltip. Hover is an instant wash, press is
//! the ripple, keyboard focus is the accent ring.

use std::{cell::Cell, rc::Rc, sync::Arc, time::{Duration, Instant}};

use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, ClickEvent, Context, ElementId, Entity, FontWeight, Hsla, ImageSource, InteractiveElement, IntoElement,
    ParentElement, Render, RenderImage, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Task, Window, canvas, div, img, linear_color_stop,
    linear_gradient, prelude::FluentBuilder, svg,
};
use motion::{Animated, Ease, Spring, Tween, ms};

use super::{
    ripple::ripple,
    text::{InkText, T},
    tokens::{focus_ring, ink, radius, shadow_md},
};
use crate::{assets::icon_path, zoom::px};

pub type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Tab stop with the accent focus ring (keyboard focus only); Enter / Space click it.
pub fn focusable<E: InteractiveElement + StatefulInteractiveElement>(el: E, id: &ElementId, under: Hsla, window: &mut Window, cx: &mut App) -> E {
    let fh = window.use_keyed_state((id.clone(), "focus"), cx, |_, cx| cx.focus_handle()).read(cx).clone();
    el.key_context("Button").track_focus(&fh).tab_stop(true).focus_visible(move |s| s.shadow(focus_ring(under)))
}

pub fn glyph(name: &str, side: f32) -> gpui_kit::Svg {
    svg().path(icon_path(name)).size(px(side)).flex_shrink_0()
}

// ---------- tooltip ----------

thread_local! {
    /// (tooltips open, when the last one closed): a tooltip shown < 300 ms ago makes the next instant.
    static TIP_WARM: Cell<(u32, Option<Instant>)> = const { Cell::new((0, None)) };
}

struct Tip {
    label: SharedString,
    shortcut: Option<SharedString>,
    p: Tween<f32>,
    _wait: Option<Task<()>>,
}

impl Tip {
    fn new(label: SharedString, shortcut: Option<SharedString>, cx: &mut Context<Self>) -> Self {
        let warm = TIP_WARM.with(|w| {
            let (open, last) = w.get();
            w.set((open + 1, last));
            open > 0 || last.is_some_and(|l| l.elapsed() < Duration::from_millis(300))
        });
        let mut p = Tween::fade(0.0);
        let mut wait = None;
        if warm {
            p.animate_to(1.0, ms(80), Ease::Out(2));
        } else {
            wait = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                let _ = this.update(cx, |this, cx| {
                    this.p.animate_to(1.0, ms(120), Ease::Out(3));
                    cx.notify();
                });
            }));
        }
        Self { label, shortcut, p, _wait: wait }
    }
}

impl Drop for Tip {
    fn drop(&mut self) {
        TIP_WARM.with(|w| w.set((w.get().0.saturating_sub(1), Some(Instant::now()))));
    }
}

impl Render for Tip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        motion::drive(window, self.p.tick());
        let i = ink();
        div().pt(px(8.)).px(px(4.)).pb(px(4.)).opacity(self.p.value()).child(
            div()
                .h(px(24.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(radius::R6))
                .bg(i.overlay)
                .border_1()
                .border_color(i.edge)
                .shadow(shadow_md())
                .ink(T::Sm)
                .text_color(i.text)
                .child(self.label.clone())
                .when_some(self.shortcut.clone(), |d, k| d.child(div().text_color(i.text3).child(k))),
        )
    }
}

pub fn tooltip<E: StatefulInteractiveElement>(el: E, label: Option<SharedString>, shortcut: Option<SharedString>) -> E {
    let Some(label) = label else { return el };
    el.tooltip_show_delay(Duration::ZERO).tooltip(move |_, cx| AnyView::from(cx.new(|cx| Tip::new(label.clone(), shortcut.clone(), cx))))
}

// ---------- buttons ----------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// The one main button in a decision: near-white.
    Primary,
    Secondary,
    Ghost,
    Danger,
}

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: Option<SharedString>,
    icon: Option<&'static str>,
    kind: Kind,
    size: f32,
    disabled: bool,
    open: bool,
    full: bool,
    under: Option<Hsla>,
    on_click: Option<OnClick>,
    tip: Option<SharedString>,
    shortcut: Option<SharedString>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self { id: id.into(), label: Some(label.into()), icon: None, kind: Kind::Secondary, size: 32., disabled: false, open: false, full: false, under: None, on_click: None, tip: None, shortcut: None }
    }
    pub fn kind(mut self, k: Kind) -> Self {
        self.kind = k;
        self
    }
    pub fn primary(self) -> Self {
        self.kind(Kind::Primary)
    }
    pub fn ghost(self) -> Self {
        self.kind(Kind::Ghost)
    }
    pub fn danger(self) -> Self {
        self.kind(Kind::Danger)
    }
    /// 28, 32 (default) or 40.
    pub fn size(mut self, s: f32) -> Self {
        self.size = s;
        self
    }
    pub fn icon(mut self, name: &'static str) -> Self {
        self.icon = Some(name);
        self
    }
    pub fn disabled(mut self, d: bool) -> Self {
        self.disabled = d;
        self
    }
    /// Keeps the pressed look while a menu it opened is up.
    pub fn open(mut self, o: bool) -> Self {
        self.open = o;
        self
    }
    pub fn full_width(mut self) -> Self {
        self.full = true;
        self
    }
    /// The surface it sits on (for the focus ring's gap); default `page`.
    pub fn on_surface(mut self, c: Hsla) -> Self {
        self.under = Some(c);
        self
    }
    pub fn tooltip(mut self, t: impl Into<SharedString>) -> Self {
        self.tip = Some(t.into());
        self
    }
    pub fn shortcut(mut self, k: impl Into<SharedString>) -> Self {
        self.shortcut = Some(k.into());
        self
    }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

/// (rest, hover, text, ripple) for a kind.
fn paint(kind: Kind) -> (Hsla, Hsla, Hsla, Hsla) {
    let i = ink();
    match kind {
        Kind::Primary => (i.primary, i.primary_hover, i.on_primary, i.on_primary.opacity(0.14)),
        Kind::Secondary => (i.wash2, i.wash3, i.text, i.ripple),
        Kind::Ghost => (gpui_kit::transparent_black(), i.hover, i.text, i.ripple),
        Kind::Danger => (i.danger.opacity(0.14), i.danger.opacity(0.22), i.danger, i.danger.opacity(0.18)),
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let i = ink();
        let (h, pad, r, g) = match self.size as u32 {
            0..=28 => (28., 10., radius::R6, 16.),
            29..=32 => (32., 12., radius::R8, 16.),
            _ => (40., 16., radius::R8, 18.),
        };
        let (rest, hover, fg, wave) = paint(self.kind);
        let icon_only = self.label.is_none();
        let el = div()
            .id(self.id.clone())
            .relative()
            .h(px(h))
            .when(icon_only, |d| d.w(px(h)))
            .when(!icon_only, |d| d.px(px(pad)))
            .when(self.full, |d| d.w_full())
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .rounded(px(r))
            .bg(if self.open { hover } else { rest })
            .text_color(fg)
            .ink(T::Body)
            .font_weight(FontWeight::MEDIUM)
            .role(gpui_kit::Role::Button)
            .when_some(self.label.clone().or(self.tip.clone()), |d, l| d.aria_label(l));
        let el = if self.disabled {
            el.opacity(0.4)
        } else {
            let el = ripple(el.hover(move |s| s.bg(hover)), (self.id.clone(), "ripple"), r, wave, window, cx);
            let el = focusable(el, &self.id, self.under.unwrap_or(i.page), window, cx);
            let el = tooltip(el, self.tip.clone(), self.shortcut.clone());
            match self.on_click {
                Some(f) => el.on_click(move |e, w, cx| f(e, w, cx)),
                None => el,
            }
        };
        el.when_some(self.icon, |d, n| d.child(glyph(n, g).text_color(fg))).when_some(self.label, |d, l| d.child(l))
    }
}

/// Square icon-only button, 28 or 32 with a 16 / 18 glyph; glyph is `text2`, `text` on hover.
#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: &'static str,
    size: f32,
    selected: bool,
    tint: Option<Hsla>,
    round: bool,
    under: Option<Hsla>,
    on_click: Option<OnClick>,
    tip: Option<SharedString>,
    shortcut: Option<SharedString>,
}

impl IconButton {
    pub fn new(id: impl Into<ElementId>, icon: &'static str) -> Self {
        Self { id: id.into(), icon, size: 32., selected: false, tint: None, round: false, under: None, on_click: None, tip: None, shortcut: None }
    }
    pub fn size(mut self, s: f32) -> Self {
        self.size = s;
        self
    }
    pub fn selected(mut self, s: bool) -> Self {
        self.selected = s;
        self
    }
    /// Glyph colour that means something (a liked heart).
    pub fn tint(mut self, c: Hsla) -> Self {
        self.tint = Some(c);
        self
    }
    pub fn round(mut self) -> Self {
        self.round = true;
        self
    }
    pub fn on_surface(mut self, c: Hsla) -> Self {
        self.under = Some(c);
        self
    }
    pub fn tooltip(mut self, t: impl Into<SharedString>) -> Self {
        self.tip = Some(t.into());
        self
    }
    pub fn shortcut(mut self, k: impl Into<SharedString>) -> Self {
        self.shortcut = Some(k.into());
        self
    }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let i = ink();
        let side = self.size.max(28.);
        let g = if side >= 40. { 20. } else if side > 28. { 18. } else { 16. };
        let r = if self.round { radius::FULL } else { radius::R8 };
        let rest = if self.selected { i.selected } else { gpui_kit::transparent_black() };
        let el = div()
            .id(self.id.clone())
            .group("ink-icon")
            .relative()
            .size(px(side))
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .rounded(px(r))
            .bg(rest)
            .hover(|s| s.bg(ink().hover))
            .role(gpui_kit::Role::Button)
            .when_some(self.tip.clone(), |d, l| d.aria_label(l));
        let el = ripple(el, (self.id.clone(), "ripple"), r.min(side / 2.), i.ripple, window, cx);
        let el = focusable(el, &self.id, self.under.unwrap_or(i.page), window, cx);
        let el = tooltip(el, self.tip, self.shortcut);
        let el = match self.on_click {
            Some(f) => el.on_click(move |e, w, cx| f(e, w, cx)),
            None => el,
        };
        let color = self.tint.unwrap_or(if self.selected { i.accent } else { i.text2 });
        let hover = self.tint.unwrap_or(if self.selected { i.accent } else { i.text });
        el.child(glyph(self.icon, g).text_color(color).group_hover("ink-icon", move |s| s.text_color(hover)))
    }
}

// ---------- fields ----------

/// A text well around a gpui-kit `Input`: `wash1` fill, hairline rim, stronger rim on hover,
/// accent rim while focused. `leading` is an icon name; `trailing` any element (a key hint).
pub fn field(id: impl Into<ElementId>, input: &Entity<gpui_kit::base::input::InputState>, leading: Option<&'static str>, trailing: Option<AnyElement>, window: &Window, cx: &App) -> gpui_kit::Stateful<gpui_kit::Div> {
    let i = ink();
    let focused = gpui_kit::Focusable::focus_handle(input.read(cx), cx).contains_focused(window, cx);
    div()
        .id(id)
        .h(px(32.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(radius::R8))
        .bg(i.wash1)
        .border_1()
        .border_color(if focused { i.accent.opacity(0.7) } else { i.edge })
        .when(!focused, |d| d.hover(|s| s.border_color(ink().edge_strong)))
        .ink(T::Body)
        .text_color(i.text)
        .when_some(leading, |d, n| d.child(glyph(n, 16.).text_color(i.text3)))
        .child(div().flex_1().min_w_0().child(gpui_kit::base::input::Input::new(input)))
        .children(trailing)
}

/// Keyboard shortcut chip ("Ctrl K").
pub fn key_hint(keys: &str) -> AnyElement {
    let i = ink();
    div().h(px(20.)).px(px(6.)).flex().items_center().rounded(px(radius::R4)).border_1().border_color(i.edge_strong).ink(T::Xs).text_color(i.text3).child(SharedString::from(keys.to_owned())).into_any_element()
}

// ---------- segmented / tabs ----------

struct SegState {
    x: Animated<f32>,
    w: Animated<f32>,
    /// Each segment's (x, width) relative to the row, measured last frame.
    spans: Vec<(f32, f32)>,
    row_x: f32,
    placed: bool,
}

/// A pill row with a sliding thumb (spring SNAPPY for x + width). `on_pick` gets the index.
pub fn segmented(id: impl Into<ElementId>, labels: &[&str], selected: usize, on_pick: impl Fn(usize, &mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
    let i = ink();
    let id: ElementId = id.into();
    let st = window.use_keyed_state(id.clone(), cx, |_, _| SegState { x: Animated::new(0., super::feel::INDICATOR), w: Animated::new(0., super::feel::INDICATOR), spans: Vec::new(), row_x: 0., placed: false });
    let (x, w, moving) = st.update(cx, |s, _| {
        if let Some(&(x, w)) = s.spans.get(selected) {
            if s.placed {
                s.x.animate_to(x);
                s.w.animate_to(w);
            } else {
                s.x.snap(x);
                s.w.snap(w);
                s.placed = true;
            }
        }
        let m = s.x.tick() | s.w.tick();
        (s.x.value(), s.w.value(), m)
    });
    motion::drive(window, moving);
    let on_pick = Rc::new(on_pick);
    let measure = st.clone();
    div()
        .id(id.clone())
        .relative()
        .h(px(28.))
        .p(px(2.))
        .flex()
        .gap(px(2.))
        .rounded(px(radius::R8))
        .bg(i.wash1)
        // Measured spans are window pixels (already zoomed): no `px` scaling here.
        .child(div().absolute().top(px(2.)).bottom(px(2.)).left(gpui_kit::px(x)).w(gpui_kit::px(w)).rounded(px(radius::R6)).bg(i.wash3))
        // Measurements land after render: redraw once whenever one moved, or the thumb sits stale.
        .child(canvas(move |b, window, cx| {
            if measure.update(cx, |s, _| std::mem::replace(&mut s.row_x, b.origin.x.as_f32()) != s.row_x) {
                window.refresh();
            }
        }, |_, _, _, _| {}).absolute().inset_0())
        .children(labels.iter().enumerate().map(|(ix, label)| {
            let on_pick = on_pick.clone();
            let st = st.clone();
            let sel = ix == selected;
            let seg_id = ElementId::Name(format!("{id}-{ix}").into());
            let el = div()
                .id(seg_id.clone())
                .relative()
                .h_full()
                .px(px(12.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(radius::R6))
                .ink(T::Body)
                .font_weight(FontWeight::MEDIUM)
                .text_color(if sel { i.text } else { i.text2 })
                .hover(|s| s.text_color(ink().text))
                .role(gpui_kit::Role::Tab)
                .child(canvas(
                    move |b, window, cx| {
                        let moved = st.update(cx, |s, _| {
                            // Relative to the row (measured just before), so resizing never makes the thumb trail.
                            let span = (b.origin.x.as_f32() - s.row_x, b.size.width.as_f32());
                            if s.spans.len() <= ix {
                                s.spans.resize(ix + 1, (0., 0.));
                            }
                            std::mem::replace(&mut s.spans[ix], span) != span
                        });
                        if moved {
                            window.refresh();
                        }
                    },
                    |_, _, _, _| {},
                ).absolute().inset_0())
                .child(SharedString::from(label.to_string()))
                .on_click(move |_, w, cx| on_pick(ix, w, cx));
            focusable(el, &seg_id, i.page, window, cx)
        }))
        .into_any_element()
}

// ---------- switch, checkbox ----------

/// 40 x 24 switch, knob 18; knob springs (0.2 / 0.7), track colour tweens 180 ms.
pub fn switch(id: impl Into<ElementId>, on: bool, on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
    let i = ink();
    let id: ElementId = id.into();
    let st = window.use_keyed_state(id.clone(), cx, |_, _| (Animated::new(if on { 1.0f32 } else { 0. }, super::feel::KNOB), Tween::fade(if on { 1.0f32 } else { 0. })));
    let (k, c, moving) = st.update(cx, |(k, c), _| {
        k.animate_to(if on { 1. } else { 0. });
        c.animate_to(if on { 1. } else { 0. }, ms(180), Ease::Out(3));
        let m = k.tick() | c.tick();
        (k.value(), c.value(), m)
    });
    motion::drive(window, moving);
    let track = mix(i.wash3, i.accent, c);
    let el = div()
        .id(id.clone())
        .relative()
        .w(px(40.))
        .h(px(24.))
        .flex_shrink_0()
        .rounded(px(radius::FULL))
        .bg(track)
        .role(gpui_kit::Role::Switch)
        .child(div().absolute().top(px(3.)).left(px(3. + 16. * k)).size(px(18.)).rounded(px(radius::FULL)).bg(i.white).shadow(super::tokens::shadow_sm()))
        .on_click(move |_, w, cx| on_toggle(!on, w, cx));
    focusable(el, &id, i.page, window, cx).into_any_element()
}

/// 16 px checkbox: mark fades 120 ms and springs in size (0.2 / 0.6).
pub fn checkbox(id: impl Into<ElementId>, checked: bool, on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
    let i = ink();
    let id: ElementId = id.into();
    let st = window.use_keyed_state(id.clone(), cx, |_, _| (Tween::fade(if checked { 1.0f32 } else { 0. }), Animated::new(if checked { 1.0f32 } else { 0.6 }, Spring::new(0.2, 0.6))));
    let (o, s, moving) = st.update(cx, |(o, s), _| {
        o.animate_to(if checked { 1. } else { 0. }, ms(120), Ease::Out(3));
        s.animate_to(if checked { 1. } else { 0.6 });
        let m = o.tick() | s.tick();
        (o.value(), s.value(), m)
    });
    motion::drive(window, moving);
    let el = div()
        .id(id.clone())
        .size(px(16.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius::R4))
        .border_1()
        .border_color(if checked { i.accent } else { i.edge_strong })
        .bg(i.accent.opacity(o))
        .role(gpui_kit::Role::CheckBox)
        .child(glyph("check", 12. * s).text_color(i.on_accent.opacity(o)))
        .on_click(move |_, w, cx| on_toggle(!checked, w, cx));
    focusable(el, &id, i.page, window, cx).into_any_element()
}

fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b) = (gpui_kit::Rgba::from(a), gpui_kit::Rgba::from(b));
    gpui_kit::Rgba { r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t, a: a.a + (b.a - a.a) * t }.into()
}

// ---------- small atoms ----------

/// Unread count pill (h 19, xs bold): accent with its ink, or muted.
pub fn count_pill(n: u32, muted: bool) -> AnyElement {
    let i = ink();
    let label = if n > 99 { "99+".to_owned() } else { n.to_string() };
    div()
        .h(px(19.))
        .min_w(px(19.))
        .px(px(5.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius::FULL))
        .bg(if muted { i.wash3 } else { i.accent })
        .ink(T::Xs)
        .font_weight(FontWeight::BOLD)
        .tnum()
        .text_color(if muted { i.text2 } else { i.on_accent })
        .child(label)
        .into_any_element()
}

/// Round avatar; initials on `wash3` while the picture loads. `online` adds the 10 px dot with a
/// 2 px ring in `ring_bg` (the row's current background).
pub fn avatar(image: Option<Arc<RenderImage>>, initials: &str, side: f32, online: Option<Hsla>) -> AnyElement {
    let i = ink();
    let face = div().size(px(side)).rounded(px(radius::FULL)).overflow_hidden().flex_shrink_0();
    let face = match image {
        Some(image) => face.child(img(ImageSource::Render(image)).size_full().rounded(px(radius::FULL))),
        None => face.bg(i.wash3).flex().items_center().justify_center().text_color(i.text2).ink(if side > 40. { T::Lg } else { T::Xs }).child(SharedString::from(initials.to_owned())),
    };
    div()
        .relative()
        .size(px(side))
        .flex_shrink_0()
        .child(face)
        .when_some(online, |d, ring| d.child(div().absolute().right(px(-1.)).bottom(px(-1.)).size(px(14.)).rounded(px(radius::FULL)).bg(ring).p(px(2.)).child(div().size_full().rounded(px(radius::FULL)).bg(i.success))))
        .into_any_element()
}

/// Unseen-story ring: 2.5 px gradient (accent, swept 60 degrees of hue) + 2 px gap in `gap_bg`; seen = `edge.strong`.
pub fn story_ring(child: AnyElement, side: f32, seen: bool, gap_bg: Hsla) -> AnyElement {
    let i = ink();
    let (stroke, gap) = (2.5, 2.);
    let layer = || div().absolute().inset_0().rounded(px(radius::FULL));
    let [a, b, c] = i.ring_story;
    div()
        .relative()
        .size(px(side + 2. * (stroke + gap)))
        .flex_shrink_0()
        .rounded(px(radius::FULL))
        .when(seen, |d| d.bg(i.edge_strong))
        .when(!seen, |d| {
            // Two-stop gradients only: the third colour fades in over the first sweep.
            d.child(layer().bg(linear_gradient(45., linear_color_stop(a, 0.), linear_color_stop(b, 0.6))))
                .child(layer().bg(linear_gradient(45., linear_color_stop(c.opacity(0.), 0.5), linear_color_stop(c, 1.))))
        })
        .child(layer().m(px(stroke)).bg(gap_bg).flex().items_center().justify_center().child(child))
        .into_any_element()
}

thread_local! {
    static LOOP_PENDING: Cell<bool> = const { Cell::new(false) };
    /// Views drawing a loop this frame: each is told to redraw (a window refresh alone reuses a
    /// cached view's last frame, which froze the typing dots).
    static LOOP_VIEWS: std::cell::RefCell<Vec<gpui_kit::EntityId>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Ambient loops redraw at 30 fps (one timer for all of them) and stop under reduced motion.
pub fn loop_frame(window: &Window, cx: &mut App) {
    if motion::reduced_motion() {
        return;
    }
    let view = window.current_view();
    LOOP_VIEWS.with(|v| {
        let mut v = v.borrow_mut();
        if !v.contains(&view) {
            v.push(view);
        }
    });
    if LOOP_PENDING.with(|p| p.replace(true)) {
        return;
    }
    window
        .spawn(cx, async move |cx| {
            cx.background_executor().timer(Duration::from_millis(33)).await;
            LOOP_PENDING.with(|p| p.set(false));
            let views = LOOP_VIEWS.with(|v| std::mem::take(&mut *v.borrow_mut()));
            let _ = cx.update(|w, cx| {
                for id in views {
                    cx.notify(id);
                }
                w.refresh();
            });
        })
        .detach();
}

fn clock() -> f32 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f32()
}

/// Skeleton block: opacity .55 to 1 over 900 ms (in-out), only after 150 ms of waiting.
pub fn skeleton(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> gpui_kit::Div {
    let since = *window.use_keyed_state(id.into(), cx, |_, _| Instant::now()).read(cx);
    let waited = since.elapsed().as_secs_f32();
    let o = if waited < 0.15 || motion::reduced_motion() {
        0.55
    } else {
        let t = ((clock() / 0.9) % 2.) as f32;
        0.55 + 0.45 * Ease::InOut(2).apply(if t > 1. { 2. - t } else { t })
    };
    if waited < 0.15 {
        window.request_animation_frame();
    } else {
        loop_frame(window, cx);
    }
    div().bg(ink().wash2).opacity(o).rounded(px(radius::R6))
}

/// Three dots, 800 ms cycle staggered 120 ms; drawn only while on screen.
pub fn typing_dots(color: Hsla, window: &Window, cx: &mut App) -> AnyElement {
    loop_frame(window, cx);
    let now = clock();
    div()
        .flex()
        .items_center()
        .gap(px(3.))
        .children((0..3).map(|k| {
            // Each dot rises 2 px and brightens in turn, a wave every 0.9 s (still under reduced motion).
            let t = ((now - k as f32 * 0.15).rem_euclid(0.9)) / 0.9;
            let wave = (1. - (t * 2. - 1.).abs()).powf(1.6);
            let (lift, rise) = if motion::reduced_motion() { (0.6, 0.) } else { (0.35 + 0.65 * wave, 2. * wave) };
            div().relative().top(px(-rise)).size(px(5.)).rounded(px(radius::FULL)).bg(color.opacity(lift))
        }))
        .into_any_element()
}
