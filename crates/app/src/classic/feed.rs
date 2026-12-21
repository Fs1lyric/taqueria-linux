//! Home feed (story tray + virtualized posts), plus the simple Notifications and Profile screens.

use std::{collections::{HashMap, HashSet}, time::Duration};

use ui::px;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, ClickEvent, Context, ElementId, Entity, EventEmitter, FocusHandle, FontFeatures,
    FontWeight, Hsla, InteractiveElement, IntoElement, ListAlignment, ListState, MouseButton, ParentElement, Pixels,
    Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Task, Transformation, Window, div, list,
    point, prelude::FluentBuilder, radians, size, svg,
};
use mock::{Post, Story};
use motion::{Animated, Spring};
use ui::{IconButton, Type, TypeExt, assets::icon_path, emoji_text, radius, skeleton, theme};

use crate::classic::{
    data::{Data, user},
    widgets::{Sheet, SheetKind, carousel, follow_toggle, hover_card, like_state, profile_link, user_avatar, username},
};

/// Feed sizes: classic's, or the new look's (DESIGN.md 3.2) while it hosts the feed.
fn column() -> f32 {
    if ui::ink::theme::hosting() { 520. } else { 470. }
}
/// Media sits inside a 1 px separator border.
fn media_w() -> f32 {
    // The new look has no frame round the media.
    if ui::ink::theme::hosting() { column() } else { column() - 2. }
}
fn max_image_h() -> f32 {
    column() * 4. / 3.
}
const RAIL_W: f32 = 319.;
/// Column and rail are one centered group this far apart.
const RAIL_GAP: f32 = 64.;
/// Content width at which the "Suggested for you" rail appears (group + 48 px gutters).
fn rail_min_w() -> f32 {
    column() + RAIL_GAP + RAIL_W + 96.
}
fn story_avatar() -> f32 {
    if ui::ink::theme::hosting() { 60. } else { 74. }
}
/// Ring outer size: gap + stroke per side (see `ui::story_ring`).
fn story_ring() -> f32 {
    story_avatar() + 2. * (3.5 + 3.2)
}
fn tray_pitch() -> f32 {
    if ui::ink::theme::hosting() { 76. } else { 104. }
}
fn tray_page() -> f32 {
    4. * tray_pitch()
}
/// Story avatars start this far below the top of the 124 px tray.
const TRAY_TOP: f32 = 8.;

/// The story tray, shared so other screens (DMs) can ring an avatar and open its story.
#[derive(Default)]
pub struct StoryTray(pub std::sync::Arc<Vec<Story>>);
impl gpui_kit::Global for StoryTray {}

/// `user`'s story in the tray: (tray, index), to open the viewer there.
/// `user`'s story in the tray is for close friends (rings green while unseen).
pub fn close_story(cx: &App, user: u64) -> bool {
    story_of(cx, user).is_some_and(|(tray, ix)| tray[ix].close)
}

pub fn story_of(cx: &App, user: u64) -> Option<(std::sync::Arc<Vec<Story>>, usize)> {
    let tray = cx.try_global::<StoryTray>()?.0.clone();
    let ix = tray.iter().position(|s| s.user == user)?;
    Some((tray, ix))
}

#[derive(Clone)]
pub struct OpenStory {
    pub stories: std::sync::Arc<Vec<Story>>,
    pub index: usize,
    /// Screen rect of the avatar the viewer zooms out of (and back into).
    pub origin: Bounds<Pixels>,
    /// Avatar rects index-aligned with `stories` (empty: the viewer guesses).
    pub origins: Vec<Bounds<Pixels>>,
    /// Frame of `stories[index]` to start on (a notification about one frame).
    pub segment: usize,
}

/// Gap kept above a post that J/K scrolled into place.
const POST_TOP: f32 = 8.;

/// A spring gliding the list so post item `ix` sits `POST_TOP` below the top edge. The distance is
/// re-measured every frame (rows measure as they appear); `applied` is what's been scrolled so far.
struct NavScroll {
    spring: Animated<f32>,
    applied: f32,
    ix: usize,
    dir: f32,
    t0: std::time::Instant,
}

/// Height of a post's media box (Instagram clamps it between 3:4 and 1.91:1).
fn media_h(p: &Post) -> f32 {
    let tallest = if ui::ink::theme::hosting() { 0.8 } else { 0.75 };
    (media_w() / p.aspect.ratio().clamp(tallest, 1.91)).min(max_image_h())
}

#[derive(Default)]
struct PostFx {
    like_pop: Option<Animated<f32>>,
    burst_scale: Option<Animated<f32>>,
    burst_fade: Option<Animated<f32>>,
    /// Heart rotation in degrees, ±30 (varies per double-click).
    burst_rot: f32,
    /// (previous count text, roll progress 0 → 1)
    roll: Option<(String, Animated<f32>)>,
    _burst_task: Option<Task<()>>,
}

impl PostFx {
    fn tick(&mut self) -> bool {
        let mut moving = false;
        for a in [&mut self.like_pop, &mut self.burst_scale, &mut self.burst_fade].into_iter().flatten() {
            moving |= a.tick();
        }
        if let Some((_, r)) = &mut self.roll {
            moving |= r.tick();
        }
        moving
    }
}

