//! Reels: one 9:16 reel at a time, playing with sound, sliding up / down on a spring between reels
//! (wheel, ↑ ↓, J K, or the arrows). Space or a click pauses, M mutes. Beside it: like, comments
//! (a side panel, like Instagram web), repost, share, save and a volume slider.

use std::{cell::Cell, collections::HashSet, rc::Rc, time::Instant};

use gpui_kit::{
    AppContext as _, Bounds, Context, ElementId, Entity, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Render, ScrollEvent, StatefulInteractiveElement, Styled, StyledImage as _, Task, Transformation, Window,
    base::input::{Input, InputEvent, InputState},
    div, prelude::FluentBuilder, radians,
};
use mock::Post;
use motion::{Animated, Spring};
use ui::{IconButton, Type, TypeExt, icon, px, radius, theme};

use crate::classic::{
    data::{CommentData, Data, user},
    widgets::{Sheet, SheetKind, like_state, photo, user_avatar},
};

/// Comments beside the reel.
struct CommentsPanel {
    post: Post,
    list: Option<Vec<CommentData>>,
    error: Option<String>,
    hearts: HashSet<usize>,
    input: Entity<InputState>,
    _sub: gpui_kit::Subscription,
    _load: Task<()>,
}

pub struct ReelsView {
    posts: Vec<Post>,
    index: usize,
    /// Animated position in `posts`; the column of reels slides to it.
    rail: Animated<f32>,
    loading: bool,
    tried: bool,
    /// Why the last load failed (offline, logged out…); cleared when a try starts.
    error: Option<String>,
    /// The reel whose video was started (so it starts once per reel).
    started: Option<u64>,
    wheel: f32,
    last_step: Instant,
    focus: FocusHandle,
    comments: Option<CommentsPanel>,
    sheet: Option<Entity<Sheet>>,
    /// Volume slider bounds (last layout) and whether it's being dragged.
    vol_bar: Rc<Cell<Option<Bounds<Pixels>>>>,
    vol_drag: bool,
    _load: Option<Task<()>>,
}

const GAP: f32 = 24.;

