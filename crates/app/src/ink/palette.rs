//! Ctrl K: one place to find people, hashtags, places, chats and actions (DESIGN.md 2). 640 wide,
//! 88 from the top. It replaces both of classic's Ctrl K and its Search panel, so it does all they
//! did: the actions; Instagram's search 200 ms after the last key (people, hashtags, places);
//! people you opened this run as recent searches (each removable, or clear them all). Enter on a
//! person opens your chat with them (their profile if there's none); Shift Enter their profile.
//!
//! Opened all day, so it's quick: 170 ms in, the selection glides on the indicator spring and
//! follows the pointer, the list's height follows its results, keyboard moves scroll the selection
//! into view smoothly.

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, EventEmitter, Global, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement,
    Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window, deferred, div, point, prelude::FluentBuilder,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use motion::{Animated, Tween};
use ui::{
    ink::{
        IconButton, InkText, T, feel, glyph, ink, nest,
        overlay::surface,
        radius,
        theme::{Accent, Base, Mode},
    },
    px,
};

use crate::data::CollectionKey;

#[derive(Clone, PartialEq, Debug)]
pub enum Run {
    Home,
    Explore,
    Reels,
    Messages,
    Notifications,
    Profile,
    Settings,
    NewMessage,
    Refresh,
    Shortcuts,
    GameMode,
    CalmFeed,
    Classic,
    Mode,
    Base(Base),
    Accent(Accent),
    Contrast(f32),
    /// Your chat with this person if there is one, else their profile.
    Person(u64),
    PersonProfile(u64),
    /// A hashtag's or place's posts.
    Collection(CollectionKey),
    /// Handled here: empties the recent searches.
    ClearRecent,
}

/// People opened from here this run, newest first (classic's Search panel kept the same).
#[derive(Default)]
struct Recent(Vec<u64>);
impl Global for Recent {}

#[derive(Clone)]
struct Row {
    title: SharedString,
    /// Keys, "@username", or a hashtag / place subtitle.
    hint: SharedString,
    icon: &'static str,
    run: Run,
    /// A recent search: it gets a remove button.
    recent: bool,
}

fn actions() -> Vec<Row> {
    let c = |title: String, icon, keys: &str, run| Row { title: title.into(), hint: keys.to_owned().into(), icon, run, recent: false };
    let dark = ui::ink::theme::spec().mode == Mode::Dark;
    let mut v = vec![
        c("Go to Home".into(), "house", "Ctrl 1", Run::Home),
        c("Go to Explore".into(), "compass", "Ctrl 2", Run::Explore),
        c("Go to Reels".into(), "clapperboard", "Ctrl 3", Run::Reels),
        c("Go to Messages".into(), "send", "Ctrl 4", Run::Messages),
        c("Go to Notifications".into(), "heart", "Ctrl 5", Run::Notifications),
        c("Go to your profile".into(), "user", "", Run::Profile),
        c("Go to Settings".into(), "settings", "", Run::Settings),
        c("New message".into(), "square-pen", "", Run::NewMessage),
        c("Refresh the feed".into(), "refresh-cw", "Ctrl R", Run::Refresh),
        c("Keyboard shortcuts".into(), "keyboard", "F1", Run::Shortcuts),
        c("Turn game mode on or off".into(), "gamepad-2", "", Run::GameMode),
        c("Turn calm feed on or off".into(), "leaf", "", Run::CalmFeed),
        c("Switch to the classic interface".into(), "square", "", Run::Classic),
        c(if dark { "Switch to light mode" } else { "Switch to dark mode" }.into(), "moon", "Ctrl Shift L", Run::Mode),
    ];
    v.extend(Base::ALL.map(|b| c(format!("Theme: {}", b.label()), "aperture", "", Run::Base(b))));
    v.extend(Accent::ALL.map(|a| c(format!("Accent: {}", a.label()), "circle-check", "", Run::Accent(a))));
    v.extend([("soft", 0.15), ("normal", 0.5), ("high", 1.0)].map(|(l, k)| c(format!("Contrast: {l}"), "info", "", Run::Contrast(k))));
    v
}

fn person(id: u64, recent: bool, cx: &App) -> Row {
    let u = crate::data::user(cx, id);
    Row { title: u.name.clone().into(), hint: format!("@{}", u.username).into(), icon: "", run: Run::Person(id), recent }
}