pub struct FeedView {
    posts: Vec<Post>,
    stories: std::sync::Arc<Vec<Story>>,
    /// The story tray has come back (posts can show before it does).
    stories_loaded: bool,
    loaded: bool,
    /// The rail is showing (set by `render`; items leave room for it).
    wide: bool,
    /// A refresh is in flight; the old posts stay until the new ones land.
    refreshing: Option<Task<()>>,
    refresh_p: Animated<f32>,
    refresh_t0: std::time::Instant,
    /// Smooth scroll back to the top: (spring, distance already applied).
    to_top: Option<(Animated<f32>, f32)>,
    /// Keyboard "current" post (index into `posts`): set by J/K and the action keys, dropped
    /// when the wheel moves the list (then it's whichever post is nearest the top).
    cur: Option<usize>,
    /// List position once `cur`'s scroll settled; a different one later means the wheel took over.
    cur_at: Option<gpui_kit::ListOffset>,
    /// J/K glide in flight.
    nav: Option<NavScroll>,
    top_btn: Animated<f32>,
    list: ListState,
    /// Rows the list has rendered (so measured) so far, for the scrollbar's estimate.
    measured: std::rc::Rc<std::cell::Cell<usize>>,
    fx: HashMap<u64, PostFx>,
    /// Posts whose caption "more" was clicked.
    expanded: HashSet<u64>,
    bursts: u32,
    tray: ScrollHandle,
    /// Tray avatar rects from the last prepaint, index-aligned with `stories`.
    tray_avatars: std::rc::Rc<std::cell::RefCell<Vec<Bounds<Pixels>>>>,
    /// Story tray scroll position while an arrow-button page animates (None when idle).
    tray_x: Option<Animated<f32>>,
    /// Instagram's "Suggested for you".
    suggested: Vec<crate::classic::data::Suggestion>,
    /// Skeleton → feed crossfade.
    appear: Animated<f32>,
    /// Next-page request in flight (one at a time).
    paging: Option<Task<()>>,
    /// `feed_more` came back empty: no footer row, no more requests.
    exhausted: bool,
    /// Likes list or "…" menu over the feed.
    sheet: Option<Entity<Sheet>>,
    /// Taken while a sheet is open so Esc reaches this view first.
    focus: FocusHandle,
    _load: Task<()>,
}

impl EventEmitter<OpenStory> for FeedView {}

