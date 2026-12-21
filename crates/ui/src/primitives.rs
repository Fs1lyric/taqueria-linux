//! Restyled primitives: pressable surfaces, icon buttons, avatars, story rings, skeletons.
//!
//! GPUI has no element scale transform, so the press (scale .97) is rendered by
//! insetting the pressed surface and scaling SVG icons with `Transformation`; text never scales.

use std::{cell::Cell, rc::Rc, sync::Arc, time::{Duration, Instant}};

use crate::zoom::px;
use gpui_kit::{
    AnyElement, AnyView, App, AppContext, BoxShadow, ClickEvent, Context, Div, ElementId, Entity, Hsla, ImageSource,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Render, RenderImage, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, StyleRefinement, Task, Transformation, Window, div,
    img, linear_color_stop, linear_gradient, point, prelude::FluentBuilder, size, svg,
};
use motion::{Animated, Spring};

use crate::{
    assets::icon_path,
    theme::{radius, theme},
    typography::{Type, TypeExt},
};

pub type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Per-element press/hover animation, kept in GPUI keyed state.
pub struct PressState {
    pub scale: Animated<f32>,
    pub hover: Animated<f32>,
}

impl PressState {
    fn new() -> Self {
        Self { scale: Animated::new(1.0, Spring::PRESS), hover: Animated::fade(0.0, Spring::QUICK) }
    }
    /// Advance both springs; returns true while moving.
    fn tick(&mut self) -> bool {
        self.scale.tick() | self.hover.tick()
    }
}

/// Wire press + hover springs onto an interactive element.
pub fn press_handlers<E: InteractiveElement + StatefulInteractiveElement>(el: E, state: &Entity<PressState>, enabled: bool) -> E {
    if !enabled {
        return el;
    }
    let (down, up, out, hover) = (state.clone(), state.clone(), state.clone(), state.clone());
    el.on_mouse_down(MouseButton::Left, move |_, _, cx| {
        down.update(cx, |s, cx| {
            s.scale.animate_to(0.97);
            cx.notify();
        })
    })
    .on_mouse_up(MouseButton::Left, move |_, _, cx| {
        up.update(cx, |s, cx| {
            s.scale.animate_to(1.0);
            cx.notify();
        })
    })
    .on_mouse_up_out(MouseButton::Left, move |_, _, cx| {
        out.update(cx, |s, cx| {
            s.scale.animate_to(1.0);
            cx.notify();
        })
    })
    .on_hover(move |h, _, cx| {
        hover.update(cx, |s, cx| {
            s.hover.animate_to(if *h { 1.0 } else { 0.0 });
            if !*h {
                s.scale.animate_to(1.0);
            }
            cx.notify();
        })
    })
}

pub fn use_press(id: &ElementId, window: &mut Window, cx: &mut App) -> (Entity<PressState>, f32, f32) {
    let state = window.use_keyed_state(id.clone(), cx, |_, _| PressState::new());
    let (moving, scale, hover) = state.update(cx, |s, _| (s.tick(), s.scale.value(), s.hover.value()));
    motion::drive(window, moving);
    (state, scale, hover)
}

fn with_alpha(c: Hsla, a: f32) -> Hsla {
    Hsla { a: c.a * a, ..c }
}

/// Keyboard focus: tab stop + 2px accent ring, 2px off the edge, only for keyboard focus (focus-visible).
/// Enter/Space fire `on_click` (GPUI synthesizes the click for focusable elements).
/// A Tab stop with the accent focus ring (keyboard focus only); Enter / Space click it.
pub fn focusable<E: InteractiveElement + StatefulInteractiveElement>(el: E, id: &ElementId, window: &mut Window, cx: &mut App) -> E {
    let fh = window.use_keyed_state((id.clone(), "focus"), cx, |_, cx| cx.focus_handle()).read(cx).clone();
    let t = theme(cx);
    let ring = |spread: f32, color: Hsla| BoxShadow { color, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(spread), inset: false };
    let shadow = vec![ring(4., t.accent), ring(2., t.bg_app)];
    el.key_context("Button").track_focus(&fh).tab_stop(true).focus_visible(move |s| s.shadow(shadow))
}

thread_local! {
    /// (tooltips open, when the last one closed): drives the warm-tooltip behaviour.
    static TIP_WARM: Cell<(u32, Option<Instant>)> = const { Cell::new((0, None)) };
}
const TIP_DELAY: Duration = Duration::from_millis(500);
const TIP_WARM_FOR: Duration = Duration::from_millis(300);

/// Tooltip view. GPUI builds it the moment the hover starts (its own show delay is 0); it stays
/// invisible for the cold delay unless another tooltip is open / closed < 300 ms ago, then springs in.
struct Tip {
    label: SharedString,
    shortcut: Option<SharedString>,
    p: Animated<f32>,
    _wait: Option<Task<()>>,
}

