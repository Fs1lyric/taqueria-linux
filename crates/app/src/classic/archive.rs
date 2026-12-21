//! Your stories archive, and the "New highlight" picker over the same grid.

use std::sync::Arc;

use gpui_kit::{
    AppContext as _, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled, Task, Window,
    base::input::{Input, InputState},
    div, prelude::FluentBuilder,
};
use motion::{Animated, Spring};
use ui::{Pressable, Type, TypeExt, icon, px, radius, theme};

use crate::classic::data::{ArchivedStory as Story, Data};
use crate::classic::widgets::photo;

pub struct Archive {
    stories: Vec<Story>,
    /// Still fetching days.
    loading: bool,
    error: Option<String>,
    /// Picking stories for a new highlight (`Some`): the picks in order, first is the cover.
    picks: Option<Vec<usize>>,
    title: Entity<InputState>,
    saving: bool,
    closed: bool,
    appear: Animated<f32>,
    closing: bool,
    _load: Task<()>,
}

const COLS: usize = 4;
const TILE_W: f32 = 150.;
const TILE_H: f32 = 266.;
const GAP: f32 = 4.;

impl Archive {
    pub fn new(pick: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("Highlights".to_owned()));
        let data = cx.global::<Data>().0.clone();
        // Days first, then each day's stories in turn so the grid fills in as they come.
        let load = cx.spawn(async move |this, cx| {
            let d = data.clone();
            let days = match cx.background_spawn(async move { d.archive_days() }).await {
                Ok(days) => days,
                Err(e) => {
                    this.update(cx, |v, cx| {
                        v.loading = false;
                        v.error = Some(e);
                        cx.notify();
                    })
                    .ok();
                    return;
                }
            };
            for day in days {
                let d = data.clone();
                let mut got = cx.background_spawn(async move { d.archive_day(&day) }).await;
                got.sort_by_key(|s| std::cmp::Reverse(s.at));
                if this.update(cx, |v, cx| {
                    v.stories.extend(got);
                    cx.notify();
                })
                .is_err()
                {
                    return;
                }
            }
            this.update(cx, |v, cx| {
                v.loading = false;
                cx.notify();
            })
            .ok();
        });
        let mut appear = Animated::fade(0., Spring::QUICK);
        appear.animate_to(1.);
        Self { stories: Vec::new(), loading: true, error: None, picks: pick.then(Vec::new), title, saving: false, closed: false, appear, closing: false, _load: load }
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.closing = true;
        self.appear.animate_to(0.);
        cx.notify();
    }

    fn tap(&mut self, i: usize, at: gpui_kit::Point<gpui_kit::Pixels>, cx: &mut Context<Self>) {
        match &mut self.picks {
            Some(picks) => match picks.iter().position(|&p| p == i) {
                Some(at) => {
                    picks.remove(at);
                }
                None => picks.push(i),
            },
            None => {
                let s = &self.stories[i];
                let story = mock::Story { user: 0, seen: true, segments: vec![s.image], videos: vec![s.video.clone()], liked: Vec::new(), close: false };
                let origin = gpui_kit::Bounds::new(gpui_kit::point(at.x - px(TILE_W / 2.), at.y - px(TILE_H / 2.)), gpui_kit::size(px(TILE_W), px(TILE_H)));
                crate::classic::shell::open_story(cx, crate::classic::feed::OpenStory { segment: 0, stories: Arc::new(vec![story]), index: 0, origin, origins: vec![] });
            }
        }
        cx.notify();
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        let Some(picks) = self.picks.as_ref().filter(|p| !p.is_empty() && !self.saving) else { return };
        let ids: Vec<String> = picks.iter().map(|&i| self.stories[i].id.clone()).collect();
        let title = self.title.read(cx).value().trim().to_string();
        let title = if title.is_empty() { "Highlights".to_owned() } else { title };
        self.saving = true;
        let data = cx.global::<Data>().0.clone();
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { data.create_highlight(&title, &ids) }).await;
            this.update(cx, |v, cx| {
                v.saving = false;
                match result {
                    Ok(()) => {
                        crate::classic::shell::toast(cx, "Highlight added", "", 0);
                        crate::classic::profile::reload(cx);
                        v.close(cx);
                    }
                    Err(e) => crate::classic::shell::toast(cx, "Couldn't add the highlight", e, 3),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

impl Archive {
    /// One grid row. Only rows on screen are built, so only their photos load (250 MB cap).
    fn row(&self, r: usize, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let t = theme(cx).clone();
        let picking = self.picks.is_some();
        let picks = self.picks.as_deref().unwrap_or_default();
        let tiles = (r * COLS..((r + 1) * COLS).min(self.stories.len())).map(|i| {
            let s = &self.stories[i];
            let order = picks.iter().position(|&p| p == i);
            div()
                .id(ElementId::NamedInteger("archive-story".into(), i as u64))
                .relative()
                .w(px(TILE_W))
                .h(px(TILE_H))
                .cursor_pointer()
                .on_click(cx.listener(move |this, e: &gpui_kit::ClickEvent, _, cx| this.tap(i, e.position(), cx)))
                .child(photo(ElementId::NamedInteger("archive-photo".into(), i as u64), s.image, TILE_W, TILE_H))
                .when(order.is_some(), |d| d.child(div().absolute().inset_0().bg(gpui_kit::hsla(0., 0., 1., 0.25))))
                .when(s.video.is_some(), |d| d.child(div().absolute().top(px(8.)).right(px(8.)).child(icon("play", 16., gpui_kit::white()))))
                .child(
                    div()
                        .absolute()
                        .top(px(8.))
                        .left(px(8.))
                        .px_2()
                        .py(px(2.))
                        .rounded(radius::MD)
                        .bg(gpui_kit::hsla(0., 0., 0., 0.55))
                        .type_style(Type::Caption)
                        .text_color(gpui_kit::white())
                        .child(mock::long_date(s.at)),
                )
                .when(picking, |d| {
                    d.child(
                        div()
                            .absolute()
                            .bottom(px(8.))
                            .right(px(8.))
                            .size(px(22.))
                            .rounded(radius::FULL)
                            .border_2()
                            .border_color(gpui_kit::white())
                            .when(order.is_some(), |d| d.bg(t.accent_fill))
                            .flex()
                            .items_center()
                            .justify_center()
                            .type_style(Type::Caption)
                            .text_color(t.on_accent_fill)
                            .children(order.map(|o| (o + 1).to_string())),
                    )
                })
                .into_any_element()
        });
        div().pb(px(GAP)).flex().flex_row().gap(px(GAP)).children(tiles.collect::<Vec<_>>()).into_any_element()
    }
}

impl Render for Archive {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx).clone();
        let moving = self.appear.tick();
        motion::drive(window, moving);
        if self.closing && !moving && !self.closed {
            self.closed = true;
            crate::classic::shell::overlay_done(cx);
        }
        let a = self.appear.value().clamp(0., 1.);
        let picking = self.picks.is_some();
        let picks = self.picks.clone().unwrap_or_default();
        let grid_w = COLS as f32 * TILE_W + (COLS - 1) as f32 * GAP;
        let max_h = (ui::zoom::viewport(window).height - 96.).max(320.);

        let status = if !self.stories.is_empty() {
            None
        } else if let Some(e) = &self.error {
            Some(format!("Couldn't load your archive: {e}"))
        } else if self.loading {
            Some("Loading your archive…".to_owned())
        } else {
            Some("No archived stories yet".to_owned())
        };

        let button = |id: &'static str, label: &'static str, primary: bool| {
            Pressable::new(id)
                .radius(radius::LG)
                .fill(if primary { t.accent_fill } else { t.surface3 })
                .h(px(38.))
                .px_4()
                .flex()
                .items_center()
                .child(div().type_style(Type::BodyStrong).text_color(if primary { t.on_accent_fill } else { t.text }).child(label))
        };
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(div().flex_1().type_style(Type::Title2).text_color(t.text).child(if picking { "New highlight" } else { "Archive" }))
            .when(!picking, |d| {
                d.child(button("archive-new", "New highlight", false).on_click(cx.listener(|this, _, _, cx| {
                    this.picks = Some(Vec::new());
                    cx.notify();
                })))
            })
            .child(
                Pressable::new("archive-close")
                    .radius(radius::FULL)
                    .size(px(32.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
                    .child(icon("x", 20., t.text)),
            );
        let footer = picking.then(|| {
            let n = picks.len();
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(div().flex_1().h(px(38.)).px_3().rounded(radius::LG).border_1().border_color(t.border_subtle).bg(t.surface1).flex().items_center().type_style(Type::Body).child(Input::new(&self.title)))
                .child(div().type_style(Type::Callout).text_color(t.text_secondary).child(if n == 0 { "Pick stories".to_owned() } else { format!("{n} picked") }))
                .child(
                    button("archive-create", if self.saving { "Adding…" } else { "Add" }, true)
                        .when(n == 0, |d| d.opacity(0.5))
                        .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
                )
        });

        div()
            .id("archive")
            .absolute()
            .inset_0()
            .when(!self.closing, |d| d.occlude())
            .bg(gpui_kit::hsla(0., 0., 0., 0.6 * a))
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
            .child(
                div()
                    .id("archive-card")
                    .relative()
                    .top(px((1. - a) * 16.))
                    .opacity(a)
                    .w(px(grid_w + 48.))
                    .max_h(px(max_h))
                    .p_6()
                    .map(|d| crate::classic::widgets::dialog_card(d, radius::XL, t.surface2, &t))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(header)
                    .child(match status {
                        Some(s) => div().h(px(200.)).flex().items_center().justify_center().type_style(Type::Body).text_color(t.text_secondary).child(s).into_any_element(),
                        None => gpui_kit::uniform_list("archive-grid", self.stories.len().div_ceil(COLS), cx.processor(|this, range: std::ops::Range<usize>, _, cx| range.map(|r| this.row(r, cx)).collect::<Vec<_>>()))
                            .flex_1()
                            .min_h(px(TILE_H))
                            .into_any_element(),
                    })
                    .children(footer),
            )
    }
}