impl FeedView {
    /// Zoom changed: every row's height did too.
    pub fn on_zoom(&mut self) {
        self.list.remeasure();
    }

    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let data = cx.global::<Data>().0.clone();
        // Posts, stories and suggestions load side by side and each shows as it lands, so the first
        // posts don't wait for every story reel (one request per person in live mode).
        let load = cx.spawn(async move |this, cx| {
            let posts = cx.background_spawn({
                let data = data.clone();
                async move { data.feed() }
            });
            let stories = cx.background_spawn({
                let data = data.clone();
                async move { data.stories() }
            });
            let suggested = cx.background_spawn({
                let data = data.clone();
                async move { data.suggested(5) }
            });
            // Last launch's first page from disk, until the real one lands.
            let cached = cx.background_spawn(async move { data.cached_feed() }).await;
            if !cached.is_empty() {
                this.update(cx, |v, cx| {
                    if v.loaded {
                        return;
                    }
                    crate::classic::data::refresh_users(cx);
                    v.list.reset(cached.len() + 2);
                    v.measured.set(0);
                    v.posts = cached;
                    v.loaded = true;
                    v.appear.animate_to(1.0);
                    cx.notify();
                })
                .ok();
            }
            let posts = posts.await;
            this.update(cx, |v, cx| {
                crate::classic::data::refresh_users(cx);
                // Tray, posts, then the loading row for the next page.
                v.list.reset(posts.len() + 2);
                v.measured.set(0);
                v.posts = posts;
                v.loaded = true;
                v.appear.animate_to(1.0);
                cx.notify();
            })
            .ok();
            let stories = stories.await;
            this.update(cx, |v, cx| {
                crate::classic::data::refresh_users(cx);
                v.stories = std::sync::Arc::new(stories);
                cx.set_global(StoryTray(v.stories.clone()));
                v.stories_loaded = true;
                // The tray row changes height (placeholder to tray, or to the thin gap when empty).
                if v.loaded {
                    v.list.splice(0..1, 1);
                }
                cx.notify();
            })
            .ok();
            let suggested = suggested.await;
            this.update(cx, |v, cx| {
                crate::classic::data::refresh_users(cx);
                v.suggested = suggested;
                cx.notify();
            })
            .ok();
        });
        Self {
            posts: Vec::new(),
            stories: Default::default(),
            stories_loaded: false,
            loaded: false,
            wide: false,
            refreshing: None,
            refresh_p: Animated::fade(0.0, Spring::SMOOTH),
            refresh_t0: std::time::Instant::now(),
            to_top: None,
            cur: None,
            cur_at: None,
            nav: None,
            top_btn: Animated::new(0.0, Spring::SNAPPY),
            list: ListState::new(0, ListAlignment::Top, px(800.)),
            measured: Default::default(),
            fx: HashMap::new(),
            expanded: HashSet::new(),
            bursts: 0,
            tray: ScrollHandle::new(),
            tray_avatars: Default::default(),
            tray_x: None,
            suggested: Vec::new(),
            appear: Animated::fade(0.0, Spring::QUICK),
            paging: None,
            exhausted: false,
            sheet: None,
            focus: cx.focus_handle(),
            _load: load,
        }
    }

    /// Glide to the first row in one continuous spring, however far down.
    pub fn scroll_top(&mut self, cx: &mut Context<Self>) {
        self.to_top = Some((Animated::new(0.0, Spring::SMOOTH), 0.0));
        self.nav = None;
        self.cur = None;
        cx.notify();
    }

    /// Post nearest the top edge (what J/K/L/S act on): the keyboard's pick, else the first post
    /// with more than its header still on screen.
    fn current(&self) -> Option<usize> {
        let n = self.posts.len();
        if n == 0 {
            return None;
        }
        if let Some(c) = self.cur {
            return Some(c.min(n - 1));
        }
        let vp = self.list.viewport_bounds();
        let ix = (1..=n).find(|&i| self.list.bounds_for_item(i).is_some_and(|b| (b.bottom() - vp.top()).as_f32() > 120. * ui::zoom::zoom()));
        Some(ix.unwrap_or_else(|| self.list.logical_scroll_top().item_ix.clamp(1, n)) - 1)
    }

    /// J / K: glide so the next / previous post's top sits just under the top edge. When the
    /// current post isn't lined up yet (never navigated, or scrolled into), the first press lines it up.
    fn step_post(&mut self, dir: i32, cx: &mut Context<Self>) {
        let Some(cur) = self.current() else { return };
        let vp = self.list.viewport_bounds();
        let off = self.list.bounds_for_item(cur + 1).map_or(0., |b| (b.top() - vp.top()).as_f32() - ui::px(POST_TOP).as_f32());
        let slack = 20. * ui::zoom::zoom();
        let to = if self.cur.is_none() && (dir > 0 && off > slack || dir < 0 && off < -slack) { cur } else { (cur as i32 + dir).clamp(0, self.posts.len() as i32 - 1) as usize };
        self.cur = Some(to);
        self.cur_at = None;
        self.to_top = None;
        self.nav = Some(NavScroll { spring: Animated::new(0.0, Spring::SMOOTH), applied: 0., ix: to + 1, dir: if to < cur || (to == cur && off < 0.) { -1. } else { 1. }, t0: std::time::Instant::now() });
        cx.notify();
    }

    /// A navigation key from the shell. False: not for the feed (it falls through).
    pub fn nav(&mut self, k: crate::classic::shell::NavKey, cx: &mut Context<Self>) -> bool {
        use crate::classic::shell::NavKey::*;
        if self.sheet.is_some() || !self.loaded {
            return false;
        }
        match k {
            Next => self.step_post(1, cx),
            Prev => self.step_post(-1, cx),
            Like | Save | Open | Mute | Play => {
                let Some(ix) = self.current() else { return false };
                let p = self.posts[ix].clone();
                let video = p.video.clone().filter(|_| p.slides.is_empty());
                let key = format!("post-{}", p.id);
                match (k, video) {
                    (Like, _) => self.toggle_like(ix, false, cx),
                    (Save, _) => crate::classic::widgets::toggle_saved(cx, &p),
                    (Open, _) => crate::classic::shell::open_post_in(cx, std::sync::Arc::new(self.posts.clone()), ix),
                    (Mute, Some(_)) => {
                        crate::classic::media::toggle_mute(cx, &key);
                    }
                    // Same as clicking the video: a pause sticks until it scrolls away.
                    (Play, Some(url)) => {
                        // Read before toggling: the player pauses asynchronously.
                        let was_playing = crate::classic::media::is_playing(cx, &key);
                        crate::classic::media::toggle_video(cx, &key, &url, media_w(), media_h(&p), true);
                        crate::classic::media::hold(cx, &key, was_playing);
                    }
                    _ => return false,
                }
                // Show which post that was, without moving the list.
                self.cur = Some(ix);
                self.cur_at = None;
                cx.refresh_windows();
            }
            _ => return false,
        }
        true
    }

    /// Re-fetch the feed (Home click, Ctrl+R, F5): the current posts stay up with a slim progress
    /// bar until the new ones are ready, then swap in at the top.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.scroll_top(cx);
        if self.refreshing.is_some() || !self.loaded {
            return;
        }
        self.refresh_t0 = std::time::Instant::now();
        let data = cx.global::<Data>().0.clone();
        self.refreshing = Some(cx.spawn(async move |this, cx| {
            let posts = cx.background_spawn({
                let data = data.clone();
                async move { data.feed() }
            });
            let stories = cx.background_spawn({
                let data = data.clone();
                async move { data.stories() }
            });
            let suggested = cx.background_spawn(async move { data.suggested(5) });
            let (posts, stories, suggested) = (posts.await, stories.await, suggested.await);
            this.update(cx, |v, cx| {
                crate::classic::data::refresh_users(cx);
                // An empty answer is a failed fetch: keep what's on screen.
                if !posts.is_empty() {
                    v.paging = None;
                    v.exhausted = false;
                    v.cur = None;
                    v.nav = None;
                    v.list.reset(posts.len() + 2);
                    v.measured.set(0);
                    v.posts = posts;
                    v.stories = std::sync::Arc::new(stories);
                    cx.set_global(StoryTray(v.stories.clone()));
                    v.suggested = suggested;
                    v.list.remeasure();
                }
                v.refreshing = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Fetch the next page on a worker and append it; an empty page ends paging.
    fn load_more(&mut self, cx: &mut Context<Self>) {
        if !self.loaded || self.exhausted || self.paging.is_some() {
            return;
        }
        let data = cx.global::<Data>().0.clone();
        self.paging = Some(cx.spawn(async move |this, cx| {
            let more = cx.background_spawn(async move { data.feed_more() }).await;
            this.update(cx, |v, cx| {
                crate::classic::data::refresh_users(cx);
                v.paging = None;
                let n = v.posts.len();
                let seen: HashSet<u64> = v.posts.iter().map(|p| p.id).collect();
                let more: Vec<Post> = more.into_iter().filter(|p| !seen.contains(&p.id)).collect();
                if more.is_empty() {
                    v.exhausted = true;
                    v.list.splice(n + 1..n + 2, 0);
                } else {
                    v.list.splice(n + 1..n + 1, more.len());
                    v.posts.extend(more);
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn open_sheet(&mut self, kind: SheetKind, window: &mut Window, cx: &mut Context<Self>) {
        self.sheet = Some(cx.new(|cx| Sheet::new(kind, cx)));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn toggle_like(&mut self, ix: usize, force_on: bool, cx: &mut Context<Self>) {
        let p = self.posts[ix].clone();
        let (liked, likes) = like_state(cx, &p);
        if force_on && liked {
            return;
        }
        crate::classic::data::set_liked(cx, &p, !liked);
        let before = mock::compact_count(likes);
        let after = if liked { likes.saturating_sub(1) } else { likes + 1 };
        let fx = self.fx.entry(p.id).or_default();
        let mut pop = Animated::new(if liked { 0.85 } else { 0.6 }, Spring::BOUNCY);
        pop.animate_to(1.0);
        fx.like_pop = Some(pop);
        if mock::compact_count(after) != before {
            let mut roll = Animated::new(0.0, Spring::SNAPPY);
            roll.animate_to(1.0);
            fx.roll = Some((before, roll));
        }
        cx.notify();
    }

    fn burst(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.toggle_like(ix, true, cx);
        let id = self.posts[ix].id;
        self.bursts += 1;
        let fx = self.fx.entry(id).or_default();
        // Golden-ratio hop through −30°…30° so consecutive bursts tilt differently.
        fx.burst_rot = ((self.bursts as f32 * 0.618_034).fract() - 0.5) * 60.;
        let mut scale = Animated::new(0.0, Spring::JELLY);
        scale.animate_to(1.0);
        fx.burst_scale = Some(scale);
        fx.burst_fade = Some(Animated::fade(1.0, Spring::SMOOTH));
        fx._burst_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(520)).await;
            this.update(cx, |v, cx| {
                // Shrink out while fading, rather than only fading.
                if let Some(f) = v.fx.get_mut(&id) {
                    f.burst_fade.as_mut().map(|a| a.animate_to(0.0));
                    f.burst_scale.as_mut().map(|a| a.animate_to_with(0.0, Spring::SNAPPY));
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Arrow buttons page the tray; wheel scrolling still works as before.
    fn page_tray(&mut self, dir: f32, cx: &mut Context<Self>) {
        let max = self.tray.max_offset().x.as_f32();
        let now = -self.tray.offset().x.as_f32();
        // Repeated clicks page from where the last click was headed, not from mid-flight.
        let from = self.tray_x.as_ref().map_or(now, |a| a.target());
        let mut a = Animated::new(now, Spring::SMOOTH);
        a.animate_to((from + dir * tray_page()).clamp(0., max));
        self.tray_x = Some(a);
        cx.notify();
    }

    fn render_item(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // The list measures rows top-down as they're drawn: everything up to here has a height.
        if ix + 1 > self.measured.get() {
            self.measured.set(ix + 1);
        }
        // List items size to content; center the column explicitly.
        let item = match ix {
            // Stories still loading: skeleton bubbles at the tray's size, so posts don't jump later.
            0 if !self.stories_loaded => tray_skeleton(cx).into_any_element(),
            // No stories right now: Instagram shows no tray, not an empty row.
            0 if self.stories.is_empty() => return div().h(px(24.)).into_any_element(),
            0 => self.story_tray(window, cx).into_any_element(),
            _ if ix > self.posts.len() => {
                self.load_more(cx);
                feed_skeleton_row(cx).into_any_element()
            }
            _ => {
                // Ask for the next page a few posts before the end.
                if ix + 3 > self.posts.len() {
                    self.load_more(cx);
                }
                self.post(ix - 1, window, cx)
            }
        };
        // 502 = the tray's width; posts center inside it, so the column and tray stay aligned.
        div()
            .w_full()
            .flex()
            .flex_row()
            .justify_center()
            .child(div().w(px(column() + 32.)).flex_shrink_0().flex().justify_center().child(item))
            .when(self.wide, |d| d.child(div().w(px(RAIL_GAP + RAIL_W)).flex_shrink_0()))
            .into_any_element()
    }

    fn story_tray(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx).clone();
        let stories = self.stories.clone();
        let avatars = self.tray_avatars.clone();
        let x = -self.tray.offset().x.as_f32();
        let max = self.tray.max_offset().x.as_f32();
        // Arrows fade in/out as the tray reaches either end, instead of popping.
        let prev_p = crate::classic::widgets::spring_to("tray-prev-p", 0., if x > 1. { 1. } else { 0. }, Spring::SNAPPY, true, window, cx);
        let next_p = crate::classic::widgets::spring_to("tray-next-p", 1., if x < max - 1. { 1. } else { 0. }, Spring::SNAPPY, true, window, cx);
        let arrow = |id: &'static str, glyph: &'static str, dir: f32, opacity: f32, cx: &mut Context<Self>| {
            div()
                .id(id)
                .opacity(opacity)
                .absolute()
                .top(px(TRAY_TOP + story_ring() / 2. - 13.))
                .when(dir < 0., |d| d.left(px(10.)))
                .when(dir > 0., |d| d.right(px(10.)))
                .size(px(26.))
                .rounded(radius::FULL)
                .bg(gpui_kit::hsla(0., 0., 0.98, 0.92))
                .shadow(t.e1())
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| this.page_tray(dir, cx)))
                .child(ui::icon(glyph, 16., gpui_kit::hsla(0., 0., 0.1, 1.)))
        };
        div()
            .w(px(column() + 32.))
            .mt_4()
            .mb_2()
            .relative()
            .child(
                div()
                    // Each child is a tray_pitch()-wide cell; keep the avatar rect inside it.
                    .on_children_prepainted(move |cells, _, _| {
                        let inset = (story_ring() - story_avatar()) / 2.;
                        *avatars.borrow_mut() = cells
                            .iter()
                            .map(|b| Bounds::new(point(b.origin.x + (b.size.width - px(story_avatar())) / 2., b.origin.y + px(TRAY_TOP + inset)), size(px(story_avatar()), px(story_avatar()))))
                            .collect();
                    })
                    .id("stories")
                    .track_scroll(&self.tray)
                    .h(px(124.))
                    .flex()
                    .flex_row()
                    .overflow_x_scroll().restrict_scroll_to_axis()
                    .children(stories.iter().enumerate().map(|(i, s)| StoryBubble { index: i, story: s.clone(), view: cx.entity() })),
            )
            .when(prev_p > 0.01, |d| d.child(arrow("tray-prev", "chevron-left", -1., prev_p, cx)))
            .when(next_p > 0.01, |d| d.child(arrow("tray-next", "chevron-right", 1., next_p, cx)))
    }

    fn post(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx).clone();
        let p = self.posts[ix].clone();
        let u = user(cx, p.user).clone();
        let (liked, like_count) = like_state(cx, &p);
        let saved = crate::classic::data::is_saved(cx, p.id, false);
        let fx = self.fx.get(&p.id);
        let like_scale = fx.and_then(|f| f.like_pop.as_ref()).map_or(1.0, |a| a.value());
        let burst = fx.and_then(|f| Some((f.burst_scale.as_ref()?.value(), f.burst_fade.as_ref()?.value(), f.burst_rot)));
        let roll = fx.and_then(|f| f.roll.as_ref()).map(|(old, a)| (old.clone(), a.value()));
        // Instagram clamps media between 3:4 and 1.91:1.
        let img_h = media_h(&p);
        let cur_p = crate::classic::widgets::spring_to(ElementId::NamedInteger("post-cur".into(), p.id), 0., if self.cur == Some(ix) { 1. } else { 0. }, Spring::SNAPPY, true, window, cx);
        let unseen_story = self.stories.iter().any(|s| s.user == u.id && !crate::classic::data::story_seen(cx, s.user, s.seen));
        let (reposts, shares) = (p.reposts, p.shares);

        let ink = ui::ink::theme::hosting();
        let image = div()
            .id(ElementId::NamedInteger("post-img".into(), p.id))
            .relative()
            .when(!ink, |d| d.rounded(radius::SM).border_1().border_color(t.border))
            // Dots sit in the action row, 23 px below the media (centre of the 46 px row).
            .child(carousel(ElementId::NamedInteger("post".into(), p.id), &p, media_w(), img_h).radius(if ink { gpui_kit::px(12.) } else { px(5.) }).autoplay())
            .on_mouse_down(gpui_kit::MouseButton::Right, {
                let post = p.clone();
                move |e, _, cx| crate::classic::ctxmenu::post_menu(cx, e.position, &post)
            })
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                if e.click_count() == 2 {
                    this.burst(ix, cx);
                }
            }))
            .when_some(burst, |d, (s, o, rot)| {
                // Orange heart with pink and lavender alpha-ramp masks on top: a 3-stop gradient heart.
                let layer = |name: &'static str, c: Hsla| {
                    svg()
                        .path(icon_path(name))
                        .absolute()
                        .size(px(128.))
                        .text_color(c)
                        .with_transformation(Transformation::scale(size(s.max(0.0), s.max(0.0))).with_rotation(radians(rot.to_radians())))
                };
                d.child(
                    div().absolute().inset_0().flex().items_center().justify_center().opacity(o).child(
                        div()
                            .relative()
                            .size(px(128.))
                            .child(layer("heart-fill", t.ring_story[1]))
                            .child(layer("heart-fade-mid", t.ring_story[2]))
                            .child(layer("heart-fade-end", t.ring_story[3])),
                    ),
                )
            });

        let likes = mock::compact_count(like_count);
        let action = |name: &'static str| IconButton::new(ElementId::NamedInteger(name.into(), p.id), name).side(24.).color(t.text);
        let semi = |ty: Type, c: Hsla| div().type_style(ty).font_weight(FontWeight::SEMIBOLD).text_color(c);
        let count = |n: u32| (n > 0).then(|| semi(Type::Body, t.text).mr_2().child(mock::compact_count(n)));
        let avatar = user_avatar(&u, 32., window, cx);
        let avatar = if unseen_story { ui::story_ring_close(avatar, 32., false, close_story(cx, u.id), t.bg_app, cx) } else { avatar };
        let clip = (!self.expanded.contains(&p.id)).then(|| clip_caption(&p.caption)).flatten();
        const MORE: &str = "… more";
        let caption = match clip {
            Some(c) => format!("{}  {c}{MORE}", u.username),
            None => format!("{}  {}", u.username, p.caption),
        };
        let caption_text = emoji_text(&caption).bold_prefix(u.username.len()).mentions(t.text, |name, _, cx| crate::classic::shell::open_username(cx, name));
        let caption_text = if clip.is_some() { caption_text.color_range(caption.len() - MORE.len()..caption.len(), t.text_secondary) } else { caption_text };

        div()
            .w(px(column()))
            .mx_auto()
            .relative()
            .pb(px(20.))
            .flex()
            .flex_col()
            // The keyboard's current post: a slim accent tick beside its header, fading in and out.
            .when(cur_p > 0.01, |d| d.child(div().absolute().left(px(-14.)).top(px(2.)).w(px(3.)).h(px(40.)).rounded(radius::FULL).bg(t.accent).opacity(cur_p)))
            .child(
                div()
                    .h(px(44.))
                    .mb_2()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(profile_link(ElementId::NamedInteger("post-avatar".into(), p.id), u.id, avatar))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(hover_card(
                                ElementId::NamedInteger("post-hover".into(), p.id),
                                u.id,
                                profile_link(ElementId::NamedInteger("post-user".into(), p.id), u.id, username(&u, cx)),
                            ))
                            .child(div().type_style(Type::Body).text_color(t.text_secondary).child("•"))
                            .child(div().type_style(Type::Body).text_color(t.text_secondary).child(mock::relative_time(p.posted_at))),
                    )
                    .child(div().flex_1())
                    .child(div().mr(px(-8.)).child(action("ellipsis").tooltip("More options").on_click({
                        let post = p.clone();
                        cx.listener(move |this, _, window, cx| this.open_sheet(SheetKind::Options(post.clone()), window, cx))
                    }))),
            )
            .child(image)
            .child(
                div()
                    .h(px(46.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .ml(px(-8.))
                    .mr(px(-8.))
                    .child(
                        IconButton::new(ElementId::NamedInteger("like".into(), p.id), if liked { "heart-fill" } else { "heart" })
                            .side(24. * like_scale)
                            .color(if liked { t.heart } else { t.text })
                            .tooltip(if liked { "Unlike" } else { "Like" })
                            .on_click(cx.listener(move |this, _, _, cx| this.toggle_like(ix, false, cx))),
                    )
                    // Counts sit beside their icons, as on Instagram web; the like count opens "Likes".
                    .when(like_count > 0, |d| {
                        let post = p.clone();
                        d.child(
                            div()
                                .id(ElementId::NamedInteger("likes".into(), p.id))
                                .cursor_pointer()
                                .child(semi(Type::Body, t.text).mr_2().child(rolling_number(&likes, roll)))
                                .on_click(cx.listener(move |this, _, window, cx| this.open_sheet(SheetKind::Likers(post.clone()), window, cx))),
                        )
                    })
                    .child(action("message-circle").tooltip("Comment").on_click(cx.listener(move |this, _, _, cx| crate::classic::shell::open_post_in(cx, std::sync::Arc::new(this.posts.clone()), ix))))
                    .children(count(p.comments))
                    .child({
                        let (post, on) = (p.clone(), crate::classic::data::is_reposted(cx, p.id));
                        action("repeat-2").tooltip("Repost").color(if on { t.accent } else { t.text }).on_click(move |_, _, cx| crate::classic::data::set_reposted(cx, &post, !on))
                    })
                    .children(count(reposts))
                    .child({
                        let post = p.clone();
                        action("send").tooltip("Share").on_click(cx.listener(move |this, _, window, cx| this.open_sheet(SheetKind::Share(post.clone()), window, cx)))
                    })
                    .children(count(shares))
                    .child(div().flex_1())
                    .child(
                        IconButton::new(ElementId::NamedInteger("bookmark".into(), p.id), if saved { "bookmark-fill" } else { "bookmark" }).side(24.).color(t.text).tooltip(if saved { "Remove from saved" } else { "Save" }).on_click({
                            let post = p.clone();
                            move |_, _, cx| crate::classic::widgets::toggle_saved(cx, &post)
                        }),
                    ),
            )
            .child(
                div()
                    .id(ElementId::NamedInteger("caption".into(), p.id))
                    .type_style(Type::Body)
                    .text_color(t.text)
                    .when(clip.is_some(), |d| {
                        let id = p.id;
                        d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                            this.expanded.insert(id);
                            cx.notify();
                        }))
                    })
                    // Full captions are selectable; a clipped one is a click target ("more").
                    .child(if clip.is_some() { caption_text.into_any_element() } else { crate::classic::widgets::selectable(ElementId::NamedInteger("caption-text".into(), p.id), caption.clone(), u.username.len(), t.text, Type::Body, cx) }),
            )
            .when(p.id % 5 == 2, |d| d.child(semi(Type::Caption, t.text_secondary).mt_1().child("See translation")))
            .into_any_element()
    }

    pub fn open_story(&mut self, index: usize, origin: Bounds<Pixels>, cx: &mut Context<Self>) {
        let origins = self.tray_avatars.borrow().clone();
        let origins = if origins.len() == self.stories.len() { origins } else { Vec::new() };
        let origin = origins.get(index).copied().unwrap_or(origin);
        cx.emit(OpenStory { segment: 0, stories: self.stories.clone(), index, origin, origins });
    }
}

/// Instagram's feed caption cut: first newline, or 120 chars backed off to a word boundary.
/// None when the whole caption fits.
fn clip_caption(s: &str) -> Option<&str> {
    let mut end = s.find('\n').unwrap_or(s.len());
    if let Some((b, _)) = s[..end].char_indices().nth(120) {
        end = s[..b].rfind(' ').unwrap_or(b);
    }
    (end < s.len()).then(|| s[..end].trim_end())
}

#[test]
fn clip_caption_cuts() {
    assert_eq!(clip_caption("short"), None);
    assert_eq!(clip_caption("line one\nline two"), Some("line one"));
    let long = "word ".repeat(40);
    let c = clip_caption(&long).unwrap();
    assert!(c.len() <= 120 && c.ends_with("word"));
}

/// rolling digits: changed characters leave upward, new ones rise from +12 px.
fn rolling_number(text: &str, roll: Option<(String, f32)>) -> impl IntoElement {
    let tnum = FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]));
    let Some((old, p)) = roll.filter(|(_, p)| *p < 0.999) else {
        return div().font_features(tnum).child(SharedString::from(text.to_string()));
    };
    let new: Vec<char> = text.chars().collect();
    let old: Vec<char> = old.chars().collect();
    // Right-align digit positions so units line up.
    let n = new.len().max(old.len());
    let at = |v: &Vec<char>, i: usize| (i + v.len()).checked_sub(n).and_then(|j| v.get(j)).copied();
    div().font_features(tnum).flex().flex_row().children((0..n).map(|i| {
        let (o, c) = (at(&old, i), at(&new, i));
        if o == c {
            return div().children(c.map(|c| c.to_string()));
        }
        div()
            .relative()
            .overflow_hidden()
            .child(div().invisible().child(c.or(o).unwrap_or(' ').to_string()))
            .children(o.map(|o| div().absolute().left_0().top(px(-12. * p)).opacity(1. - p).child(o.to_string())))
            .children(c.map(|c| div().absolute().left_0().top(px(12. * (1. - p))).opacity(p).child(c.to_string())))
    }))
}

/// Story avatar with ring; presses to 0.95 like Instagram (no hover lift).
#[derive(IntoElement)]
struct StoryBubble {
    index: usize,
    story: Story,
    view: Entity<FeedView>,
}

/// Mouse handler that springs the bubble's press scale to `to`.
fn press_to<E>(state: Entity<Animated<f32>>, to: f32) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    move |_, _, cx| {
        state.update(cx, |a, cx| {
            a.animate_to(to);
            cx.notify();
        })
    }
}

impl gpui_kit::RenderOnce for StoryBubble {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx).clone();
        let id = ElementId::NamedInteger("story".into(), self.index as u64);
        let press = window.use_keyed_state(id.clone(), cx, |_, _| Animated::new(1.0f32, Spring::PRESS));
        let (moving, s) = press.update(cx, |a, _| (a.tick(), a.value()));
        motion::drive(window, moving);
        let u = user(cx, self.story.user).clone();
        // Image stays keyed at 74 px; only the element shrinks, so pressing never regenerates it.
        let avatar = user_avatar(&u, story_avatar(), window, cx).size(px(story_avatar() * s));
        let (index, view) = (self.index, self.view.clone());
        let seen = crate::classic::data::story_seen(cx, self.story.user, self.story.seen);
        div()
            .id(id)
            .w(px(tray_pitch()))
            .pt(px(TRAY_TOP))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, press_to(press.clone(), 0.95))
            .on_mouse_up(MouseButton::Left, press_to(press.clone(), 1.))
            .on_mouse_up_out(MouseButton::Left, press_to(press, 1.))
            .on_click(move |e, _, cx| {
                let pos = e.position();
                let r = story_avatar() / 2.;
                let origin = Bounds::new(point(pos.x - px(r), pos.y - px(r)), size(px(story_avatar()), px(story_avatar())));
                view.update(cx, |v, cx| v.open_story(index, origin, cx));
            })
            .child(div().size(px(story_ring())).flex().items_center().justify_center().child(ui::story_ring_close(avatar, story_avatar() * s, seen, self.story.close, t.bg_app, cx)))
            .child(
                div()
                    .max_w(px(66.))
                    .type_style(Type::Caption)
                    .font_weight(FontWeight::NORMAL)
                    .text_color(if seen { t.text_secondary } else { t.text })
                    .truncate()
                    .child(u.username.clone()),
            )
    }
}

