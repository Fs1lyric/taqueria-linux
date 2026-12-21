//! Floating layers (DESIGN.md 5.6): the overlay surface, menus that unfurl from their anchored
//! corner, dialogs, and the toast stack. Solid `overlay` fill + hairline + shadow.lg (no blur in
//! GPUI). The owner keeps each one as an `Entity` and drops it once `is_closed()`.

use std::{rc::Rc, time::Duration};

use gpui_kit::{
    Anchor, AnyElement, App, Context, DismissEvent, EventEmitter, FocusHandle, Focusable, Hsla, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, ParentElement, Pixels, Point, Render, SharedString, StatefulInteractiveElement, Styled, Task, Window, anchored, deferred, div,
    prelude::FluentBuilder,
};
use motion::{Ease, Tween, ms};

use super::{
    controls::{Button, Kind, glyph},
    text::{InkText, T},
    tokens::{ink, nest, radius, shadow_lg},
};
use crate::zoom::px;

pub type Act = Rc<dyn Fn(&mut Window, &mut App)>;

/// The floating surface every overlay sits on.
pub fn surface() -> gpui_kit::Div {
    let i = ink();
    div().bg(i.overlay).border_1().border_color(i.edge).rounded(px(radius::R12)).shadow(shadow_lg())
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

// ---------- menu ----------

pub enum Entry {
    Item { label: SharedString, icon: Option<&'static str>, shortcut: Option<SharedString>, danger: bool, act: Act },
    Header(SharedString),
    Sep,
}

impl Entry {
    pub fn item(label: impl Into<SharedString>, act: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Entry::Item { label: label.into(), icon: None, shortcut: None, danger: false, act: Rc::new(act) }
    }
    pub fn icon(mut self, name: &'static str) -> Self {
        if let Entry::Item { icon, .. } = &mut self {
            *icon = Some(name);
        }
        self
    }
    pub fn shortcut(mut self, k: impl Into<SharedString>) -> Self {
        if let Entry::Item { shortcut, .. } = &mut self {
            *shortcut = Some(k.into());
        }
        self
    }
    pub fn danger(mut self) -> Self {
        if let Entry::Item { danger, .. } = &mut self {
            *danger = true;
        }
        self
    }
    fn height(&self) -> f32 {
        match self {
            Entry::Item { .. } => ITEM_H,
            Entry::Header(_) => 28.,
            Entry::Sep => 9.,
        }
    }
}

const ITEM_H: f32 = 32.;
const MENU_PAD: f32 = 4.;

pub struct Menu {
    entries: Vec<Entry>,
    at: Point<Pixels>,
    corner: Anchor,
    width: f32,
    /// Linear 0..1 over 200 ms; the unfurl curves read sub-ranges of it.
    t: Tween<f32>,
    fade: Tween<f32>,
    closing: bool,
    /// Keyboard / pointer highlight.
    active: Option<usize>,
    /// Picked item: blinks 50 off / 50 on, then acts.
    picked: Option<usize>,
    focus: FocusHandle,
    _blink: Option<Task<()>>,
}

impl EventEmitter<DismissEvent> for Menu {}
impl Focusable for Menu {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Menu {
    /// `corner` is the menu's corner pinned to `at` (TopLeft for a right-click, TopRight under a
    /// button at the right edge, ...); the menu unfurls away from it.
    pub fn new(entries: Vec<Entry>, at: Point<Pixels>, corner: Anchor, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut t = Tween::new(0.0);
        t.animate_to(1.0, ms(200), Ease::Linear);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self { entries, at, corner, width: 220., t, fade: Tween::fade(1.0), closing: false, active: None, picked: None, focus, _blink: None }
    }
    pub fn width(mut self, w: f32) -> Self {
        self.width = w;
        self
    }
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if !self.closing {
            self.closing = true;
            self.fade.animate_to(0.0, ms(120), Ease::Out(2));
            cx.emit(DismissEvent);
            cx.notify();
        }
    }
    pub fn is_closed(&self) -> bool {
        self.closing && self.fade.is_settled()
    }

    fn items(&self) -> impl Iterator<Item = usize> + '_ {
        self.entries.iter().enumerate().filter(|(_, e)| matches!(e, Entry::Item { .. })).map(|(ix, _)| ix)
    }

    fn step(&mut self, d: i32, cx: &mut Context<Self>) {
        let items: Vec<usize> = self.items().collect();
        if items.is_empty() {
            return;
        }
        let at = self.active.and_then(|a| items.iter().position(|&i| i == a));
        let n = items.len() as i32;
        let next = match at {
            Some(p) => (p as i32 + d).rem_euclid(n),
            None if d > 0 => 0,
            None => n - 1,
        };
        self.active = Some(items[next as usize]);
        cx.notify();
    }

    fn pick(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.closing || self.picked.is_some() {
            return;
        }
        let Some(Entry::Item { act, .. }) = self.entries.get(ix) else { return };
        let act = act.clone();
        self.picked = Some(ix);
        self.active = None;
        cx.notify();
        let blink = if motion::reduced_motion() { 0 } else { 100 };
        self._blink = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(blink)).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.active = Some(ix);
                this.close(cx);
                act(window, cx);
            });
        }));
        // Halfway through the blink the highlight comes back on.
        if blink > 0 {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(50)).await;
                let _ = this.update(cx, |this, cx| {
                    this.active = Some(ix);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match e.keystroke.key.as_str() {
            "down" => self.step(1, cx),
            "up" => self.step(-1, cx),
            "enter" | "space" => {
                if let Some(a) = self.active {
                    self.pick(a, window, cx)
                }
            }
            "escape" => self.close(cx),
            _ => {
                // Typeahead: the next item starting with that letter.
                let Some(ch) = e.keystroke.key_char.as_ref().and_then(|s| s.chars().next()).map(|c| c.to_lowercase().next().unwrap_or(c)) else { return };
                let items: Vec<usize> = self.items().collect();
                let start = self.active.and_then(|a| items.iter().position(|&i| i == a)).map_or(0, |p| p + 1);
                let hit = (0..items.len()).map(|k| items[(start + k) % items.len()]).find(|&ix| match &self.entries[ix] {
                    Entry::Item { label, .. } => label.chars().next().is_some_and(|c| c.to_lowercase().next() == Some(ch)),
                    _ => false,
                });
                if hit.is_some() {
                    self.active = hit;
                    cx.notify();
                }
            }
        }
    }
}