/// What an empty query lists: recent people (and a way to clear them), then every action.
fn resting(cx: &App) -> Vec<Row> {
    let recent = cx.try_global::<Recent>().map(|r| r.0.clone()).unwrap_or_default();
    let mut v: Vec<Row> = recent.iter().map(|&id| person(id, true, cx)).collect();
    if !v.is_empty() {
        v.push(Row { title: "Clear recent searches".into(), hint: SharedString::default(), icon: "x", run: Run::ClearRecent, recent: false });
    }
    v.extend(actions());
    v
}

const ROW_H: f32 = 40.;
const MAX_ROWS: usize = 10;
const PAD: f32 = 6.;

pub struct Palette {
    input: Entity<InputState>,
    /// What's listed: matching actions, then people, hashtags and places once the search lands.
    hits: Vec<Row>,
    searching: Option<gpui_kit::Task<()>>,
    selected: usize,
    /// Changes with every new list, so the rows swap in.
    generation: u64,
    appear: Tween<f32>,
    /// Highlight's y inside the list, and the list's visible height (layout px).
    glide: Animated<f32>,
    height: Tween<f32>,
    /// Smooth scroll to keep a keyboard selection in view (real px, 0 = top).
    scroll: Animated<f32>,
    scrolling: bool,
    list: ScrollHandle,
    closing: bool,
    _sub: gpui_kit::Subscription,
}

impl EventEmitter<Run> for Palette {}

fn list_h(n: usize) -> f32 {
    n.clamp(1, MAX_ROWS) as f32 * ROW_H + 2. * PAD
}