impl Render for FeedView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::classic::media::run_autoplay(cx);
        let mut moving = false;
        self.fx.retain(|_, f| {
            let m = f.tick();
            moving |= m;
            m || f._burst_task.is_some() && f.burst_fade.as_ref().is_some_and(|a| a.value() > 0.0)
        });
        if let Some(a) = &mut self.tray_x {
            let still = a.tick();
            self.tray.set_offset(point(px(-a.value()), px(0.)));
            moving |= still;
            if !still {
                self.tray_x = None;
            }
        }
        moving |= self.appear.tick();
        if let Some((s, applied)) = &mut self.to_top {
            let vp = self.list.viewport_bounds();
            // Item 0 not laid out yet (far down): keep the target two screens ahead so the glide
            // runs at speed, then it decelerates onto the exact distance once item 0 is in reach.
            let dist = match self.list.bounds_for_item(0) {
                Some(b) => (vp.top() - b.top()).as_f32().max(0.),
                None if self.list.logical_scroll_top().item_ix > 0 => vp.size.height.as_f32() * 2.,
                None => 0.,
            };
            if (*applied - dist - s.target()).abs() > 0.5 {
                s.animate_to(*applied - dist);
            }
            let still = s.tick();
            self.list.scroll_by(px(s.value() - *applied));
            *applied = s.value();
            if still {
                moving = true;
            } else {
                self.to_top = None;
            }
        }
        if let Some(n) = &mut self.nav {
            let vp = self.list.viewport_bounds();
            // Rows above the list's top and rows never laid out have no rect: aim a bit past the
            // viewport in the travel direction until they do.
            let want = match self.list.bounds_for_item(n.ix) {
                Some(b) => (b.top() - vp.top()).as_f32() - ui::px(POST_TOP).as_f32(),
                None => n.dir * vp.size.height.as_f32() * 0.6,
            };
            if (n.applied + want - n.spring.target()).abs() > 0.5 {
                n.spring.animate_to(n.applied + want);
            }
            let still = n.spring.tick();
            self.list.scroll_by(gpui_kit::px(n.spring.value() - n.applied));
            n.applied = n.spring.value();
            // The cap ends a glide that can't finish (last posts can't reach the top edge).
            if still && n.t0.elapsed() < Duration::from_millis(900) {
                moving = true;
            } else {
                self.nav = None;
                self.cur_at = None;
                // One more frame, then the settled position is recorded below.
                moving = true;
            }
        } else if self.cur.is_some() {
            let now = self.list.logical_scroll_top();
            match self.cur_at {
                None => self.cur_at = Some(now),
                // The wheel (or a scrollbar drag) moved the list: the nearest-to-top post is current again.
                Some(at) if at.item_ix != now.item_ix || (at.offset_in_item - now.offset_in_item).as_f32().abs() > 1. => {
                    self.cur = None;
                    self.cur_at = None;
                }
                _ => {}
            }
        }
        // Decode the next few posts' first images ahead of the scroll so they are there on arrival.
        if self.loaded {
            let scale = window.scale_factor() * ui::zoom::zoom();
            for p in self.posts.iter().skip(self.list.logical_scroll_top().item_ix.saturating_sub(1)).take(4) {
                let h = (media_w() / p.aspect.ratio().clamp(0.75, 1.91)).min(max_image_h());
                crate::classic::images::get(crate::classic::images::ImageKey::new(p.image_seed, media_w(), h, scale), cx);
            }
        }
        let far = self.list.logical_scroll_top().item_ix >= 2;
        self.top_btn.animate_to(if far { 1.0 } else { 0.0 });
        self.refresh_p.animate_to(if self.refreshing.is_some() { 1.0 } else { 0.0 });
        moving |= self.top_btn.tick() | self.refresh_p.tick() | self.refreshing.is_some();
        motion::drive(window, moving);
        if self.sheet.as_ref().is_some_and(|s| s.read(cx).is_closed()) {
            self.sheet = None;
        }
        // Skeleton until loaded, then it crossfades into the feed.
        let a = self.appear.value().clamp(0., 1.);
        let placeholder = div()
            .absolute()
            .inset_0()
            .pt(px(24.))
            .flex()
            .flex_col()
            .items_center()
            .gap_4()
            .opacity(1. - a)
            .child(div().flex().flex_row().gap_3().children((0..5).map(|_| skeleton(cx).size(px(story_ring())).rounded(radius::FULL))))
            .child(skeleton(cx).w(px(column())).h(px(column())).rounded(radius::LG));
        let content_w = crate::classic::shell::content_w(window);
        // Only maximized/fullscreen windows show the rail (a plain resize re-renders, so this tracks maximize/restore).
        self.wide = (window.is_maximized() || window.is_fullscreen()) && content_w >= rail_min_w();
        let wide = self.wide;
        // Rows are 502 wide (the tray), plus the rail's share when it shows; the group sits centered.
        let row_w = column() + 32. + if wide { RAIL_GAP + RAIL_W } else { 0. };
        let row_x = (content_w - row_w) / 2.;
        let rail_x = row_x + 16. + column() + RAIL_GAP;
        let col_mid = row_x + (column() + 32.) / 2.;
        let (top_p, load_p) = (self.top_btn.value(), self.refresh_p.value());
        let phase = (self.refresh_t0.elapsed().as_secs_f32() * 0.9).fract();
        let seg = column() * 0.4;
        let t = theme(cx).clone();
        div()
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &crate::classic::shell::Dismiss, _, cx| match this.sheet.clone() {
                Some(s) if !s.read(cx).is_closed() => s.update(cx, |s, cx| s.close(cx)),
                _ => cx.propagate(),
            }))
            .when(self.loaded, |d| {
                d.child(
                    div()
                        .size_full()
                        .flex()
                        .flex_row()
                        .opacity(a)
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .h_full()
                                .child(list(self.list.clone(), cx.processor(|this, ix, window, cx| this.render_item(ix, window, cx))).size_full())
                                // Overlay scrollbar: shows while scrolling, then fades.
                                .child(gpui_kit::base::Scrollbar::vertical(&FeedScroll { list: self.list.clone(), measured: self.measured.clone() })),
                        )
                        .when(wide && !crate::classic::settings::calm_feed(), |d| d.child(self.rail(rail_x, window, cx))),
                )
            })
            .when(load_p > 0.01, |d| {
                d.child(
                    div().absolute().top_0().left(px(col_mid - column() / 2.)).w(px(column())).h(px(2.)).overflow_hidden().opacity(load_p).child(
                        div().absolute().top_0().h(px(2.)).w(px(seg)).left(px(-seg + phase * (column() + seg))).rounded(radius::FULL).bg(t.accent),
                    ),
                )
            })
            .when(top_p > 0.01, |d| {
                d.child(
                    div()
                        .id("feed-top")
                        // Over the posts: without this the click also lands on the photo below it.
                        .occlude()
                        .absolute()
                        .top(px(16. - 8. * (1. - top_p)))
                        .left(px(col_mid - 20.))
                        .size(px(40.))
                        .rounded(radius::FULL)
                        .bg(t.surface3)
                        .shadow(t.e2())
                        .opacity(top_p.min(1.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| this.scroll_top(cx)))
                        .child(ui::icon("chevron-down", 20., t.text).with_transformation(Transformation::rotate(radians(std::f32::consts::PI)))),
                )
            })
            .when(a < 0.999, |d| d.child(placeholder))
            .when_some(self.sheet.clone(), |d, s| d.child(s))
    }
}