impl ReelsView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            posts: Vec::new(),
            index: 0,
            rail: Animated::new(0., Spring::SMOOTH),
            loading: false,
            tried: false,
            error: None,
            started: None,
            wheel: 0.,
            last_step: Instant::now(),
            focus: cx.focus_handle(),
            comments: None,
            sheet: None,
            vol_bar: Rc::default(),
            vol_drag: false,
            _load: None,
        }
    }

    fn load(&mut self, more: bool, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        self.tried = true;
        self.error = None;
        let data = cx.global::<Data>().0.clone();
        self._load = Some(cx.spawn(async move |this, cx| {
            let (posts, err) = cx.background_spawn(async move { net::health::track(|| data.reels(more)) }).await;
            this.update(cx, |v, cx| {
                crate::classic::data::refresh_users(cx);
                v.loading = false;
                v.error = err.filter(|_| posts.is_empty());
                // Reels without a video can't play here.
                let seen: HashSet<u64> = v.posts.iter().map(|p| p.id).collect();
                v.posts.extend(posts.into_iter().filter(|p| p.video.is_some() && !seen.contains(&p.id)));
                cx.notify();
            })
            .ok();
        }));
    }

    fn key(p: &Post) -> String {
        format!("reel-{}", p.id)
    }

    fn step(&mut self, dir: i32, cx: &mut Context<Self>) {
        let next = (self.index as i32 + dir).clamp(0, self.posts.len().saturating_sub(1) as i32) as usize;
        if next == self.index {
            return;
        }
        crate::classic::media::stop(cx);
        self.index = next;
        self.rail.animate_to(next as f32);
        self.started = None;
        self.last_step = Instant::now();
        // The panel follows the reel on screen.
        if self.comments.is_some() {
            self.comments = None;
        }
        if self.index + 3 >= self.posts.len() {
            self.load(true, cx);
        }
        cx.notify();
    }

    fn toggle_play(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.posts.get(self.index) {
            let key = Self::key(p);
            let playing = crate::classic::media::is_playing(cx, &key);
            crate::classic::media::set_paused(cx, &key, playing);
            cx.notify();
        }
    }

    fn on_key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        // Typing a comment: keys belong to the input.
        if self.comments.is_some() && !matches!(e.keystroke.key.as_str(), "escape") {
            return;
        }
        match e.keystroke.key.as_str() {
            "down" | "j" | "pagedown" => self.step(1, cx),
            "up" | "k" | "pageup" => self.step(-1, cx),
            "space" => self.toggle_play(cx),
            "m" => {
                if let Some(p) = self.posts.get(self.index) {
                    crate::classic::media::toggle_mute(cx, &Self::key(p));
                    cx.notify();
                }
            }
            "escape" if self.comments.is_some() => {
                self.comments = None;
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn on_wheel(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let dy = e.delta.pixel_delta(window.line_height()).y.as_f32();
        self.wheel += dy;
        // One reel per flick: wait for the gesture to settle between steps.
        if self.last_step.elapsed().as_millis() > 450 && self.wheel.abs() > 60. {
            self.step(if self.wheel < 0. { 1 } else { -1 }, cx);
            self.wheel = 0.;
        }
    }

    fn set_volume_at(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(b) = self.vol_bar.get() else { return };
        crate::classic::media::set_volume(cx, ((x - b.origin.x) / b.size.width).clamp(0., 1.));
        cx.notify();
    }

    fn open_comments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(post) = self.posts.get(self.index).cloned() else { return };
        if self.comments.as_ref().is_some_and(|c| c.post.id == post.id) {
            self.comments = None;
            return cx.notify();
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Add a comment…"));
        let sub = cx.subscribe_in(&input, window, |this, input, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                let text = input.read(cx).value().trim().to_string();
                if !text.is_empty() {
                    input.update(cx, |i, cx| i.set_value("", window, cx));
                    this.post_comment(text, cx);
                }
            }
        });
        let load = Self::comments_task(post.clone(), cx);
        self.comments = Some(CommentsPanel { post, list: None, error: None, hearts: HashSet::new(), input, _sub: sub, _load: load });
        cx.notify();
    }

    fn comments_task(p: Post, cx: &mut Context<Self>) -> Task<()> {
        let data = cx.global::<Data>().0.clone();
        cx.spawn(async move |this, cx| {
            let (list, err) = cx.background_spawn(async move { net::health::track(|| data.comments(&p)) }).await;
            this.update(cx, |v, cx| {
                crate::classic::data::refresh_users(cx);
                if let Some(c) = v.comments.as_mut() {
                    c.error = err.filter(|_| list.is_empty());
                    c.list = Some(list);
                }
                cx.notify();
            })
            .ok();
        })
    }

    fn post_comment(&mut self, text: String, cx: &mut Context<Self>) {
        let Some(c) = self.comments.as_mut() else { return };
        let mine = CommentData { key: String::new(), user: 0, text: text.clone(), at: mock::now(), likes: 0, replies: 0, gif: None };
        c.list.get_or_insert_with(Vec::new).push(mine.clone());
        let (data, post) = (cx.global::<Data>().0.clone(), c.post.clone());
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { data.add_comment(&post, &text, None) }).await;
            this.update(cx, |v, cx| {
                if let Some(list) = v.comments.as_mut().and_then(|c| c.list.as_mut())
                    && let Some(i) = list.iter().position(|x| x.at == mine.at && x.text == mine.text)
                {
                    match result {
                        Ok(real) => list[i] = real,
                        Err(e) => {
                            list.remove(i);
                            crate::classic::shell::toast(cx, "Couldn't post comment", e, 3);
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn heart_comment(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(c) = self.comments.as_mut() else { return };
        let Some(comment) = c.list.as_ref().and_then(|l| l.get(i)).cloned() else { return };
        let on = c.hearts.insert(i);
        if !on {
            c.hearts.remove(&i);
        }
        let (data, post) = (cx.global::<Data>().0.clone(), c.post.clone());
        cx.background_spawn(async move {
            if let Err(e) = data.set_comment_like(&post, &comment, on) {
                eprintln!("[action] comment like: {e}");
            }
        })
        .detach();
        cx.notify();
    }

    fn comments_panel(&self, h: f32, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let c = self.comments.as_ref()?;
        let t = theme(cx).clone();
        // Slides in from the right (smooth), like an overlay panel.
        let a = crate::classic::widgets::enter(ElementId::NamedInteger("reel-c-in".into(), c.post.id), Spring::SMOOTH, window, cx);
        let rows: Vec<gpui_kit::AnyElement> = match &c.list {
            None => vec![crate::classic::widgets::slow_skeleton("reel-c-skel", window, cx, |cx| {
                div().children((0..6).map(|_| comment_skeleton(cx))).into_any_element()
            })],
            Some(l) if l.is_empty() => vec![match c.error.clone() {
                Some(why) => ui::error_state(
                    why,
                    crate::classic::widgets::retry(cx, |this, cx| {
                        let Some(c) = this.comments.as_mut() else { return };
                        c.list = None;
                        c.error = None;
                        c._load = Self::comments_task(c.post.clone(), cx);
                        cx.notify();
                    }),
                    cx,
                ),
                None => ui::empty_state("message-circle", "No comments yet", "Start the conversation.", None, cx),
            }],
            Some(l) => l
                .iter()
                .enumerate()
                .map(|(i, cm)| {
                    let u = user(cx, cm.user).clone();
                    let hearted = c.hearts.contains(&i);
                    let likes = cm.likes + hearted as u64;
                    let meta = |s: String| div().type_style(Type::Caption).text_color(t.text_secondary).child(s);
                    div()
                        .px_4()
                        .py_2()
                        .flex()
                        .flex_row()
                        .gap_3()
                        .child(user_avatar(&u, 32., window, cx))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(div().flex().flex_row().gap_2().child(div().type_style(Type::BodyStrong).text_color(t.text).child(u.username.clone())).child(meta(mock::relative_time(cm.at))))
                                .child(div().type_style(Type::Body).text_color(t.text).child(crate::classic::widgets::selectable(ElementId::NamedInteger("reel-c-text".into(), i as u64), cm.text.clone(), 0, t.text, Type::Body, cx)))
                                .children(crate::classic::widgets::comment_gif(cm, cx))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap_3()
                                        .when(likes > 0, |d| d.child(meta(format!("{likes} {}", if likes == 1 { "like" } else { "likes" }))))
                                        .when(cm.replies > 0, |d| d.child(meta(format!("{} replies", cm.replies)))),
                                ),
                        )
                        .child(
                            div()
                                .id(ElementId::NamedInteger("reel-c-heart".into(), i as u64))
                                .pt_1()
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| this.heart_comment(i, cx)))
                                .child(icon(if hearted { "heart-fill" } else { "heart" }, 14., if hearted { t.heart } else { t.text_secondary })),
                        )
                        .into_any_element()
                })
                .collect(),
        };
        Some(
            div()
                .id("reel-comments-panel")
                .relative()
                .left(px((1. - a) * 24.))
                .opacity(a)
                .w(px(400.))
                .h(px(h.min(720.)))
                .flex_shrink_0()
                .rounded(radius::XL)
                .bg(t.surface2)
                .shadow(t.e2())
                .occlude()
                .flex()
                .flex_col()
                // Scrolling the comments doesn't move to the next reel.
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .h(px(56.))
                        .flex_shrink_0()
                        .relative()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().absolute().left(px(12.)).child(IconButton::new("reel-c-close", "x").side(22.).color(t.text).tooltip("Close").on_click(cx.listener(|this, _, _, cx| {
                            this.comments = None;
                            cx.notify();
                        }))))
                        .child(div().type_style(Type::Headline).text_color(t.text).child("Comments")),
                )
                .child(div().id("reel-c-list").flex_1().min_h_0().overflow_y_scroll().children(rows))
                .child(
                    div()
                        .p_3()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(user_avatar(&user(cx, 0).clone(), 32., window, cx))
                        .child(div().flex_1().h(px(40.)).px_4().rounded(radius::FULL).border_1().border_color(t.border_subtle).flex().items_center().type_style(Type::Body).child(Input::new(&c.input))),
                )
                .into_any_element(),
        )
    }
}

