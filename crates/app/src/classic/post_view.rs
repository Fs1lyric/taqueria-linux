//! A post opened on its own (comment icon, profile grid): photo left, caption + comments right,
//! actions and "Add a comment…" at the bottom, like Instagram web's post dialog.
//!
//! Like, save, follow and Post go through `data` (real requests in live mode, optimistic here).
//! Comment hearts, replies and deleting your own comments go through `data`. "View replies" loads a comment's replies on a worker.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use ui::px;
use gpui_kit::{
    AnyElement, AppContext as _, ClickEvent, Context, ElementId, Entity, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Render, StatefulInteractiveElement, Styled, Task, Transformation, Window,
    base::input::{Input, InputEvent, InputState},
    div, prelude::FluentBuilder, size,
};
use mock::Post;
use motion::{Animated, Spring};
use ui::{IconButton, Type, TypeExt, icon, radius, skeleton, theme};

use crate::classic::{
    data::{CommentData, Data, user},
    widgets::{Sheet, SheetKind, carousel, follow_toggle, hover_card, like_state, profile_link, spring_to, user_avatar, username},
};

const PANEL_W: f32 = 420.;

pub struct PostView {
    post: Post,
    /// Where it was opened from (a grid, the feed) and its place there.
    list: Arc<Vec<Post>>,
    index: usize,
    /// Its video was started on open (once, so a pause sticks).
    autoplayed: bool,
    comments: Option<Vec<CommentData>>,
    /// Why the comments came back empty (offline, logged out…).
    comments_err: Option<String>,
    /// Your comments from this dialog (optimistic until `add_comment` answers).
    mine: Vec<CommentData>,
    /// Comment rows you hearted (index into comments, then `mine`). Local only.
    hearts: HashSet<usize>,
    /// "Replying to @x": the comment row, its key and author, while the input answers a comment.
    reply_to: Option<(usize, String, String)>,
    /// Expanded reply threads by comment row; `None` while loading.
    replies: HashMap<usize, Option<Vec<CommentData>>>,
    /// Whether you follow the author, once their profile loads.
    follows_author: Option<bool>,
    input: Entity<InputState>,
    typing: bool,
    like_pop: Option<Animated<f32>>,
    /// Likes list or "…" menu over the dialog.
    sheet: Option<Entity<Sheet>>,
    focus: FocusHandle,
    /// Open progress 0 → 1; closing runs it back to 0.
    appear: Animated<f32>,
    closing: bool,
    _load: Task<()>,
    _profile: Task<()>,
    _fill: Option<Task<()>>,
    _sub: gpui_kit::Subscription,
}