/// Story tray placeholder with the tray's own box (margins plus the 124 px strip).
fn tray_skeleton(cx: &App) -> impl IntoElement {
    div()
        .w(px(column() + 32.))
        .mt_4()
        .mb_2()
        .h(px(124.))
        .pt(px(TRAY_TOP))
        .flex()
        .flex_row()
        .justify_center()
        .gap_3()
        .children((0..5).map(|_| skeleton(cx).size(px(story_ring())).rounded(radius::FULL)))
}

/// Loading row under the last post while the next page is fetched.
fn feed_skeleton_row(cx: &App) -> impl IntoElement {
    div()
        .w(px(column()))
        .pb(px(20.))
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                .child(skeleton(cx).size(px(32.)).rounded(radius::FULL))
                .child(div().flex().flex_col().gap_2().child(skeleton(cx).w(px(140.)).h(px(12.))).child(skeleton(cx).w(px(90.)).h(px(10.)))),
        )
        .child(skeleton(cx).w(px(column())).h(px(120.)).rounded(radius::SM))
}

impl FeedView {
    /// Right column: your account and follow suggestions.
    fn rail(&self, x: f32, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx).clone();
        let me = user(cx, 0).clone();
        let semi = |ty: Type, c: Hsla| div().type_style(ty).font_weight(FontWeight::SEMIBOLD).text_color(c);
        let small = |c: Hsla| div().type_style(Type::Caption).font_weight(FontWeight::NORMAL).text_color(c);
        let row = |u: &mock::User, sub: AnyElement, action: AnyElement, window: &mut Window, cx: &mut Context<Self>| {
            div()
                .py_2()
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                .child(profile_link(ElementId::NamedInteger("rail-avatar".into(), u.id), u.id, user_avatar(u, 44., window, cx)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(profile_link(ElementId::NamedInteger("rail-name".into(), u.id), u.id, username(u, cx)))
                        .child(sub),
                )
                .child(action)
        };
        let name = div().type_style(Type::Body).text_color(t.text_secondary).truncate().child(me.name.clone()).into_any_element();
        let switch = semi(Type::Caption, t.accent).id("rail-switch").cursor_pointer().on_click(|_, _, cx| crate::classic::shell::open_accounts(cx)).child("Switch").into_any_element();
        let mut col = div()
            .absolute()
            .top_0()
            .left(px(x))
            .w(px(RAIL_W))
            .pt(px(36.))
            .flex()
            .flex_col()
            .child(row(&me, name, switch, window, cx))
            .when(!self.suggested.is_empty(), |d| d.child(
                div()
                    .mt_6()
                    .mb_2()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(semi(Type::Body, t.text).child("Suggested for you"))
                    .child(semi(Type::Caption, t.text).id("rail-see-all").cursor_pointer().on_click(|_, _, cx| crate::classic::shell::open_suggested(cx)).child("See all")),
            ));
        // Live: Instagram's own suggestions (none of them followed yet).
        for s in self.suggested.iter().take(5) {
            let u = user(cx, s.user).clone();
            let mut pile = div().flex().flex_row().flex_shrink_0();
            for (i, &seed) in s.facepile.iter().take(2).enumerate() {
                let face = mock::User { id: u64::MAX, name: String::new(), username: String::new(), avatar_seed: seed, hue: 0., verified: false, you_follow: None };
                pile = pile.child(div().when(i > 0, |d| d.ml(px(-6.))).p(px(2.)).rounded(radius::FULL).bg(t.bg_app).child(user_avatar(&face, 14., window, cx)));
            }
            let sub = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .when(!s.facepile.is_empty(), |d| d.child(pile))
                .child(small(t.text_secondary).min_w_0().truncate().child(if s.context.is_empty() { u.name.clone() } else { s.context.clone() }))
                .into_any_element();
            let btn = follow_toggle(ElementId::NamedInteger("suggest".into(), s.user), s.user, false, true, false, cx).into_any_element();
            col = col.child(row(&u, sub, btn, window, cx));
        }
        col.child(small(t.text_secondary).mt_6().child(crate::classic::widgets::footer_links("feed-footer")))
            .child(small(t.text_secondary).mt_4().child("© 2026 TAQUERIA"))
    }
}