impl Render for ReelsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx).clone();
        if self.posts.is_empty() && !self.tried {
            self.load(false, cx);
        }
        if self.sheet.as_ref().is_some_and(|s| s.read(cx).is_closed()) {
            self.sheet = None;
        }
        let root = div()
            .id("reels")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .on_key_down(cx.listener(Self::on_key))
            .on_scroll(cx.listener(Self::on_wheel))
            .on_mouse_move(cx.listener(|this, e: &gpui_kit::MouseMoveEvent, _, cx| {
                if this.vol_drag && e.pressed_button == Some(MouseButton::Left) {
                    this.set_volume_at(e.position.x, cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.vol_drag = false));
        let Some(p) = self.posts.get(self.index).cloned() else {
            let h = ((window.viewport_size().height.as_f32() / ui::zoom::zoom()) - crate::classic::shell::TITLE_H - 32.).clamp(320., 1100.);
            let body = if self.loading || !self.tried {
                crate::classic::widgets::slow_skeleton("reels-skel", window, cx, |cx| {
                    div().flex().justify_center().child(ui::skeleton(cx).w(px(h * 9. / 16.)).h(px(h)).rounded(radius::LG)).into_any_element()
                })
            } else if let Some(why) = self.error.clone() {
                ui::error_state(why, crate::classic::widgets::retry(cx, |this, cx| this.load(false, cx)), cx)
            } else {
                ui::empty_state("clapperboard", "No reels to show", "", None, cx)
            };
            return root.child(body).into_any_element();
        };
        if self.comments.is_none() && !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
        let zoom = ui::zoom::zoom();
        let vp = window.viewport_size();
        let h = ((vp.height.as_f32() / zoom) - crate::classic::shell::TITLE_H - 32.).clamp(320., 1100.);
        let w = h * 9. / 16.;
        let key = Self::key(&p);
        // A new reel, or this one was stopped (you left Reels, or something else played): start it.
        if (self.started != Some(p.id) || !crate::classic::media::is_current(cx, &key))
            && let Some(url) = p.video.clone()
        {
            self.started = Some(p.id);
            crate::classic::media::toggle_video(cx, &key, &url, w, h, true);
        }
        let moving = self.rail.tick();
        let playing = crate::classic::media::is_playing(cx, &key);
        motion::drive(window, moving);
        // Video frames redraw this view (media::frame registers it); no per-vsync redraw needed.
        let muted = crate::classic::media::is_muted(cx, &key);
        let volume = if muted { 0. } else { crate::classic::media::volume(cx) };
        let (pos, dur) = crate::classic::media::progress(cx, &key).unwrap_or((0, 0));
        let frame = crate::classic::media::frame(window, cx, &key);
        let white = gpui_kit::white();
        let rail = self.rail.value();

        // The column: the current reel and its neighbours, sliding with `rail`.
        let mut column = div().relative().w(px(w)).h(px(h)).overflow_hidden().rounded(if ui::ink::theme::hosting() { gpui_kit::px(12.) } else { radius::MD });
        for i in self.index.saturating_sub(1)..(self.index + 2).min(self.posts.len()) {
            let q = self.posts[i].clone();
            let top = (i as f32 - rail) * (h + GAP);
            if top.abs() > h + GAP {
                continue;
            }
            let current = i == self.index;
            let u = user(cx, q.user).clone();
            let author = q.user;
            let mut card = div()
                .id(ElementId::NamedInteger("reel".into(), q.id))
                .absolute()
                .left_0()
                .top(px(top))
                .w(px(w))
                .h(px(h))
                .rounded(if ui::ink::theme::hosting() { gpui_kit::px(12.) } else { radius::MD })
                .overflow_hidden()
                .bg(gpui_kit::black())
                .on_mouse_down(gpui_kit::MouseButton::Right, {
                    let post = q.clone();
                    move |e, _, cx| crate::classic::ctxmenu::post_menu(cx, e.position, &post)
                });
            card = match frame.clone().filter(|_| current) {
                Some(img) => card.child(gpui_kit::img(gpui_kit::ImageSource::Render(img)).size_full().object_fit(gpui_kit::ObjectFit::Cover)),
                None => card.child(photo(ElementId::NamedInteger("reel-still".into(), q.id), q.image_seed, w, h)),
            };
            if current {
                card = card
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_play(cx)))
                    .when(!playing, |d| {
                        d.child(div().absolute().inset_0().flex().items_center().justify_center().child(div().size(px(64.)).rounded(radius::FULL).bg(gpui_kit::hsla(0., 0., 0., 0.4)).flex().items_center().justify_center().child(icon("play", 30., white))))
                    })
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .px_4()
                            .pb_4()
                            .pt_12()
                            .bg(gpui_kit::linear_gradient(180., gpui_kit::linear_color_stop(gpui_kit::hsla(0., 0., 0., 0.), 0.), gpui_kit::linear_color_stop(gpui_kit::hsla(0., 0., 0., 0.65), 1.)))
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .id("reel-author")
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .cursor_pointer()
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        crate::classic::shell::open_profile(cx, author);
                                    })
                                    .child(user_avatar(&u, 32., window, cx))
                                    .child(div().type_style(Type::BodyStrong).text_color(white).child(u.username.clone())),
                            )
                            .when(!q.caption.is_empty(), |d| d.child(div().type_style(Type::Callout).text_color(white).w_full().line_clamp(2).child(caption_preview(&q.caption))))
                            .child(div().h(px(2.)).w_full().rounded(radius::FULL).bg(gpui_kit::hsla(0., 0., 1., 0.25)).child(div().h_full().w(gpui_kit::relative(if dur > 0 { pos as f32 / dur as f32 } else { 0. })).rounded(radius::FULL).bg(white))),
                    );
            }
            column = column.child(card);
        }

        let (liked, likes) = like_state(cx, &p);
        let reposted = crate::classic::data::is_reposted(cx, p.id);
        let saved = crate::classic::data::is_saved(cx, p.id, false);
        let count = |n: u32| div().type_style(Type::Caption).text_color(t.text).child(mock::compact_count(n));
        let (pl, pr, ps, psv) = (p.clone(), p.clone(), p.clone(), p.clone());
        let vol_bar = self.vol_bar.clone();
        let actions = div()
            .flex()
            .flex_col()
            .items_center()
            .gap_4()
            .child(div().flex().flex_col().items_center().gap_1().child(IconButton::new("reel-like", if liked { "heart-fill" } else { "heart" }).side(28.).color(if liked { t.heart } else { t.text }).tooltip(if liked { "Unlike" } else { "Like" }).on_click(move |_, _, cx| crate::classic::data::set_liked(cx, &pl, !liked))).child(count(likes)))
            .child(div().flex().flex_col().items_center().gap_1().child(IconButton::new("reel-comments", "message-circle").side(28.).color(t.text).tooltip("Comment").on_click(cx.listener(|this, _, window, cx| this.open_comments(window, cx)))).child(count(p.comments)))
            .child(div().flex().flex_col().items_center().gap_1().child(IconButton::new("reel-repost", "repeat-2").side(28.).color(if reposted { t.accent } else { t.text }).tooltip("Repost").on_click(move |_, _, cx| crate::classic::data::set_reposted(cx, &pr, !reposted))).child(count(p.reposts + reposted as u32)))
            .child(div().flex().flex_col().items_center().gap_1().child(IconButton::new("reel-share", "send").side(28.).color(t.text).tooltip("Share").on_click(cx.listener(move |this, _, _, cx| {
                this.sheet = Some(cx.new(|cx| Sheet::new(SheetKind::Share(ps.clone()), cx)));
                cx.notify();
            }))).child(count(p.shares)))
            .child(IconButton::new("reel-save", if saved { "bookmark-fill" } else { "bookmark" }).side(28.).color(t.text).tooltip(if saved { "Remove from saved" } else { "Save" }).on_click(move |_, _, cx| crate::classic::widgets::toggle_saved(cx, &psv)))
            // Volume: the speaker mutes; the bar beneath sets the level (drag or click).
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(IconButton::new("reel-mute", if volume == 0. { "volume-x" } else { "volume-2" }).side(24.).color(t.text).tooltip(if volume == 0. { "Unmute" } else { "Mute" }).on_click(cx.listener(move |_, _, _, cx| {
                        crate::classic::media::toggle_mute(cx, &key);
                        cx.notify();
                    })))
                    .child(
                        div()
                            .id("reel-volume")
                            .w(px(56.))
                            .h(px(16.))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| {
                                this.vol_drag = true;
                                this.set_volume_at(e.position.x, cx);
                                cx.stop_propagation();
                            }))
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .h(px(4.))
                                    .rounded(radius::FULL)
                                    .bg(t.surface3)
                                    .child(div().absolute().left_0().top_0().h_full().w(gpui_kit::relative(volume)).rounded(radius::FULL).bg(t.text))
                                    .child(div().absolute().top(px(-4.)).left(gpui_kit::relative(volume)).ml(px(-6.)).size(px(12.)).rounded(radius::FULL).bg(t.text))
                                    .child(gpui_kit::canvas(move |b, _, _| vol_bar.set(Some(b)), |_, _, _, _| {}).absolute().inset_0()),
                            ),
                    ),
            );
        let arrow = |id: &'static str, up: bool| {
            div()
                .id(id)
                .size(px(44.))
                .rounded(radius::FULL)
                .bg(t.surface2)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(t.surface3))
                .child(icon("chevron-right", 22., t.text).with_transformation(Transformation::rotate(radians(if up { -std::f32::consts::FRAC_PI_2 } else { std::f32::consts::FRAC_PI_2 }))))
        };
        let panel = self.comments_panel(h, window, cx);
        root.child(
            div()
                .flex()
                .flex_row()
                .items_end()
                .gap_4()
                .child(column)
                .child(actions)
                .children(panel),
        )
        .child(
            div()
                .absolute()
                .right(px(24.))
                .top_0()
                .bottom_0()
                .flex()
                .flex_col()
                .justify_center()
                .gap_3()
                .child(arrow("reel-up", true).on_click(cx.listener(|this, _, _, cx| this.step(-1, cx))))
                .child(arrow("reel-down", false).on_click(cx.listener(|this, _, _, cx| this.step(1, cx)))),
        )
        .children(self.sheet.clone().map(|s| div().absolute().inset_0().child(s)))
        .into_any_element()
    }
}