impl Tip {
    fn new(label: SharedString, shortcut: Option<SharedString>, cx: &mut Context<Self>) -> Self {
        let warm = TIP_WARM.with(|w| {
            let (open, last) = w.get();
            w.set((open + 1, last));
            open > 0 || last.is_some_and(|l| l.elapsed() < TIP_WARM_FOR)
        });
        let mut p = Animated::fade(0.0, Spring::SNAPPY);
        let mut wait = None;
        if warm {
            p.animate_to(1.0);
        } else {
            wait = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(TIP_DELAY).await;
                let _ = this.update(cx, |this, cx| {
                    this.p.animate_to(1.0);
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let moving = self.p.tick();
        motion::drive(window, moving);
        let p = self.p.value().clamp(0., 1.);
        let t = theme(cx).clone();
        // Transparent outer margin keeps the pill off the cursor; it slides 4px into place as it fades in.
        div().pt(px(10. + 4. * (1. - p))).pb(px(6.)).px(px(6.)).opacity(p).child(
            div()
                .h(px(26.))
                .px(px(9.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(radius::MD)
                .bg(t.surface3)
                .border_1()
                .border_color(t.border_subtle)
                .shadow(t.e2())
                .type_style(Type::Caption)
                .text_color(t.text)
                .child(self.label.clone())
                .when_some(self.shortcut.clone(), |d, k| d.child(div().text_color(t.text_tertiary).child(k))),
        )
    }
}

fn with_tip<E: StatefulInteractiveElement>(el: E, label: Option<SharedString>, shortcut: Option<SharedString>) -> E {
    let Some(label) = label else { return el };
    el.tooltip_show_delay(Duration::ZERO)
        .tooltip(move |_, cx| AnyView::from(cx.new(|cx| Tip::new(label.clone(), shortcut.clone(), cx))))
}

/// Round translucent-dark button with a white glyph for use over photos/video. `.side(..)` sets the
/// glyph size (box = side + 16); add `.tooltip(..)` and `.on_click(..)`; position it with a wrapper.
pub fn media_button(id: impl Into<ElementId>, icon: impl Into<SharedString>) -> IconButton {
    IconButton::new(id, icon).color(gpui_kit::white()).fill(crate::theme::Scrim::Medium.color())
}

// ---------------------------------------------------------------------------------------------

/// Clickable surfaces are buttons to screen readers (Narrator), named by `label`.
fn accessible(el: gpui_kit::Stateful<Div>, button: bool, label: Option<SharedString>) -> gpui_kit::Stateful<Div> {
    use gpui_kit::StatefulInteractiveElement as _;
    el.when(button, |el| el.role(gpui_kit::Role::Button)).when_some(label, |el, l| el.aria_label(l))
}

/// A row/card/button surface with hover tint and spring press.
#[derive(IntoElement)]
pub struct Pressable {
    id: ElementId,
    base: Div,
    radius: Pixels,
    fill: Option<Hsla>,
    selected: bool,
    on_click: Option<ClickHandler>,
    tooltip: Option<SharedString>,
    shortcut: Option<SharedString>,
    label: Option<SharedString>,
    children: Vec<AnyElement>,
}

impl Pressable {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self { id: id.into(), base: div(), radius: radius::MD, fill: None, selected: false, on_click: None, tooltip: None, shortcut: None, label: None, children: Vec::new() }
    }
    pub fn radius(mut self, r: Pixels) -> Self {
        self.radius = r;
        self
    }
    /// Resting fill (otherwise transparent).
    pub fn fill(mut self, c: Hsla) -> Self {
        self.fill = Some(c);
        self
    }
    pub fn selected(mut self, s: bool) -> Self {
        self.selected = s;
        self
    }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
    /// Hover label (500 ms cold, instant when warm).
    pub fn tooltip(mut self, label: impl Into<SharedString>) -> Self {
        self.tooltip = Some(label.into());
        self
    }
    /// Key hint shown after the tooltip label, e.g. "Ctrl+K". Needs `.tooltip`.
    pub fn shortcut(mut self, keys: impl Into<SharedString>) -> Self {
        self.shortcut = Some(keys.into());
        self
    }
    /// Name read by screen readers when there's no tooltip to take it from.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
}

impl Styled for Pressable {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}
impl ParentElement for Pressable {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements)
    }
}

impl RenderOnce for Pressable {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (state, scale, hover) = use_press(&self.id, window, cx);
        let t = theme(cx);
        // 0.97 → ~0.9px inset per side on a 60px row; feels like the surface sinking.
        let inset = px((1.0 - scale) * 30.0);
        let tint = if self.selected { t.overlay_press } else { with_alpha(t.overlay_hover, hover) };
        let fill = self.fill;
        let r = self.radius;
        let el = self.base.id(self.id.clone()).relative().rounded(r).child(
            div()
                .absolute()
                .top(inset)
                .bottom(inset)
                .left(inset)
                .right(inset)
                .rounded(r)
                .when_some(fill, |d, f| d.bg(f))
                .child(div().size_full().rounded(r).bg(tint)),
        );
        let on_click = self.on_click.clone();
        let el = accessible(focusable(press_handlers(el, &state, true), &self.id, window, cx), on_click.is_some(), self.label.or(self.tooltip.clone()));
        with_tip(el, self.tooltip, self.shortcut)
            .when_some(on_click, |el, f| el.cursor_pointer().on_click(move |e, w, cx| f(e, w, cx)))
            .children(self.children)
    }
}

// ---------------------------------------------------------------------------------------------

/// Lucide icon (from `assets/icons`).
pub fn icon(name: &str, side: f32, color: Hsla) -> gpui_kit::Svg {
    svg().path(icon_path(name)).size(px(side)).text_color(color)
}

/// Round icon-only button; the glyph itself scales on press.
#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: SharedString,
    side: f32,
    color: Option<Hsla>,
    fill: Option<Hsla>,
    selected: bool,
    on_click: Option<ClickHandler>,
    tooltip: Option<SharedString>,
    shortcut: Option<SharedString>,
    label: Option<SharedString>,
}