impl Render for Menu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        motion::drive(window, self.t.tick() | self.fade.tick());
        let i = ink();
        let t = self.t.value();
        let seg = |end: f32| Ease::OutCirc.apply((t / end).min(1.));
        let (fw, fh, op) = (lerp(0.5, 1., seg(0.6)), lerp(0.3, 1., seg(0.9)), lerp(0.2, 1., seg(0.3)) * self.fade.value());
        let full_h = MENU_PAD * 2. + self.entries.iter().map(Entry::height).sum::<f32>();
        let inner_r = nest(radius::R12, &[MENU_PAD]);
        let blinking = self.picked.is_some();
        let rows = self.entries.iter().enumerate().map(|(ix, e)| -> AnyElement {
            match e {
                Entry::Sep => div().h(px(9.)).flex().items_center().child(div().h(px(1.)).w_full().bg(i.edge)).into_any_element(),
                Entry::Header(l) => div().h(px(28.)).px(px(8.)).flex().items_center().ink(T::Xs).text_color(i.text3).child(l.clone()).into_any_element(),
                Entry::Item { label, icon, shortcut, danger, .. } => {
                    let fg = if *danger { i.danger } else { i.text };
                    let lit = self.active == Some(ix);
                    div()
                        .id(ix)
                        .h(px(ITEM_H))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .rounded(px(inner_r))
                        .when(lit, |d| d.bg(i.hover))
                        .when(!blinking, |d| d.hover(|s| s.bg(ink().hover)))
                        .text_color(fg)
                        .ink(T::Body)
                        .role(gpui_kit::Role::MenuItem)
                        .aria_label(label.clone())
                        .when_some(*icon, |d, n| d.child(glyph(n, 16.).text_color(if *danger { i.danger } else { i.text2 })))
                        .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                        .when_some(shortcut.clone(), |d, k| d.child(div().ink(T::Sm).text_color(i.text3).child(k)))
                        .on_mouse_move(cx.listener(move |this, _, _, cx| {
                            if this.active != Some(ix) && this.picked.is_none() {
                                this.active = Some(ix);
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| this.pick(ix, window, cx)))
                        .into_any_element()
                }
            }
        });
        let w = self.width;
        deferred(
            anchored().position(self.at).anchor(self.corner).snap_to_window_with_margin(px(8.)).child(
                surface()
                    .id("ink-menu")
                    .track_focus(&self.focus)
                    .key_context("CtxMenu")
                    .w(px(w * fw))
                    .h(px(full_h * fh))
                    .overflow_hidden()
                    .opacity(op)
                    .when(!self.closing, |d| d.occlude())
                    .role(gpui_kit::Role::Menu)
                    .on_key_down(cx.listener(|this, e, window, cx| this.key(e, window, cx)))
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close(cx)))
                    .on_hover(cx.listener(|this, h: &bool, _, cx| {
                        if !*h && this.picked.is_none() {
                            this.active = None;
                            cx.notify();
                        }
                    }))
                    // Content keeps its full size and is revealed by the growing clip.
                    .child(div().w(px(w - 2.)).p(px(MENU_PAD)).flex().flex_col().children(rows)),
            ),
        )
        .with_priority(2)
    }
}