/// The feed's scrollbar. GPUI's list counts only rows it has measured (unmeasured ones are 0 px),
/// so its length grew with every post coming into range and the handle kept jumping up. Here the
/// rows not measured yet count at the average height of the measured ones: the length holds
/// steady while you scroll and only grows when a new page of posts arrives.
#[derive(Clone)]
struct FeedScroll {
    list: ListState,
    measured: std::rc::Rc<std::cell::Cell<usize>>,
}

impl gpui_kit::base::ScrollbarHandle for FeedScroll {
    fn viewport_bounds(&self) -> gpui_kit::Bounds<gpui_kit::Pixels> {
        self.list.viewport_bounds()
    }
    fn offset(&self) -> gpui_kit::Point<gpui_kit::Pixels> {
        self.list.scroll_px_offset_for_scrollbar()
    }
    fn set_offset(&self, offset: gpui_kit::Point<gpui_kit::Pixels>) {
        self.list.set_offset_from_scrollbar(offset);
    }
    fn content_size(&self) -> gpui_kit::Size<gpui_kit::Pixels> {
        let view = self.list.viewport_bounds().size;
        let known = view.height + self.list.max_offset_for_scrollbar().y;
        let (count, seen) = (self.list.item_count(), self.measured.get().clamp(1, self.list.item_count().max(1)));
        let avg = known / seen as f32;
        gpui_kit::Size { width: view.width, height: known + avg * (count - seen) as f32 }
    }
    fn start_drag(&self) {
        self.list.scrollbar_drag_started();
    }
    fn end_drag(&self) {
        self.list.scrollbar_drag_ended();
    }
}