impl IconButton {
    pub fn new(id: impl Into<ElementId>, icon: impl Into<SharedString>) -> Self {
        Self { id: id.into(), icon: icon.into(), side: 20., color: None, fill: None, selected: false, on_click: None, tooltip: None, shortcut: None, label: None }
    }
    pub fn side(mut self, s: f32) -> Self {
        self.side = s;
        self
    }
    pub fn color(mut self, c: Hsla) -> Self {
        self.color = Some(c);
        self
    }
    pub fn selected(mut self, s: bool) -> Self {
        self.selected = s;
        self
    }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
    /// Resting background fill (hover darkens it); default is transparent with a hover tint.
    pub fn fill(mut self, c: Hsla) -> Self {
        self.fill = Some(c);
        self
    }
    /// Hover label (500 ms cold, instant when warm).
    pub fn tooltip(mut self, label: impl Into<SharedString>) -> Self {
        self.tooltip = Some(label.into());
        self
    }
    /// Key hint shown after the tooltip label, e.g. "Ctrl+K". Needs `.tooltip`.
    pub fn shortcut(mut self, keys: impl Into<SharedString>) -> Self {
        self.shortcut = Some(keys.into());
        self
    }
    /// Name read by screen readers when there's no tooltip to take it from.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (state, scale, hover) = use_press(&self.id, window, cx);
        let t = theme(cx);
        let color = self.color.unwrap_or(if self.selected { t.text } else { t.text_secondary });
        let box_side = px(self.side + 16.);
        let el = div()
            .id(self.id.clone())
            .size(box_side)
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius::FULL)
            .bg(match self.fill {
                Some(f) => Hsla { a: f.a + (1. - f.a) * 0.3 * hover, ..f },
                None => with_alpha(t.overlay_hover, hover),
            })
            .child(
                svg()
                    .path(icon_path(&self.icon))
                    .size(px(self.side))
                    .text_color(color)
                    .with_transformation(Transformation::scale(size(scale, scale))),
            );
        let on_click = self.on_click.clone();
        let el = accessible(focusable(press_handlers(el, &state, true), &self.id, window, cx), on_click.is_some(), self.label.or(self.tooltip.clone()));
        with_tip(el, self.tooltip, self.shortcut).when_some(on_click, |el, f| el.cursor_pointer().on_click(move |e, w, cx| f(e, w, cx)))
    }
}

// ---------------------------------------------------------------------------------------------

/// Circular avatar from a decoded image, with an initials fallback while loading.
pub fn avatar(image: Option<Arc<RenderImage>>, initials: &str, side: f32, tint: Hsla, cx: &App) -> Div {
    let t = theme(cx);
    let d = div().size(px(side)).rounded(radius::FULL).overflow_hidden().flex_shrink_0();
    match image {
        Some(image) => d.child(img(ImageSource::Render(image)).size_full().rounded(radius::FULL)),
        None => d
            .bg(tint)
            .flex()
            .items_center()
            .justify_center()
            .text_color(t.on_accent)
            .type_style(if side > 40. { Type::Headline } else { Type::Caption })
            .child(SharedString::from(initials.to_string())),
    }
}