impl PostView {
    pub fn new(post: Post, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Add a comment…"));
        let sub = cx.subscribe_in(&input, window, |this, input, ev: &InputEvent, window, cx| match ev {
            InputEvent::Change => {
                this.typing = !input.read(cx).value().trim().is_empty();
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.send_comment(window, cx),
            _ => {}
        });
        let load = Self::comments_task(post.clone(), cx);
        let profile = Self::follow_task(post.user, cx);
        let fill = Self::fill_task(&post, cx);
        let mut appear = Animated::fade(0.0, Spring::SNAPPY);
        appear.animate_to(1.0);
        Self {
            list: Arc::new(vec![post.clone()]),
            index: 0,
            post,
            autoplayed: false,
            comments: None,
            comments_err: None,
            mine: Vec::new(),
            hearts: HashSet::new(),
            replies: HashMap::new(),
            reply_to: None,
            follows_author: None,
            input,
            typing: false,
            like_pop: None,
            sheet: None,
            focus: cx.focus_handle(),
            appear,
            closing: false,
            _load: load,
            _profile: profile,
            _fill: fill,
            _sub: sub,
        }
    }

    /// Whether you follow `author` (drives the header's Follow button).
    fn follow_task(author: u64, cx: &mut Context<Self>) -> Task<()> {
        let data = cx.global::<Data>().0.clone();
        cx.spawn(async move |this, cx| {
            let follows = cx.background_spawn(async move { data.profile(author).map(|p| p.you_follow) }).await;
            this.update(cx, |v, cx| {
                v.follows_author = follows;
                cx.notify();
            })
            .ok();
        })
    }

    /// A thin grid tile (no date: reposts) loads the whole post, video and caption included.
    fn fill_task(post: &Post, cx: &mut Context<Self>) -> Option<Task<()>> {
        if post.posted_at != 0 {
            return None;
        }
        let data = cx.global::<Data>().0.clone();
        let (thin, id) = (post.clone(), post.id);
        Some(cx.spawn(async move |this, cx| {
            let Some(full) = cx.background_spawn(async move { data.full_post(&thin) }).await else { return };
            this.update(cx, |v, cx| {
                if v.post.id == id {
                    v.post = Post { id, ..full };
                    cx.notify();
                }
            })
            .ok();
        }))
    }

    /// The posts this was opened from, and where in them it is (Left / Right walk them).
    pub fn set_list(&mut self, list: Arc<Vec<Post>>, index: usize) {
        self.list = list;
        self.index = index;
    }

    /// Show the neighbour post in place: fresh comments, no stale per-post state.
    fn go(&mut self, dir: i32, cx: &mut Context<Self>) {
        let Some(next) = usize::try_from(self.index as i32 + dir).ok().and_then(|i| self.list.get(i).cloned().map(|p| (i, p))) else { return };
        crate::classic::media::stop_if(cx, &format!("post-{}", self.post.id));
        self.index = next.0;
        self.post = next.1;
        self.autoplayed = false;
        self.comments = None;
        self.comments_err = None;
        self.mine.clear();
        self.hearts.clear();
        self.reply_to = None;
        self.replies.clear();
        self.follows_author = None;
        self.like_pop = None;
        self._load = Self::comments_task(self.post.clone(), cx);
        self._profile = Self::follow_task(self.post.user, cx);
        self._fill = Self::fill_task(&self.post, cx);
        cx.notify();
    }

    /// A navigation key (the shell only sends these while no text box has focus). False: not mine.
    pub fn nav(&mut self, k: crate::classic::shell::NavKey, cx: &mut Context<Self>) -> bool {
        use crate::classic::shell::NavKey::*;
        if self.sheet.is_some() {
            return false;
        }
        match k {
            Left | Right => {
                let dir = if k == Left { -1 } else { 1 };
                // A carousel steps through its photos first, then the next post.
                if !crate::classic::widgets::step_slide(cx, &ElementId::NamedInteger("pv-img".into(), self.post.id), dir) {
                    self.go(dir, cx);
                }
            }
            Like => self.toggle_like(false, cx),
            Save => crate::classic::widgets::toggle_saved(cx, &self.post.clone()),
            _ => return false,
        }
        true
    }

    fn comments_task(p: Post, cx: &mut Context<Self>) -> Task<()> {
        let data = cx.global::<Data>().0.clone();
        cx.spawn(async move |this, cx| {
            let (comments, err) = cx.background_spawn(async move { net::health::track(|| data.comments(&p)) }).await;
            this.update(cx, |v, cx| {
                crate::classic::data::refresh_users(cx);
                v.comments_err = err.filter(|_| comments.is_empty());
                v.comments = Some(comments);
                cx.notify();
            })
            .ok();
        })
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        // Its video stops with it (closing by Esc, ×, the backdrop or a back button alike).
        crate::classic::media::stop_if(cx, &format!("post-{}", self.post.id));
        self.closing = true;
        self.appear.animate_to(0.0);
        cx.notify();
    }

    pub fn is_closed(&self) -> bool {
        self.closing && self.appear.is_settled()
    }

    fn toggle_like(&mut self, force_on: bool, cx: &mut Context<Self>) {
        let (liked, _) = like_state(cx, &self.post);
        if force_on && liked {
            return;
        }
        crate::classic::data::set_liked(cx, &self.post, !liked);
        let mut pop = Animated::new(if liked { 0.85 } else { 0.6 }, Spring::BOUNCY);
        pop.animate_to(1.0);
        self.like_pop = Some(pop);
        cx.notify();
    }

    fn open_sheet(&mut self, kind: SheetKind, window: &mut Window, cx: &mut Context<Self>) {
        self.sheet = Some(cx.new(|cx| Sheet::new(kind, cx)));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Post: show the comment at once, send it on a worker, take it back out if that fails.
    fn send_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        self.input.update(cx, |s, cx| s.set_value("", window, cx));
        self.typing = false;
        let mine = CommentData { key: String::new(), user: 0, text: text.clone(), at: mock::now(), likes: 0, replies: 0, gif: None };
        // A reply shows under its comment (thread opened); a comment at the end of the list.
        let reply = self.reply_to.take();
        match &reply {
            Some((row, ..)) => self.replies.entry(*row).or_insert_with(|| Some(Vec::new())).get_or_insert_with(Vec::new).push(mine.clone()),
            None => self.mine.push(mine.clone()),
        }
        let (data, post) = (cx.global::<Data>().0.clone(), self.post.clone());
        let parent = reply.as_ref().map(|(row, key, _)| (*row, key.clone()));
        cx.spawn(async move |this, cx| {
            let key = parent.as_ref().map(|(_, k)| k.clone());
            let result = cx.background_spawn(async move { data.add_comment(&post, &text, key.as_deref()) }).await;
            this.update(cx, |v, cx| {
                let list = match parent {
                    Some((row, _)) => v.replies.get_mut(&row).and_then(|r| r.as_mut()),
                    None => Some(&mut v.mine),
                };
                if let Some(list) = list
                    && let Some(i) = list.iter().position(|c| c.at == mine.at && c.text == mine.text)
                {
                    match result {
                        Ok(real) => list[i] = real,
                        Err(e) => {
                            eprintln!("[action] comment: {e}");
                            list.remove(i);
                            crate::classic::shell::toast(cx, "Couldn't post comment", "Try again in a moment.", 3);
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

    /// Heart a comment: shown at once, sent to Instagram, undone if that fails.
    fn toggle_heart(&mut self, i: usize, c: CommentData, cx: &mut Context<Self>) {
        let on = !self.hearts.contains(&i);
        if on {
            self.hearts.insert(i);
        } else {
            self.hearts.remove(&i);
        }
        let (data, post) = (cx.global::<Data>().0.clone(), self.post.clone());
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { data.set_comment_like(&post, &c, on) }).await;
            if let Err(e) = result {
                eprintln!("[action] comment like: {e}");
                this.update(cx, |v, cx| {
                    if on {
                        v.hearts.remove(&i);
                    } else {
                        v.hearts.insert(i);
                    }
                    crate::classic::shell::toast(cx, "Couldn't like comment", "Try again in a moment.", 3);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        cx.notify();
    }

    /// "Reply" under a comment: the input answers it, prefilled with "@author ".
    fn start_reply(&mut self, i: usize, c: &CommentData, window: &mut Window, cx: &mut Context<Self>) {
        let name = user(cx, c.user).username.to_string();
        self.reply_to = Some((i, c.key.clone(), name.clone()));
        self.input.update(cx, |s, cx| {
            s.set_value(format!("@{name} "), window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    /// Delete one of your comments (row `i`): gone at once, back with a toast if Instagram refuses.
    fn delete_comment(&mut self, i: usize, c: CommentData, cx: &mut Context<Self>) {
        let n = self.comments.as_ref().map_or(0, |l| l.len());
        let removed = if i < n { self.comments.as_mut().map(|l| l.remove(i)) } else { (i - n < self.mine.len()).then(|| self.mine.remove(i - n)) };
        let Some(removed) = removed else { return };
        // Row indices shifted: per-row UI state would land on the wrong comments.
        self.hearts.clear();
        self.replies.clear();
        let (data, post) = (cx.global::<Data>().0.clone(), self.post.clone());
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { data.delete_comment(&post, &c) }).await;
            if let Err(e) = result {
                eprintln!("[action] delete comment: {e}");
                this.update(cx, |v, cx| {
                    match v.comments.as_mut().filter(|_| i < n) {
                        Some(l) => l.insert(i.min(l.len()), removed),
                        None => v.mine.push(removed),
                    }
                    crate::classic::shell::toast(cx, "Couldn't delete comment", "Try again in a moment.", 3);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        cx.notify();
    }

    /// "View replies" / "Hide replies" on row `i`: collapse, or expand and load on a worker.
    fn toggle_replies(&mut self, i: usize, c: CommentData, cx: &mut Context<Self>) {
        if self.replies.remove(&i).is_some() {
            cx.notify();
            return;
        }
        self.replies.insert(i, None);
        let (data, post) = (cx.global::<Data>().0.clone(), self.post.clone());
        cx.spawn(async move |this, cx| {
            let rows = cx.background_spawn(async move { data.replies(&post, &c) }).await;
            this.update(cx, |v, cx| {
                crate::classic::data::refresh_users(cx);
                if rows.is_empty() {
                    v.replies.remove(&i);
                    crate::classic::shell::toast(cx, "Couldn't load replies", "Try again in a moment.", 3);
                } else if let Some(slot) = v.replies.get_mut(&i) {
                    *slot = Some(rows);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn reply_row(&self, i: usize, j: usize, c: &CommentData, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx).clone();
        let u = user(cx, c.user).clone();
        let meta = |s: String| div().type_style(Type::Caption).text_color(t.text_secondary).child(s);
        div()
            .pt_3()
            .flex()
            .flex_row()
            .gap_3()
            .child(profile_link(ElementId::NamedInteger("pv-r-avatar".into(), (i * 1000 + j) as u64), c.user, user_avatar(&u, 24., window, cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().type_style(Type::Body).text_color(t.text).child(crate::classic::widgets::selectable(ElementId::NamedInteger("pv-r-text".into(), (i * 1000 + j) as u64), format!("{} {}", u.username, c.text), u.username.len(), t.text, Type::Body, cx)))
                    .children(crate::classic::widgets::comment_gif(c, cx))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_3()
                            .child(meta(mock::relative_time(c.at)))
                            .when(c.likes > 0, |d| d.child(meta(format!("{} {}", grouped(c.likes), if c.likes == 1 { "like" } else { "likes" })))),
                    ),
            )
            .into_any_element()
    }

    fn comment_row(&self, i: usize, c: &CommentData, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx).clone();
        let u = user(cx, c.user).clone();
        let hearted = self.hearts.contains(&i);
        let likes = c.likes + hearted as u64;
        // Keyed by (row, hearted): hearting pops from a fresh spring; un-hearting starts at rest.
        let pop = spring_to(ElementId::NamedInteger("pv-c-pop".into(), (i * 2 + hearted as usize) as u64), if hearted { 0.6 } else { 1.0 }, 1.0, Spring::BOUNCY, false, window, cx);
        let meta = |s: String| div().type_style(Type::Caption).text_color(t.text_secondary).child(s);
        div()
            .px_4()
            .py_2()
            .flex()
            .flex_row()
            .gap_3()
            .child(hover_card(ElementId::NamedInteger("pv-c-card".into(), i as u64), c.user, profile_link(ElementId::NamedInteger("pv-c-avatar".into(), i as u64), c.user, user_avatar(&u, 32., window, cx))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().type_style(Type::Body).text_color(t.text).child(crate::classic::widgets::selectable(ElementId::NamedInteger("pv-c-text".into(), i as u64), format!("{} {}", u.username, c.text), u.username.len(), t.text, Type::Body, cx)))
                    .children(crate::classic::widgets::comment_gif(c, cx))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_3()
                            .child(meta(mock::relative_time(c.at)))
                            .when(likes > 0, |d| d.child(meta(format!("{} {}", grouped(likes), if likes == 1 { "like" } else { "likes" }))))
                            .child(meta("Reply".into()).font_weight(FontWeight::SEMIBOLD).id(ElementId::NamedInteger("pv-c-reply".into(), i as u64)).cursor_pointer().on_click({
                                let c = c.clone();
                                cx.listener(move |this, _, window, cx| this.start_reply(i, &c, window, cx))
                            }))
                            .when(c.user == 0 && !c.key.is_empty(), |d| {
                                let c = c.clone();
                                d.child(meta("Delete".into()).id(ElementId::NamedInteger("pv-c-del".into(), i as u64)).cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.delete_comment(i, c.clone(), cx))))
                            }),
                    )
                        .when(c.replies > 0 && !c.key.is_empty(), |d| {
                        let open = self.replies.get(&i);
                        let label = match open {
                            None => format!("View replies ({})", c.replies),
                            Some(None) => format!("View replies ({})", c.replies),
                            Some(Some(_)) => "Hide replies".to_owned(),
                        };
                        let rows: Vec<AnyElement> = match open {
                            Some(Some(list)) => list.iter().enumerate().map(|(j, r)| self.reply_row(i, j, r, window, cx)).collect(),
                            Some(None) => vec![crate::classic::widgets::slow_skeleton("pv-replies-skel", window, cx, |cx| {
                                div().mt_2().flex().flex_row().items_center().gap_2().child(skeleton(cx).size(px(24.)).rounded(radius::FULL)).child(skeleton(cx).w(px(160.)).h(px(10.))).into_any_element()
                            })],
                            None => Vec::new(),
                        };
                        let c = c.clone();
                        d.child(
                            div()
                                .id(ElementId::NamedInteger("pv-replies".into(), i as u64))
                                .mt_2()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_3()
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| this.toggle_replies(i, c.clone(), cx)))
                                .child(div().w(px(24.)).h(px(1.)).bg(t.text_tertiary))
                                .child(meta(label).font_weight(FontWeight::SEMIBOLD)),
                        )
                        .children(rows)
                    }),
            )
            .child(
                div()
                    .id(ElementId::NamedInteger("pv-c-heart".into(), i as u64))
                    .pt_1()
                    .cursor_pointer()
                    .on_click({
                        let c = c.clone();
                        cx.listener(move |this, _, _, cx| this.toggle_heart(i, c.clone(), cx))
                    })
                    .child(
                        icon(if hearted { "heart-fill" } else { "heart" }, 12., if hearted { t.heart } else { t.text_secondary })
                            .with_transformation(Transformation::scale(size(pop, pop))),
                    ),
            )
            .into_any_element()
    }
}

/// 3821 → "3,821", as Instagram prints like counts in the post dialog.
fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

impl Render for PostView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut moving = self.appear.tick();
        if let Some(pop) = &mut self.like_pop {
            moving |= pop.tick();
        }
        motion::drive(window, moving);
        if self.sheet.as_ref().is_some_and(|s| s.read(cx).is_closed()) {
            self.sheet = None;
        }
        let a = self.appear.value().clamp(0., 1.);
        let t = theme(cx).clone();
        let p = self.post.clone();
        let u = user(cx, p.user).clone();
        let own = p.user == 0;
        let (liked, likes) = like_state(cx, &p);
        let saved = crate::classic::data::is_saved(cx, p.id, false);
        let like_scale = self.like_pop.as_ref().map_or(1.0, |a| a.value());

        let vp = ui::zoom::viewport(window);
        // The new interface: the dialog keeps more room around it (it's a card, not a lightbox).
        let ink = ui::ink::theme::hosting();
        let h = (vp.height - if ink { 112. } else { 64. }).clamp(320., 900.);
        let media_w = (h * p.aspect.ratio().clamp(0.75, 1.91)).min((vp.width - if ink { 200. } else { 120. } - PANEL_W).max(240.));
        // Opened from a grid or a link: its video plays right away, like Instagram.
        // Not while closing: a video URL landing mid-close would start sound nothing stops (#9).
        if !self.autoplayed
            && !self.closing
            && p.slides.is_empty()
            && let Some(url) = p.video.clone()
        {
            self.autoplayed = true;
            crate::classic::media::toggle_video(cx, &format!("post-{}", p.id), &url, media_w, h, true);
        }

        let header = div()
            .h(px(60.))
            .flex_shrink_0()
            .px_4()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .border_b_1()
            .border_color(t.border_subtle)
            .child(profile_link("pv-avatar", p.user, user_avatar(&u, 32., window, cx)))
            .child(hover_card("pv-hover", p.user, profile_link("pv-user", p.user, username(&u, cx))))
            // Follow only for authors you didn't already follow when the dialog opened.
            .when(!own && self.follows_author == Some(false), |d| {
                d.child(div().type_style(Type::Body).text_color(t.text_secondary).child("•")).child(follow_toggle("pv-follow", p.user, false, true, false, cx))
            })
            .child(div().flex_1())
            .child(IconButton::new("pv-more", "ellipsis").side(22.).color(t.text).tooltip("More options").on_click({
                let post = p.clone();
                cx.listener(move |this, _, window, cx| this.open_sheet(SheetKind::Options(post.clone()), window, cx))
            }));

        let caption = (!p.caption.is_empty()).then(|| {
            div()
                .px_4()
                .pt_4()
                .pb_2()
                .flex()
                .flex_row()
                .gap_3()
                .child(profile_link("pv-cap-avatar", p.user, user_avatar(&u, 32., window, cx)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .when(ui::is_rtl(&p.caption), |d| d.text_right())
                        .child(crate::classic::widgets::selectable(ElementId::NamedInteger("post-caption".into(), p.id), format!("{} {}", u.username, p.caption), u.username.len(), t.text, Type::Body, cx))
                        .child(div().type_style(Type::Caption).text_color(t.text_secondary).child(mock::relative_time(p.posted_at))),
                )
        });

        let loaded = self.comments.clone();
        let n_loaded = loaded.as_ref().map_or(0, |l| l.len());
        let mine: Vec<AnyElement> = self.mine.clone().iter().enumerate().map(|(j, c)| self.comment_row(n_loaded + j, c, window, cx)).collect();
        let comments: AnyElement = match loaded {
            None => crate::classic::widgets::slow_skeleton("pv-skel", window, cx, |cx| {
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p_4()
                    .children((0..4).map(|i| {
                        div().flex().flex_row().gap_3().child(skeleton(cx).size(px(32.)).rounded(radius::FULL)).child(
                            div().flex().flex_col().gap_2().child(skeleton(cx).w(px(120. + 40. * i as f32)).h(px(12.))).child(skeleton(cx).w(px(80.)).h(px(10.))),
                        )
                    }))
                    .into_any_element()
            }),
            Some(list) if list.is_empty() && mine.is_empty() => match self.comments_err.clone() {
                Some(why) => ui::error_state(
                    why,
                    crate::classic::widgets::retry(cx, |this, cx| {
                        this.comments = None;
                        this.comments_err = None;
                        this._load = Self::comments_task(this.post.clone(), cx);
                        cx.notify();
                    }),
                    cx,
                ),
                None => ui::empty_state("message-circle", "No comments yet", "Start the conversation.", None, cx),
            },
            Some(list) => {
                let rows = div().flex().flex_col().children(list.iter().enumerate().map(|(i, c)| self.comment_row(i, c, window, cx)));
                crate::classic::widgets::fade_in("pv-comments", rows, window, cx)
            }
        };

        let action = |id: &'static str, glyph: &'static str, color| IconButton::new(id, glyph).side(24.).color(color);
        let footer = div()
            .flex_shrink_0()
            .border_t_1()
            .border_color(t.border_subtle)
            .child(
                div()
                    .px_3()
                    .pt_2()
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(
                        IconButton::new("pv-like", if liked { "heart-fill" } else { "heart" })
                            .side(24. * like_scale)
                            .color(if liked { t.heart } else { t.text })
                            .tooltip(if liked { "Unlike" } else { "Like" })
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_like(false, cx))),
                    )
                    .child(action("pv-comment", "message-circle", t.text).tooltip("Comment").on_click(cx.listener(|this, _, window, cx| this.input.update(cx, |s, cx| s.focus(window, cx)))))
                    .child({
                        let (post, on) = (self.post.clone(), crate::classic::data::is_reposted(cx, self.post.id));
                        action("pv-repost", "repeat-2", if on { t.accent } else { t.text }).tooltip("Repost").on_click(move |_, _, cx| crate::classic::data::set_reposted(cx, &post, !on))
                    })
                    .child({
                        let post = self.post.clone();
                        action("pv-share", "send", t.text).tooltip("Share").on_click(cx.listener(move |this, _, window, cx| this.open_sheet(SheetKind::Share(post.clone()), window, cx)))
                    })
                    .child(div().flex_1())
                    .child(action("pv-save", if saved { "bookmark-fill" } else { "bookmark" }, t.text).tooltip(if saved { "Remove from saved" } else { "Save" }).on_click({
                        let post = p.clone();
                        move |_, _, cx| crate::classic::widgets::toggle_saved(cx, &post)
                    })),
            )
            .child(
                div()
                    .px_4()
                    .pb_3()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .when(likes > 0, |d| {
                        let post = p.clone();
                        d.child(
                            div()
                                .id("pv-likes")
                                .cursor_pointer()
                                .type_style(Type::Body)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text)
                                .child(format!("{} {}", grouped(likes as u64), if likes == 1 { "like" } else { "likes" }))
                                .on_click(cx.listener(move |this, _, window, cx| this.open_sheet(SheetKind::Likers(post.clone()), window, cx))),
                        )
                    })
                    .child(div().type_style(Type::Caption).text_color(t.text_secondary).child(mock::long_date(p.posted_at))),
            )
            .child(
                div()
                    .h(px(52.))
                    .px_4()
                    .border_t_1()
                    .border_color(t.border_subtle)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(icon("smile", 24., t.text))
                    .child(div().flex_1().type_style(Type::Body).text_color(t.text).child(Input::new(&self.input)))
                    .child(
                        div()
                            .id("pv-post")
                            .type_style(Type::Body)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.accent)
                            .opacity(if self.typing { 1.0 } else { 0.3 })
                            .when(self.typing, |d| d.cursor_pointer().on_click(cx.listener(|this, _, window, cx| this.send_comment(window, cx))))
                            .child("Post"),
                    ),
            );

        let panel = div()
            .w(px(PANEL_W))
            .h(px(h))
            .flex()
            .flex_col()
            .bg(if ink { ui::ink::ink().overlay } else { t.bg_app })
            .child(header)
            .child(div().id("pv-scroll").flex_1().min_h_0().overflow_y_scroll().children(caption).child(comments).children(mine))
            .child(footer);

        div()
            .id("post-view")
            .absolute()
            .size_full()
            .occlude()
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &crate::classic::shell::Dismiss, _, cx| match this.sheet.clone() {
                Some(s) if !s.read(cx).is_closed() => s.update(cx, |s, cx| s.close(cx)),
                _ => cx.propagate(),
            }))
            .child(
                div()
                    .id("pv-scrim")
                    .absolute()
                    .inset_0()
                    .when(!ink, |d| d.bg(gpui_kit::hsla(0., 0., 0., 0.65 * a)))
                    .when(ink, |d| d.bg(ui::ink::ink().scrim).opacity(a.clamp(0., 1.)))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.close(cx))),
            )
            .child(if ink {
                // A round close button on the backdrop, in the new interface's style.
                div()
                    .id("pv-close")
                    .absolute()
                    .top(px(20.))
                    .right(px(24.))
                    .opacity(a.clamp(0., 1.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(ui::ink::IconButton::new("pv-close-btn", "x").size(40.).round().on_surface(ui::ink::ink().overlay).tooltip("Close").on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                    .into_any_element()
            } else {
                div()
                    .id("pv-close")
                    .absolute()
                    .top(px(16.))
                    .right(px(20.))
                    .p_2()
                    .cursor_pointer()
                    .opacity(a)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
                    .child(icon("x", 28., gpui_kit::white()))
                    .into_any_element()
            })
            .child(
                // GPUI has no element scale: the dialog rises 16 px and fades in on a spring instead.
                div().absolute().inset_0().flex().items_center().justify_center().child(
                    div()
                        .id("pv-dialog")
                        .relative()
                        .top(px((1. - a) * 16.))
                        .opacity(a)
                        .flex()
                        .flex_row()
                        .overflow_hidden()
                        .bg(gpui_kit::black())
                        .when(!ink, |d| d.rounded(radius::MD).shadow(t.e3()))
                        .when(ink, |d| d.rounded(px(16.)).border_1().border_color(ui::ink::ink().edge).shadow(ui::ink::shadow_lg()))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .id("pv-media")
                                .w(px(media_w))
                                .h(px(h))
                                .bg(gpui_kit::black())
                                .on_mouse_down(MouseButton::Right, {
                                    let post = p.clone();
                                    move |e, _, cx| crate::classic::ctxmenu::post_menu(cx, e.position, &post)
                                })
                                .on_click(cx.listener(|this, e: &ClickEvent, _, cx| {
                                    if e.click_count() == 2 {
                                        this.toggle_like(true, cx);
                                    }
                                }))
                                .child(carousel(ElementId::NamedInteger("pv-img".into(), p.id), &p, media_w, h)),
                        )
                        .child(panel),
                ),
            )
            .when_some(self.sheet.clone(), |d, s| d.child(s))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::grouped;

    #[test]
    fn like_counts_group_by_thousands() {
        assert_eq!(grouped(7), "7");
        assert_eq!(grouped(3821), "3,821");
        assert_eq!(grouped(1_234_567), "1,234,567");
    }
}