impl Palette {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search people, hashtags, places and actions"));
        input.update(cx, |i, cx| i.focus(window, cx));
        let _sub = cx.subscribe(&input, |this: &mut Self, input, ev: &InputEvent, cx| match ev {
            InputEvent::Change => {
                let q = input.read(cx).value().trim().to_lowercase();
                this.query(q, cx);
            }
            InputEvent::PressEnter { shift, .. } => this.choose(this.selected, *shift, cx),
            _ => {}
        });
        let hits = resting(cx);
        let n = hits.len();
        let mut appear = Tween::fade(0.0);
        appear.animate_to(1.0, feel::PALETTE_IN.0, feel::PALETTE_IN.1);
        Self {
            input,
            hits,
            searching: None,
            selected: 0,
            generation: 0,
            appear,
            glide: Animated::new(0., feel::INDICATOR),
            height: Tween::new(list_h(n)),
            scroll: Animated::new(0., feel::INDICATOR),
            scrolling: false,
            list: ScrollHandle::new(),
            closing: false,
            _sub,
        }
    }

    fn query(&mut self, q: String, cx: &mut Context<Self>) {
        self.searching = None;
        if q.is_empty() {
            let rows = resting(cx);
            return self.set_hits(rows, cx);
        }
        let matching: Vec<Row> = actions().into_iter().filter(|c| q.split_whitespace().all(|w| c.title.to_lowercase().contains(w))).collect();
        self.set_hits(matching.clone(), cx);
        // Actions show at once; results join them (the top 4 actions stay) when the search lands.
        let source = cx.global::<crate::data::Data>().0.clone();
        self.searching = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(200)).await;
            let found = cx.background_executor().spawn(async move { source.search(&q) }).await;
            let _ = this.update(cx, |this, cx| {
                crate::data::refresh_users(cx);
                let mut rows = matching;
                rows.truncate(4);
                rows.extend(found.users.into_iter().take(30).map(|id| person(id, false, cx)));
                rows.extend(found.hashtags.into_iter().take(8).map(|(name, sub)| Row { title: format!("#{name}").into(), hint: sub.into(), icon: "", run: Run::Collection(CollectionKey::Hashtag(name)), recent: false }));
                rows.extend(found.places.into_iter().take(8).map(|(id, title, sub)| Row { title: title.clone().into(), hint: sub.into(), icon: "compass", run: Run::Collection(CollectionKey::Place { id, title }), recent: false }));
                this.searching = None;
                this.set_hits(rows, cx);
            });
        }));
    }

    fn set_hits(&mut self, hits: Vec<Row>, cx: &mut Context<Self>) {
        self.hits = hits;
        self.generation += 1;
        self.select(0, false, cx);
        self.height.animate_to(list_h(self.hits.len()), feel::RESIZE.0, feel::RESIZE.1);
        self.list.set_offset(point(gpui_kit::px(0.), gpui_kit::px(0.)));
        self.scroll.snap(0.);
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if !self.closing {
            self.closing = true;
            self.appear.animate_to(0.0, feel::PALETTE_OUT.0, feel::PALETTE_OUT.1);
            cx.notify();
        }
    }

    pub fn is_closed(&self) -> bool {
        self.closing && self.appear.is_settled()
    }

    /// Move the selection; `reveal` scrolls it into view (keyboard), the pointer never scrolls.
    fn select(&mut self, ix: usize, reveal: bool, cx: &mut Context<Self>) {
        self.selected = ix;
        self.glide.animate_to(ix as f32 * ROW_H);
        if reveal {
            let row = px(ROW_H).as_f32();
            let view = px(MAX_ROWS as f32 * ROW_H).as_f32();
            let now = -self.list.offset().y.as_f32();
            let top = ix as f32 * row;
            let target = if top < now { top } else if top + row > now + view { top + row - view } else { now };
            if (target - now).abs() > 0.5 {
                self.scroll.snap(now);
                self.scroll.animate_to(target);
                self.scrolling = true;
            }
        }
        cx.notify();
    }

    /// Drop people from the recent list (`None`: all of them) and show what's left.
    fn forget(&mut self, who: Option<u64>, cx: &mut Context<Self>) {
        let r = cx.default_global::<Recent>();
        match who {
            Some(id) => r.0.retain(|u| *u != id),
            None => r.0.clear(),
        }
        let rows = resting(cx);
        let keep = self.selected.min(rows.len().saturating_sub(1));
        self.set_hits(rows, cx);
        self.select(keep, false, cx);
    }

    fn choose(&mut self, ix: usize, shift: bool, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        let Some(row) = self.hits.get(ix).cloned() else { return };
        let run = match row.run {
            Run::ClearRecent => return self.forget(None, cx),
            Run::Person(id) => {
                let r = cx.default_global::<Recent>();
                r.0.retain(|u| *u != id);
                r.0.insert(0, id);
                r.0.truncate(20);
                if shift { Run::PersonProfile(id) } else { Run::Person(id) }
            }
            other => other,
        };
        cx.emit(run);
        self.close(cx);
    }

    fn key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let n = self.hits.len().max(1) as i32;
        let step = |d: i32| (self.selected as i32 + d).rem_euclid(n) as usize;
        match e.keystroke.key.as_str() {
            "down" => self.select(step(1), true, cx),
            "up" => self.select(step(-1), true, cx),
            "pagedown" => self.select((self.selected + MAX_ROWS).min(n as usize - 1), true, cx),
            "pageup" => self.select(self.selected.saturating_sub(MAX_ROWS), true, cx),
            "escape" => self.close(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn leading(row: &Row, sel: bool, window: &Window, cx: &mut App) -> AnyElement {
        let i = ink();
        match row.run {
            Run::Person(id) if row.icon.is_empty() => {
                let u = crate::data::user(cx, id).clone();
                let image = crate::images::get(crate::images::ImageKey::new(u.avatar_seed, 24., 24., window.scale_factor() * ui::zoom::zoom()), cx);
                ui::ink::avatar(image, &u.initials(), 24., None)
            }
            Run::Collection(CollectionKey::Hashtag(_)) => div().size(px(24.)).rounded(px(radius::FULL)).border_1().border_color(i.edge_strong).flex().items_center().justify_center().ink(T::BodyStrong).text_color(i.text2).child("#").into_any_element(),
            _ => div().size(px(24.)).flex().items_center().justify_center().child(glyph(row.icon, 16.).text_color(if sel { i.text } else { i.text2 })).into_any_element(),
        }
    }
}

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut moving = self.appear.tick() | self.glide.tick() | self.height.tick();
        if self.scrolling {
            self.scrolling = self.scroll.tick();
            self.list.set_offset(point(gpui_kit::px(0.), gpui_kit::px(-self.scroll.value())));
            moving |= self.scrolling;
        }
        motion::drive(window, moving);
        let i = ink();
        let a = self.appear.value();
        let reduced = motion::reduced_motion();
        // No element scale in GPUI: "scale .96 → 1" is width from 96% plus a small drop.
        let w = if reduced { 640. } else { 640. * (0.96 + 0.04 * a) };
        let drop = if reduced { 0. } else { 8. * (1. - a) };
        let inner_r = nest(radius::R12, &[PAD]);
        let leads: Vec<AnyElement> = self.hits.iter().enumerate().map(|(ix, r)| Self::leading(r, ix == self.selected, window, cx)).collect();
        let rows = div().relative().flex().flex_col().children(self.hits.iter().zip(leads).enumerate().map(|(ix, (row, lead))| {
            let sel = ix == self.selected;
            let forget = match row.run {
                Run::Person(id) if row.recent => Some(id),
                _ => None,
            };
            div()
                .id(ix)
                .h(px(ROW_H))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(10.))
                .role(gpui_kit::Role::ListBoxOption)
                .child(lead)
                .child(div().flex_1().min_w_0().truncate().ink(T::Body).text_color(if sel { i.text } else { i.text2 }).child(row.title.clone()))
                .when(!row.hint.is_empty(), |d| d.child(div().flex_shrink_0().max_w(px(220.)).truncate().ink(T::Sm).text_color(i.text3).child(row.hint.clone())))
                .when_some(forget, |d, id| {
                    d.child(IconButton::new(ElementId::NamedInteger("recent-x".into(), id), "x").size(28.).on_surface(i.overlay).tooltip("Remove").on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.forget(Some(id), cx);
                    })))
                })
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if this.selected != ix {
                        this.select(ix, false, cx);
                    }
                }))
                .on_click(cx.listener(move |this, e: &gpui_kit::ClickEvent, _, cx| this.choose(ix, e.modifiers().shift, cx)))
        }));
        let list = div()
            .id("ink-palette-list")
            .track_scroll(&self.list)
            .overflow_y_scroll()
            .h(px(self.height.value() - 2. * PAD))
            .child(
                div()
                    .relative()
                    .when(!self.hits.is_empty(), |d| d.child(div().absolute().left_0().right_0().top(px(self.glide.value())).h(px(ROW_H)).rounded(px(inner_r)).bg(i.hover)))
                    .when(self.hits.is_empty(), |d| d.child(div().h(px(ROW_H)).px(px(10.)).flex().items_center().ink(T::Body).text_color(i.text3).child(SharedString::from(if self.searching.is_some() { "Searching…" } else { "Nothing matches" }))))
                    .child(feel::appear("ink-palette-rows", self.generation, false, rows, window, cx)),
            );
        let person_selected = matches!(self.hits.get(self.selected).map(|r| &r.run), Some(Run::Person(_)));
        deferred(
            div()
                .id("ink-palette-scrim")
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .items_center()
                .pt(px(88. - drop))
                .bg(i.scrim.opacity(i.scrim.a * 0.5 * a))
                .when(!self.closing, |d| d.occlude())
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.close(cx)))
                .child(
                    surface()
                        .id("ink-palette")
                        .w(px(w))
                        .opacity(a)
                        .flex()
                        .flex_col()
                        .role(gpui_kit::Role::Dialog)
                        .aria_label("Search")
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .capture_key_down(cx.listener(|this, e, _, cx| this.key(e, cx)))
                        .child(
                            div()
                                .h(px(48.))
                                .px(px(14.))
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .border_b_1()
                                .border_color(i.edge)
                                .ink(T::Msg)
                                .child(glyph("search", 18.).text_color(i.text3))
                                .child(div().flex_1().child(Input::new(&self.input))),
                        )
                        .child(div().p(px(PAD)).child(list))
                        .child(
                            div()
                                .h(px(32.))
                                .px(px(14.))
                                .flex()
                                .items_center()
                                .gap(px(16.))
                                .border_t_1()
                                .border_color(i.edge)
                                .ink(T::Sm)
                                .text_color(i.text3)
                                .child("↑↓ to move")
                                .child(if person_selected { "Enter opens the chat · Shift Enter the profile" } else { "Enter to open" })
                                .child(div().flex_1())
                                .child("Esc to close"),
                        ),
                ),
        )
        .with_priority(3)
    }
}