/// Instagram story ring (PolarisStoryRing) around an avatar of `side` px: gap 2–3.5, stroke 1.8–3.2.
/// GPUI gradients have 2 stops, so the 4-stop sweep is stacked layers: yellow→orange, then pink and
/// lavender fading in from transparent at their stop positions (bottom-left → top-right).
pub fn story_ring(child: impl IntoElement, side: f32, seen: bool, cx: &App) -> Div {
    story_ring_on(child, side, seen, theme(cx).bg_app, cx)
}

/// `story_ring` whose gap matches `bg` (the surface it sits on, e.g. the DM list).
pub fn story_ring_on(child: impl IntoElement, side: f32, seen: bool, bg: gpui_kit::Hsla, cx: &App) -> Div {
    story_ring_close(child, side, seen, false, bg, cx)
}

/// `story_ring_on` that knows close friends: an unseen close-friends story rings solid green,
/// whichever look is on (Instagram's rule); seen, it greys out like any other.
pub fn story_ring_close(child: impl IntoElement, side: f32, seen: bool, close: bool, bg: gpui_kit::Hsla, cx: &App) -> Div {
    let t = theme(cx);
    let gap = if side <= 42. { 2. } else if side <= 56. { 2.5 } else if side <= 64. { 3. } else { 3.5 };
    let a = side / 2. + gap;
    let stroke = if a < 22. { 1.8 } else if a < 32. { 2.3 } else if a < 37. { 2.7 } else { 3.2 };
    // The new interface: a seen story is a hairline, not a band (the gap grows to keep the size).
    let (gap, stroke) = if seen && crate::ink::theme::hosting() { (gap + stroke - 1.2, 1.2) } else { (gap, stroke) };
    let layer = || div().absolute().inset_0().rounded(radius::FULL);
    let stop = |i: usize, at: f32, o: f32| linear_color_stop(t.ring_story[i].opacity(o), at);
    div()
        .size(px(side + 2. * (gap + stroke)))
        .relative()
        .rounded(radius::FULL)
        .flex_shrink_0()
        .when(seen, |d| d.bg(t.ring_seen))
        .when(!seen && close, |d| d.bg(gpui_kit::rgb(0x1ec95a)))
        .when(!seen && !close, |d| {
            d.child(layer().bg(linear_gradient(45., stop(0, 0.12, 1.), stop(1, 0.35, 1.))))
                .child(layer().bg(linear_gradient(45., stop(2, 0.35, 0.), stop(2, 0.58, 1.))))
                .child(layer().bg(linear_gradient(45., stop(3, 0.58, 0.), stop(3, 0.80, 1.))))
        })
        .child(layer().m(px(stroke)).bg(bg).flex().items_center().justify_center().child(child))
}

/// Static skeleton block (no shimmer loop: idle CPU stays ~0).
pub fn skeleton(cx: &App) -> Div {
    div().bg(theme(cx).surface4).rounded(radius::SM)
}

/// Centered icon + title + optional body + optional button: empty lists and failed loads.
pub fn empty_state(glyph: &str, title: impl Into<SharedString>, body: impl Into<SharedString>, action: Option<(&'static str, ClickHandler)>, cx: &App) -> AnyElement {
    let t = theme(cx);
    let (title, body) = (title.into(), body.into());
    div()
        .w_full()
        .py(px(60.))
        .flex()
        .flex_col()
        .items_center()
        .gap_4()
        .child(div().size(px(96.)).rounded(radius::FULL).border_2().border_color(t.text).flex().items_center().justify_center().child(icon(glyph, 44., t.text)))
        .child(div().type_style(Type::Display).font_weight(gpui_kit::FontWeight::BOLD).text_color(t.text).child(title))
        .when(!body.is_empty(), |d| d.child(div().max_w(px(350.)).text_center().type_style(Type::Body).text_color(t.text_secondary).child(body)))
        .when_some(action, |d, (label, on_click)| {
            d.child(
                Pressable::new(ElementId::Name(format!("empty-{label}").into()))
                    .radius(radius::MD)
                    .fill(t.accent_fill)
                    .px(px(20.))
                    .py(px(8.))
                    .on_click(move |e, w, cx| on_click(e, w, cx))
                    .child(div().type_style(Type::CalloutStrong).text_color(t.on_accent_fill).child(label)),
            )
        })
        .into_any_element()
}

/// A failed load: "Couldn't load", a short reason and "Try again".
pub fn error_state(reason: impl Into<SharedString>, on_retry: impl Fn(&mut Window, &mut App) + 'static, cx: &App) -> AnyElement {
    empty_state("triangle-alert", "Couldn't load", reason, Some(("Try again", Rc::new(move |_, w, cx| on_retry(w, cx)))), cx)
}