// ---------- dialog ----------

pub struct DialogAction {
    pub label: SharedString,
    pub kind: Kind,
    pub act: Act,
}

impl DialogAction {
    pub fn new(label: impl Into<SharedString>, kind: Kind, act: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self { label: label.into(), kind, act: Rc::new(act) }
    }
}

/// A centred decision: title, body, buttons (the last one is the main one). Scrim and Esc cancel.
pub struct Dialog {
    title: SharedString,
    body: SharedString,
    actions: Vec<DialogAction>,
    appear: Tween<f32>,
    closing: bool,
    focus: FocusHandle,
}

impl EventEmitter<DismissEvent> for Dialog {}

impl Dialog {
    pub fn new(title: impl Into<SharedString>, body: impl Into<SharedString>, actions: Vec<DialogAction>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut appear = Tween::fade(0.0);
        appear.animate_to(1.0, ms(200), Ease::Out(3));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self { title: title.into(), body: body.into(), actions, appear, closing: false, focus }
    }
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if !self.closing {
            self.closing = true;
            self.appear.animate_to(0.0, ms(130), Ease::In(2));
            cx.emit(DismissEvent);
            cx.notify();
        }
    }
    pub fn is_closed(&self) -> bool {
        self.closing && self.appear.is_settled()
    }
}

impl Render for Dialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        motion::drive(window, self.appear.tick());
        let i = ink();
        let a = self.appear.value();
        let rise = if motion::reduced_motion() { 0. } else { 4. * (1. - a) };
        let buttons = self.actions.iter().enumerate().map(|(ix, b)| {
            let act = b.act.clone();
            let this = cx.entity().downgrade();
            Button::new(("dialog-btn", ix), b.label.clone()).kind(b.kind).on_surface(i.overlay).on_click(move |_, window, cx| {
                let _ = this.update(cx, |this, cx| this.close(cx));
                act(window, cx);
            })
        });
        deferred(
            div()
                .id("ink-dialog-scrim")
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(i.scrim.opacity(i.scrim.a * a))
                .when(!self.closing, |d| d.occlude())
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.close(cx)))
                .child(
                    surface()
                        .id("ink-dialog")
                        .track_focus(&self.focus)
                        .w(px(400.))
                        .p(px(20.))
                        .mt(px(rise))
                        .opacity(a)
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .role(gpui_kit::Role::Dialog)
                        .aria_label(self.title.clone())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                            if e.keystroke.key == "escape" {
                                this.close(cx)
                            }
                        }))
                        .child(div().ink(T::Lg).text_color(i.text).child(self.title.clone()))
                        .when(!self.body.is_empty(), |d| d.child(div().ink(T::Body).text_color(i.text2).child(self.body.clone())))
                        .child(div().mt(px(12.)).flex().justify_end().gap(px(8.)).children(buttons)),
                ),
        )
        .with_priority(3)
    }
}

// ---------- toasts ----------

/// What a toast is about; tints its glyph.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Success,
    Saved,
    Info,
    Error,
}

impl Tone {
    /// `nav::Req::Toast` kinds: 0 success, 1 saved, 2 info, 3 error.
    pub fn from_kind(k: usize) -> Self {
        [Tone::Success, Tone::Saved, Tone::Info, Tone::Error].get(k).copied().unwrap_or(Tone::Info)
    }
    fn look(self) -> (&'static str, Hsla) {
        let i = ink();
        match self {
            Tone::Success => ("circle-check", i.success),
            Tone::Saved => ("bookmark-fill", i.accent),
            Tone::Info => ("info", i.text2),
            Tone::Error => ("triangle-alert", i.danger),
        }
    }
}

struct Toast {
    key: u64,
    title: SharedString,
    body: SharedString,
    tone: Tone,
    action: Option<(SharedString, Act)>,
    appear: Tween<f32>,
    /// Distance from the bottom of the stack (reflows when a toast leaves).
    y: Tween<f32>,
    leaving: bool,
    _life: Task<()>,
}

const TOAST_GAP: f32 = 8.;