/// Explore: a grid of posts and reels picked for you; "Load more" continues it.
pub struct ExploreView {
    posts: Vec<Post>,
    loading: bool,
    tried: bool,
    error: Option<String>,
    _load: Option<Task<()>>,
}

impl ExploreView {
    pub fn new() -> Self {
        Self { posts: Vec::new(), loading: false, tried: false, error: None, _load: None }
    }

    fn load(&mut self, more: bool, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        self.tried = true;
        self.error = None;
        let data = cx.global::<Data>().0.clone();
        self._load = Some(cx.spawn(async move |this, cx| {
            let (posts, err) = cx.background_spawn(async move { net::health::track(|| data.explore(more)) }).await;
            this.update(cx, |v, cx| {
                crate::classic::data::refresh_users(cx);
                v.loading = false;
                v.error = err.filter(|_| posts.is_empty() && v.posts.is_empty());
                let seen: std::collections::HashSet<u64> = v.posts.iter().map(|p| p.id).collect();
                v.posts.extend(posts.into_iter().filter(|p| !seen.contains(&p.id)));
                cx.notify();
            })
            .ok();
        }));
    }
}

impl Render for ExploreView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx).clone();
        if !self.tried {
            self.load(false, cx);
        }
        // Instagram's Explore: 4 columns of 3:4 tiles on wide windows (up to ~1480 px), 3 below.
        let avail = crate::classic::shell::content_w(window) - 80.;
        let (cols, tile_w, tile_h, grid_w) = crate::classic::profile::grid_dims(avail, if avail.clamp(300., 1480.) >= 1100. { 4 } else { 3 }, 1480.);
        let posts = self.posts.clone();
        div()
            .id("explore")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .child(div().w(px(grid_w)).pt(px(32.)).pb_4().type_style(Type::Title1).text_color(t.text).child("Explore"))
            .child(if posts.is_empty() {
                if self.loading {
                    crate::classic::widgets::slow_skeleton("explore-skel", window, cx, |cx| crate::classic::profile::grid_skeleton(cols, tile_w, tile_h, cx))
                } else if let Some(why) = self.error.clone() {
                    ui::error_state(why, crate::classic::widgets::retry(cx, |this, cx| this.load(false, cx)), cx)
                } else {
                    ui::empty_state("search", "Nothing to explore", "Check back in a bit.", None, cx)
                }
            } else {
                let grid = crate::classic::profile::post_grid_cols("explore", &posts, cols, tile_w, tile_h, window, cx);
                crate::classic::widgets::fade_in("explore-grid", div().flex().justify_center().child(grid), window, cx)
            })
            .when(!posts.is_empty(), |d| {
                d.child(
                    div()
                        .id("explore-more")
                        .my_8()
                        .px_4()
                        .py_2()
                        .rounded(radius::LG)
                        .bg(t.surface2)
                        .cursor_pointer()
                        .type_style(Type::CalloutStrong)
                        .text_color(t.text)
                        .on_click(cx.listener(|this, _, _, cx| this.load(true, cx)))
                        .child(if self.loading { "Loading…" } else { "Load more" }),
                )
            })
    }
}