/// The toast stack, bottom-right. In: 16 px rise + fade 260 out(3); the rest reflow 260; out
/// 160 in(2). A hovered stack doesn't expire.
#[derive(Default)]
pub struct Toasts {
    list: Vec<Toast>,
    next: u64,
    hovered: bool,
}

impl Toasts {
    pub fn push(&mut self, title: impl Into<SharedString>, body: impl Into<SharedString>, tone: Tone, action: Option<(SharedString, Act)>, cx: &mut Context<Self>) {
        let key = self.next;
        self.next += 1;
        let life = if action.is_some() { 6000 } else { 4000 };
        let mut appear = Tween::fade(0.0);
        appear.animate_to(1.0, ms(260), Ease::Out(3));
        let _life = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(life)).await;
            // Hovered: check again in a moment instead of leaving under the pointer.
            while this.update(cx, |t, _| t.hovered).unwrap_or(false) {
                cx.background_executor().timer(Duration::from_millis(1200)).await;
            }
            let _ = this.update(cx, |t, cx| t.dismiss(key, cx));
        });
        self.list.push(Toast { key, title: title.into(), body: body.into(), tone, action, appear, y: Tween::new(0.0), leaving: false, _life });
        self.list.truncate_front(4);
        self.reflow();
        cx.notify();
    }

    pub fn dismiss(&mut self, key: u64, cx: &mut Context<Self>) {
        if let Some(t) = self.list.iter_mut().find(|t| t.key == key && !t.leaving) {
            t.leaving = true;
            t.appear.animate_to(0.0, ms(160), Ease::In(2));
            self.reflow();
            cx.notify();
        }
    }

    fn height(t: &Toast) -> f32 {
        if t.body.is_empty() { 44. } else { 60. }
    }

    /// Newest at the bottom; each toast sits above the ones that came after it.
    fn reflow(&mut self) {
        let mut y = 0.;
        for t in self.list.iter_mut().rev() {
            if t.leaving {
                continue;
            }
            if t.appear.value() == 0. && t.y.value() == 0. {
                t.y.snap(y);
            } else {
                t.y.animate_to(y, ms(260), Ease::Out(3));
            }
            y += Self::height(t) + TOAST_GAP;
        }
    }
}

trait TruncateFront {
    fn truncate_front(&mut self, n: usize);
}
impl<T> TruncateFront for Vec<T> {
    fn truncate_front(&mut self, n: usize) {
        if self.len() > n {
            self.drain(..self.len() - n);
        }
    }
}

impl Render for Toasts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut moving = false;
        for t in &mut self.list {
            moving |= t.appear.tick() | t.y.tick();
        }
        self.list.retain(|t| !(t.leaving && t.appear.is_settled()));
        motion::drive(window, moving);
        let i = ink();
        let reduced = motion::reduced_motion();
        let rows = self.list.iter().map(|t| {
            let a = t.appear.value();
            let rise = if reduced || t.leaving { 0. } else { 16. * (1. - a) };
            let (icon, tint) = t.tone.look();
            let key = t.key;
            surface()
                .id(("toast", key))
                .absolute()
                .right_0()
                .bottom(px(t.y.value() - rise))
                .w(px(340.))
                .h(px(Self::height(t)))
                .px(px(12.))
                .flex()
                .items_center()
                .gap(px(10.))
                .opacity(a)
                .role(gpui_kit::Role::Status)
                .child(glyph(icon, 18.).text_color(tint))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().ink(T::BodyStrong).text_color(i.text).truncate().child(t.title.clone()))
                        .when(!t.body.is_empty(), |d| d.child(div().ink(T::Sm).text_color(i.text2).truncate().child(t.body.clone()))),
                )
                .when_some(t.action.clone(), |d, (label, act)| {
                    d.child(Button::new(("toast-act", key), label).ghost().size(28.).on_surface(i.overlay).on_click(move |_, w, cx| act(w, cx)))
                })
                .child(super::controls::IconButton::new(("toast-x", key), "x").size(28.).on_surface(i.overlay).tooltip("Dismiss").on_click(cx.listener(move |this, _, _, cx| this.dismiss(key, cx))))
        });
        let stack_h = self.list.iter().filter(|t| !t.leaving).map(|t| Self::height(t) + TOAST_GAP).sum::<f32>().max(1.);
        deferred(
            div().absolute().right(px(16.)).bottom(px(16.)).w(px(340.)).h(px(stack_h)).child(
                div()
                    .id("ink-toasts")
                    .size_full()
                    .relative()
                    .on_hover(cx.listener(|this, h: &bool, _, _| this.hovered = *h))
                    .children(rows),
            ),
        )
        .with_priority(4)
        .into_any_element()
    }
}