/// A comment row at its real size: avatar and two text lines.
fn comment_skeleton(cx: &gpui_kit::App) -> gpui_kit::Div {
    div()
        .px_4()
        .py_2()
        .flex()
        .flex_row()
        .gap_3()
        .child(ui::skeleton(cx).size(px(32.)).rounded(radius::FULL))
        .child(div().flex().flex_col().gap(px(6.)).pt(px(4.)).child(ui::skeleton(cx).w(px(120.)).h(px(10.))).child(ui::skeleton(cx).w(px(190.)).h(px(10.))))
}

/// The caption under a playing reel: its first line only, short, with keycap emoji (1️⃣) as "1."
/// (they don't draw in plain text). The full caption is one click away on the post.
fn caption_preview(caption: &str) -> String {
    const MAX: usize = 90;
    let line = caption.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    let mut out = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{FE0F}' || c == '\u{20E3}' {
            continue;
        }
        out.push(c);
        // "1" + VS16 + keycap
        if c.is_ascii_digit() && matches!(chars.peek(), Some('\u{FE0F}' | '\u{20E3}')) {
            out.push('.');
        }
    }
    let more = line != caption.trim() || out.chars().count() > MAX;
    if out.chars().count() > MAX {
        out = out.chars().take(MAX).collect::<String>().trim_end().to_owned();
    }
    if more {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::caption_preview;

    #[test]
    fn preview_is_one_short_line() {
        assert_eq!(caption_preview("Short one"), "Short one");
        assert_eq!(caption_preview("The 6 models 👇\n\nComment BUILDER"), "The 6 models 👇…");
        assert_eq!(caption_preview("\n\n1\u{FE0F}\u{20E3} Video generation"), "1. Video generation");
        let long = "word ".repeat(40);
        let p = caption_preview(&long);
        assert!(p.ends_with('…') && p.chars().count() <= 91, "{p}");
    }
}
