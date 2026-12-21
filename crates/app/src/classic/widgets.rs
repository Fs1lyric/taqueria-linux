//! Small app-level elements that need the image cache.

use std::time::Duration;

use ui::px;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, FontWeight, ImageSource, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement, Pixels, Render, RenderOnce, StatefulInteractiveElement as _, Styled, StyledImage as _, Task,
    Window, anchored, deferred, div, hsla, img, prelude::FluentBuilder, 
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use motion::{Animated, Spring};
use ui::{IconButton, Pressable, Type, TypeExt as _, icon, radius, skeleton, theme};

use crate::classic::images::{self, ImageKey};

/// A spring kept in element state that eases from `from` toward whatever `target` this frame
/// declares. Keying `id` by a state value (liked, tab…) restarts it from `from`, which is how pops
/// work. `fade` makes it a 120 ms crossfade under reduced motion instead of a snap.
pub fn spring_to(id: impl Into<ElementId>, from: f32, target: f32, spring: Spring, fade: bool, window: &mut Window, cx: &mut App) -> f32 {
    let state = window.use_keyed_state(id.into(), cx, |_, _| if fade { Animated::fade(from, spring) } else { Animated::new(from, spring) });
    let (moving, value) = state.update(cx, |a, _| {
        // Only retarget on change: re-calling animate_to restarts a reduced-motion crossfade.
        if a.target() != target {
            a.animate_to(target);
        }
        (a.tick(), a.value())
    });
    motion::drive(window, moving);
    value
}

/// Entrance progress 0 → 1 for something that just appeared (popover, panel, tile). The state
/// lives with the element, so each opening plays again.
pub fn enter(id: impl Into<ElementId>, spring: Spring, window: &mut Window, cx: &mut App) -> f32 {
    spring_to(id, 0., 1., spring, true, window, cx)
}

/// Skeleton for a load in flight: nothing for the first 150 ms (fast loads never flash), then it
/// fades in on a spring. Callers build it at the size of the real content so nothing jumps.
pub fn slow_skeleton(id: &'static str, window: &mut Window, cx: &mut App, build: impl FnOnce(&App) -> AnyElement) -> AnyElement {
    let since = window.use_keyed_state(ElementId::Name(id.into()), cx, |_, _| std::time::Instant::now());
    if since.read(cx).elapsed() < Duration::from_millis(150) {
        motion::drive(window, true);
        return div().into_any_element();
    }
    let p = enter(ElementId::NamedInteger(id.into(), 1), Spring::SNAPPY, window, cx);
    div().w_full().opacity(p).child(build(cx)).into_any_element()
}

/// "Try again" handler for a view: re-runs `f` on it.
pub fn retry<V: 'static>(cx: &Context<V>, f: impl Fn(&mut V, &mut Context<V>) + 'static) -> impl Fn(&mut Window, &mut App) + 'static {
    let this = cx.weak_entity();
    move |_, app| {
        this.update(app, |v, cx| f(v, cx)).ok();
    }
}

/// Loaded content cross-fades in on a quick spring.
pub fn fade_in(id: &'static str, content: impl IntoElement, window: &mut Window, cx: &mut App) -> AnyElement {
    let p = enter(ElementId::NamedInteger(id.into(), 2), Spring::SNAPPY, window, cx);
    div().w_full().opacity(p).child(content).into_any_element()
}

/// Procedural photo with a skeleton underneath; fades in only if it wasn't ready on first paint.
#[derive(IntoElement)]
pub struct Photo {
    id: ElementId,
    seed: u64,
    w: f32,
    h: f32,
    /// Corner radii: top-left, top-right, bottom-right, bottom-left.
    radius: [Pixels; 4],
}

pub fn photo(id: impl Into<ElementId>, seed: u64, w: f32, h: f32) -> Photo {
    Photo { id: id.into(), seed, w, h, radius: [px(0.); 4] }
}

impl Photo {
    pub fn radius(mut self, r: Pixels) -> Self {
        self.radius = [r; 4];
        self
    }

    /// Different corners, e.g. a photo under a card's header rounds only its bottom.
    pub fn corners(mut self, tl: Pixels, tr: Pixels, br: Pixels, bl: Pixels) -> Self {
        self.radius = [tl, tr, br, bl];
        self
    }
}

impl RenderOnce for Photo {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Drawn at zoom x display scale, so zoomed photos stay sharp and keep their crop.
        let key = ImageKey::new(self.seed, self.w, self.h, window.scale_factor() * ui::zoom::zoom());
        let image = images::get(key, cx);
        let ready = image.is_some();
        let fade = window.use_keyed_state(self.id.clone(), cx, |_, _| Animated::fade(if ready { 1.0 } else { 0.0 }, Spring::QUICK));
        let (moving, opacity) = fade.update(cx, |a, _| {
            if ready {
                a.animate_to(1.0);
            }
            (a.tick(), a.value())
        });
        motion::drive(window, moving);
        let [tl, tr, br, bl] = self.radius;
        div()
            .w(px(self.w))
            .h(px(self.h))
            .rounded_tl(tl)
            .rounded_tr(tr)
            .rounded_br(br)
            .rounded_bl(bl)
            .overflow_hidden()
            .bg(theme(cx).surface4)
            // overflow_hidden clips to a rectangle, so the image carries the radius itself.
            .when_some(image, |d, image| {
                d.child(img(ImageSource::Render(image)).size_full().rounded_tl(tl).rounded_tr(tr).rounded_br(br).rounded_bl(bl).object_fit(gpui_kit::ObjectFit::Cover).opacity(opacity))
            })
    }
}

/// Clicking `child` opens `user`'s profile. Mouse-down is swallowed so it never starts a drag or
/// counts as a story tap underneath.
pub fn profile_link(id: impl Into<ElementId>, user: u64, child: impl IntoElement) -> impl IntoElement {
    use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};
    div()
        .id(id.into())
        .cursor_pointer()
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(gpui_kit::MouseButton::Right, move |e, _, cx| crate::classic::ctxmenu::profile_menu(cx, e.position, user))
        .on_click(move |_, _, cx| crate::classic::shell::open_profile(cx, user))
        .child(child)
}

/// Avatar from the image cache (procedural), with initials until ready.
pub fn user_avatar(user: &mock::User, side: f32, window: &mut Window, cx: &mut App) -> gpui_kit::Div {
    let key = ImageKey::new(user.avatar_seed, side, side, window.scale_factor() * ui::zoom::zoom());
    let image = images::get(key, cx);
    let tint = gpui_kit::hsla(user.hue, 0.45, 0.42, 1.0);
    ui::avatar(image, &user.initials(), side, tint, cx)
}

// ---- Shared post bits: verified badge, follow button, like state, carousel, sheets, hover cards.

/// Instagram's blue verified check, after a username.
pub fn verified(side: f32, cx: &App) -> gpui_kit::Svg {
    ui::icon("verified", side, theme(cx).accent)
}

/// Username (semibold) with the verified badge when the account has one.
pub fn username(u: &mock::User, cx: &App) -> gpui_kit::Div {
    let t = theme(cx);
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .min_w_0()
        .child(div().type_style(Type::Body).font_weight(FontWeight::SEMIBOLD).text_color(t.text).truncate().child(u.username.clone()))
        .when(u.verified, |d| d.child(verified(12., cx).flex_shrink_0()))
}

/// Follow control: a secondary (or blue, `primary`) button, or 12 px accent text in the rail.
pub fn follow_button(id: impl Into<ElementId>, following: bool, text_only: bool, primary: bool, cx: &App) -> Pressable {
    let t = theme(cx);
    let label = if following { "Following" } else { "Follow" };
    let b = Pressable::new(id).radius(radius::MD).flex().items_center();
    let text = |ty: Type, c| div().type_style(ty).font_weight(FontWeight::SEMIBOLD).text_color(c).child(label);
    if text_only {
        b.child(text(Type::Caption, if following { t.text } else { t.accent }))
    } else if primary && !following {
        b.fill(t.accent_fill).h(px(32.)).px_4().justify_center().child(text(Type::Body, t.on_accent_fill))
    } else {
        b.fill(t.surface3).h(px(32.)).px_4().justify_center().child(text(Type::Body, t.text))
    }
}

/// A Follow button wired to `data::set_following`; `loaded` is what the source said.
pub fn follow_toggle(id: impl Into<ElementId>, user: u64, loaded: bool, text_only: bool, primary: bool, cx: &App) -> Pressable {
    let on = crate::classic::data::is_following(cx, user, crate::classic::data::user(cx, user).you_follow.unwrap_or(loaded));
    follow_button(id, on, text_only, primary, cx).on_click(move |_, _, cx| crate::classic::data::set_following(cx, user, !on))
}

/// (liked, like count) with the shared optimistic override applied.
pub fn like_state(cx: &App, p: &mock::Post) -> (bool, u32) {
    let liked = crate::classic::data::is_liked(cx, p.id, p.liked);
    (liked, (p.likes as i64 + liked as i64 - p.liked as i64).max(0) as u32)
}

/// Bookmark toggle with Instagram's toast.
pub fn toggle_saved(cx: &mut App, p: &mock::Post) {
    let on = !crate::classic::data::is_saved(cx, p.id, false);
    crate::classic::data::set_saved(cx, p, on);
    crate::classic::shell::toast(cx, if on { "Saved" } else { "Removed" }, "", 1);
}

struct Slides {
    index: usize,
    /// Strip position in slides (equals `index` at rest).
    x: Animated<f32>,
}

/// Keyboard stepping of carousels: each reports (slide, count) as it renders; `cmd` asks one to move.
#[derive(Default)]
struct SlideNav {
    at: std::collections::HashMap<ElementId, (usize, usize)>,
    cmd: Option<(ElementId, i32)>,
}
impl gpui_kit::Global for SlideNav {}

/// Step carousel `id` by `dir`; false when it has no slide that way (or isn't on screen).
pub fn step_slide(cx: &mut App, id: &ElementId, dir: i32) -> bool {
    let s = cx.default_global::<SlideNav>();
    let Some(&(i, n)) = s.at.get(id) else { return false };
    let to = i as i32 + dir;
    if to < 0 || to >= n as i32 {
        return false;
    }
    s.at.insert(id.clone(), (to as usize, n));
    s.cmd = Some((id.clone(), dir));
    cx.refresh_windows();
    true
}

/// Photo, or a carousel with round prev/next arrows and dots when the post has slides.
#[derive(IntoElement)]
pub struct Carousel {
    id: ElementId,
    seeds: Vec<u64>,
    w: f32,
    h: f32,
    radius: Pixels,
    /// Dots' top edge relative to the image; light dots sit on the photo itself.
    dots_y: f32,
    light: bool,
    /// A single video: (play key, file).
    video: Option<(String, String)>,
    autoplay: bool,
}

pub fn carousel(id: impl Into<ElementId>, p: &mock::Post, w: f32, h: f32) -> Carousel {
    let seeds = std::iter::once(p.image_seed).chain(p.slides.iter().copied()).collect();
    // Same key in the feed and the post dialog: opening the post keeps the video playing.
    let video = p.video.clone().filter(|_| p.slides.is_empty()).map(|url| (format!("post-{}", p.id), url));
    Carousel { id: id.into(), seeds, w, h, radius: px(0.), dots_y: h - 20., light: true, video, autoplay: false }
}

/// A video: its still until frames arrive, then the playing frame; click plays / pauses.
#[derive(IntoElement)]
pub struct VideoView {
    id: ElementId,
    key: String,
    url: String,
    seed: u64,
    w: f32,
    h: f32,
    radius: Pixels,
    /// In the feed: plays when it's the most visible video, pauses when scrolled away.
    autoplay: bool,
}

pub fn video_view(id: impl Into<ElementId>, key: String, url: String, seed: u64, w: f32, h: f32) -> VideoView {
    VideoView { id: id.into(), key, url, seed, w, h, radius: px(0.), autoplay: false }
}

impl VideoView {
    pub fn autoplay(mut self, on: bool) -> Self {
        self.autoplay = on;
        self
    }

    pub fn radius(mut self, r: Pixels) -> Self {
        self.radius = r;
        self
    }
}

impl RenderOnce for VideoView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (w, h, r) = (self.w, self.h, self.radius);
        let frame = crate::classic::media::frame(window, cx, &self.key);
        let playing = crate::classic::media::is_playing(cx, &self.key);
        let current = crate::classic::media::is_current(cx, &self.key);
        let volume = if crate::classic::media::is_muted(cx, &self.key) { 0. } else { crate::classic::media::volume(cx) };
        let (bar, bar_tracker) = crate::classic::media_view::track(ElementId::Name(format!("{}-vol", self.key).into()), window, cx);
        let set_vol = move |x: Pixels, cx: &mut App| {
            if let Some(b) = bar.get() {
                crate::classic::media::set_volume(cx, ((x - b.origin.x) / b.size.width).clamp(0., 1.));
                cx.refresh_windows();
            }
        };
        let (key, url) = (self.key.clone(), self.url.clone());
        let mute_key = self.key.clone();
        let autoplay = self.autoplay;
        // How much of it showed last frame, for the feed's autoplay.
        let (seen_at, seen_tracker) = crate::classic::media_view::track(ElementId::Name(format!("{}-seen", self.key).into()), window, cx);
        if autoplay && let Some(b) = seen_at.get() {
            let vp = window.viewport_size();
            let top = b.top().max(px(crate::classic::shell::TITLE_H));
            let bottom = b.bottom().min(vp.height);
            let shown = if b.size.height > px(0.) { ((bottom - top) / b.size.height).clamp(0., 1.) } else { 0. };
            if crate::classic::media::offer(cx, &self.key, &self.url, w, h, shown) {
                window.refresh();
            }
        }
        // Plays right here (like Instagram's feed), with the reels page's mute button and volume slider.
        let controls = div()
            .absolute()
            .right(px(12.))
            .bottom(px(12.))
            .px(px(10.))
            .py(px(6.))
            .rounded(radius::FULL)
            .bg(hsla(0., 0., 0., 0.55))
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(
                div()
                    .id("video-mute")
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        crate::classic::media::toggle_mute(cx, &mute_key);
                        cx.refresh_windows();
                    })
                    .child(ui::icon(if volume == 0. { "volume-x" } else { "volume-2" }, 18., gpui_kit::white())),
            )
            .child(
                div()
                    .id("video-volume")
                    .w(px(64.))
                    .h(px(16.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Left, {
                        let set_vol = set_vol.clone();
                        move |e, _, cx| {
                            cx.stop_propagation();
                            set_vol(e.position.x, cx);
                        }
                    })
                    .on_mouse_move(move |e, _, cx| {
                        if e.dragging() {
                            set_vol(e.position.x, cx);
                        }
                    })
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(px(4.))
                            .rounded(radius::FULL)
                            .bg(hsla(0., 0., 1., 0.3))
                            .child(div().absolute().left_0().top_0().h_full().w(gpui_kit::relative(volume)).rounded(radius::FULL).bg(gpui_kit::white()))
                            .child(div().absolute().top(px(-4.)).left(gpui_kit::relative(volume)).ml(px(-6.)).size(px(12.)).rounded(radius::FULL).bg(gpui_kit::white()))
                            .child(bar_tracker),
                    ),
            );
        div()
            .id(self.id.clone())
            .relative()
            .w(px(w))
            .h(px(h))
            .cursor_pointer()
            .on_click(move |e, _, cx| {
                // The second click of a double-click (like) doesn't toggle it back.
                if e.click_count() == 1 {
                    // Read before toggling: the player pauses asynchronously, so asking after says "playing".
                    let was_playing = crate::classic::media::is_playing(cx, &key);
                    crate::classic::media::toggle_video(cx, &key, &url, w, h, true);
                    if autoplay {
                        crate::classic::media::hold(cx, &key, was_playing);
                    }
                    cx.refresh_windows();
                }
            })
            .child(match frame {
                Some(im) => img(gpui_kit::ImageSource::Render(im)).w(px(w)).h(px(h)).rounded(r).object_fit(gpui_kit::ObjectFit::Cover).into_any_element(),
                None => photo(ElementId::Name(format!("{}-still", self.key).into()), self.seed, w, h).radius(r).into_any_element(),
            })
            .when(!playing, |d| {
                d.child(
                    div().absolute().inset_0().flex().items_center().justify_center().child(
                        div().size(px(52.)).rounded(radius::FULL).bg(hsla(0., 0., 0., 0.45)).flex().items_center().justify_center().child(ui::icon("play", 24., gpui_kit::white())),
                    ),
                )
            })
            .when(current, |d| d.child(controls))
            .when(autoplay, |d| d.child(seen_tracker))
    }
}

impl Carousel {
    pub fn radius(mut self, r: Pixels) -> Self {
        self.radius = r;
        self
    }
    pub fn autoplay(mut self) -> Self {
        self.autoplay = true;
        self
    }
}

impl RenderOnce for Carousel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let n = self.seeds.len();
        let (w, h, r) = (self.w, self.h, self.radius);
        if n < 2 {
            if let Some((key, url)) = self.video {
                return video_view(self.id, key, url, self.seeds[0], w, h).radius(r).autoplay(self.autoplay).into_any_element();
            }
            let seed = self.seeds[0];
            let (rect, tracker) = crate::classic::media_view::track(ElementId::NamedInteger("photo-rect".into(), seed), window, cx);
            return div()
                .id(self.id.clone())
                .relative()
                .cursor_pointer()
                .on_click(move |e, _, cx| {
                    let origin = rect.get().unwrap_or_else(|| crate::classic::media_view::origin_around(e.position(), w, h));
                    let open = crate::classic::media_view::MediaOpen { key: format!("photo-{seed}"), seed, ratio: w / h, video: None, origin };
                    crate::classic::media_view::click(cx, e.click_count(), open);
                })
                .child(photo(ElementId::Name("carousel-photo".into()), seed, w, h).radius(r))
                .child(tracker)
                .into_any_element();
        }
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| Slides { index: 0, x: Animated::new(0., Spring::SMOOTH) });
        let nav = cx.default_global::<SlideNav>();
        let step = nav.cmd.take_if(|c| c.0 == self.id).map(|c| c.1);
        let (moving, x, index) = state.update(cx, |s, _| {
            if let Some(d) = step {
                s.index = (s.index as i32 + d).clamp(0, n as i32 - 1) as usize;
                s.x.animate_to(s.index as f32);
            }
            (s.x.tick(), s.x.value(), s.index)
        });
        cx.default_global::<SlideNav>().at.insert(self.id.clone(), (index, n));
        motion::drive(window, moving);
        let (rect, tracker) = crate::classic::media_view::track(ElementId::NamedInteger("carousel-rect".into(), self.seeds[0]), window, cx);
        let t = theme(cx);
        let arrow = |dir: i32| {
            let state = state.clone();
            div()
                .id(if dir < 0 { "slide-prev" } else { "slide-next" })
                .absolute()
                .top(px(h / 2. - 15.))
                .when(dir < 0, |d| d.left(px(12.)))
                .when(dir > 0, |d| d.right(px(12.)))
                .size(px(30.))
                .rounded(radius::FULL)
                .bg(hsla(0., 0., 0.98, 0.85))
                .shadow(t.e1())
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                // Not a tap on the photo underneath (double-click like).
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    state.update(cx, |s, cx| {
                        s.index = (s.index as i32 + dir).clamp(0, n as i32 - 1) as usize;
                        s.x.animate_to(s.index as f32);
                        cx.notify();
                    });
                })
                .child(icon(if dir < 0 { "chevron-left" } else { "chevron-right" }, 16., hsla(0., 0., 0.1, 1.)))
        };
        let (on, off) = if self.light { (gpui_kit::white(), gpui_kit::white().opacity(0.4)) } else { (t.accent, t.text_secondary.opacity(0.4)) };
        let current = self.seeds[index.min(n - 1)];
        div()
            .id(self.id)
            .relative()
            .w(px(w))
            .h(px(h))
            .cursor_pointer()
            .on_click(move |e, _, cx| {
                let origin = rect.get().unwrap_or_else(|| crate::classic::media_view::origin_around(e.position(), w, h));
                let open = crate::classic::media_view::MediaOpen { key: format!("photo-{current}"), seed: current, ratio: w / h, video: None, origin };
                crate::classic::media_view::click(cx, e.click_count(), open);
            })
            .child(tracker)
            .child(
                div().absolute().inset_0().overflow_hidden().children(
                    // Only slides on screen mid-transition are drawn.
                    self.seeds.iter().enumerate().filter(|(i, _)| (*i as f32 - x).abs() < 1.).map(|(i, &seed)| {
                        div().absolute().top_0().left(px((i as f32 - x) * w)).child(photo(ElementId::NamedInteger("slide".into(), i as u64), seed, w, h).radius(r))
                    }),
                ),
            )
            .when(index > 0, |d| d.child(arrow(-1)))
            .when(index + 1 < n, |d| d.child(arrow(1)))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(self.dots_y))
                    .flex()
                    .flex_row()
                    .justify_center()
                    .gap(px(4.))
                    .children((0..n).map(|i| div().size(px(6.)).rounded(radius::FULL).bg(if i == index { on } else { off }))),
            )
            .into_any_element()
    }
}

/// What a `Sheet` shows.
pub enum SheetKind {
    /// "Likes" list for a post.
    Likers(mock::Post),
    /// The post "…" menu.
    Options(mock::Post),
    /// Send to people in DMs / copy link.
    Share(mock::Post),
}

/// A dialog's card. Classic's own, or under the new interface ink's: the solid overlay, a hairline
/// edge, the large shadow and 16 px corners (never see-through).
pub fn dialog_card<E: Styled>(el: E, classic_radius: Pixels, classic_bg: gpui_kit::Hsla, t: &ui::Theme) -> E {
    if ui::ink::theme::hosting() {
        let i = ui::ink::ink();
        el.rounded(px(16.)).bg(i.overlay).border_1().border_color(i.edge).shadow(ui::ink::shadow_lg())
    } else {
        el.rounded(classic_radius).bg(classic_bg).shadow(t.e3())
    }
}

/// True when `s` has emoji (drawn as images, so it can't be selectable text).
pub fn has_emoji(s: &str) -> bool {
    ui::emoji::has_any(s)
}

/// Message / comment text you can select and copy (Ctrl+C), or the emoji renderer when it has emoji.
/// `bold`: leading bytes drawn semibold (a comment's username).
pub fn selectable(id: impl Into<ElementId>, text: String, bold: usize, color: gpui_kit::Hsla, ty: ui::Type, cx: &mut App) -> gpui_kit::AnyElement {
    let (size, line, weight) = ty.metrics();
    // shortcut: text with an @mention renders word by word so the mention can be clicked, which
    // gives up selection for that text; teach SelectableText links if that matters.
    if has_emoji(&text) || !ui::emoji_text::mention_spans(&text).is_empty() {
        return emoji_words(&text, bold, color, size, line, weight, cx);
    }
    let mut t = gpui_kit::base::SelectableText::new(id, text).text_style(gpui_kit::TextStyleRefinement {
        color: Some(color),
        font_family: Some(ui::font().into()),
        font_size: Some(px(size).into()),
        line_height: Some(px(line).into()),
        font_weight: Some(weight),
        ..Default::default()
    });
    if bold > 0 {
        t = t.highlights([(0..bold, gpui_kit::HighlightStyle { font_weight: Some(gpui_kit::FontWeight::SEMIBOLD), ..Default::default() })]);
    }
    t.into_any_element()
}

/// Text with emoji: words and emoji images (any emoji, drawn by Windows) that wrap like text.
/// Not selectable (selection runs can't hold images). `bold`: leading bytes drawn semibold.
fn emoji_words(text: &str, bold: usize, color: gpui_kit::Hsla, size: f32, line: f32, weight: gpui_kit::FontWeight, cx: &mut App) -> gpui_kit::AnyElement {
    // Instagram draws mentions bold in the bubble's own colour (readable on either side).
    let link = color;
    let word = |w: String, strong: bool| {
        // "@name" (with any trailing punctuation) opens that profile.
        if let Some((range, name)) = ui::emoji_text::mention_spans(&w).into_iter().find(|(r, _)| r.start == 0) {
            let rest = w[range.end..].to_owned();
            let id = ElementId::Name(format!("mention-{name}-{}", w.len()).into());
            return div()
                .flex()
                .flex_row()
                .child(
                    div()
                        .id(id)
                        .cursor_pointer()
                        .text_color(link)
                        .text_size(px(size))
                        .line_height(px(line))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .hover(|s| s.opacity(0.75))
                        .on_click(move |_, _, cx| crate::classic::shell::open_username(cx, &name))
                        .child(w[range].to_owned()),
                )
                .when(!rest.is_empty(), |d| d.child(div().text_color(color).text_size(px(size)).line_height(px(line)).font_weight(weight).child(rest)))
                .into_any_element();
        }
        div().text_color(color).text_size(px(size)).line_height(px(line)).font_weight(if strong { gpui_kit::FontWeight::SEMIBOLD } else { weight }).child(w).into_any_element()
    };
    let mut items: Vec<gpui_kit::AnyElement> = Vec::new();
    let mut cur = String::new();
    let mut cur_bold = false;
    let flush = |cur: &mut String, strong: bool, items: &mut Vec<gpui_kit::AnyElement>| {
        if !cur.is_empty() {
            items.push(word(std::mem::take(cur), strong));
        }
    };
    for (r, key) in ui::emoji::segments(text) {
        // One image per emoji, sequences included (👩‍💻, 🇬🇪, 👍🏽).
        if key.is_some() {
            flush(&mut cur, cur_bold, &mut items);
            items.push(crate::classic::emoji_picker::emoji_str_image(&text[r], size * 1.25, cx));
            continue;
        }
        for (i, c) in text[r.clone()].char_indices() {
            let strong = r.start + i < bold;
            if strong != cur_bold {
                flush(&mut cur, cur_bold, &mut items);
                cur_bold = strong;
            }
            match c {
                '\u{FE0F}' | '\u{FE0E}' => {}
                // Bios and captions keep their line breaks: a full-width zero-height item forces the wrap.
                '\n' => {
                    flush(&mut cur, cur_bold, &mut items);
                    items.push(div().w_full().into_any_element());
                }
                // Break after spaces so long lines wrap at words.
                ' ' => {
                    cur.push(' ');
                    flush(&mut cur, cur_bold, &mut items);
                }
                c => cur.push(c),
            }
        }
    }
    flush(&mut cur, cur_bold, &mut items);
    div().flex().flex_row().flex_wrap().items_center().whitespace_nowrap().children(items).into_any_element()
}

/// One line of text where emoji are images (chat list previews). Inherits color and size; clips.
pub fn emoji_line(text: &str, side: f32, cx: &mut App) -> gpui_kit::AnyElement {
    if !has_emoji(text) {
        return div().min_w_0().truncate().child(text.to_owned()).into_any_element();
    }
    let mut items: Vec<gpui_kit::AnyElement> = Vec::new();
    let mut cur = String::new();
    for (r, key) in ui::emoji::segments(text) {
        if key.is_some() {
            if !cur.is_empty() {
                items.push(div().flex_shrink_0().whitespace_nowrap().child(std::mem::take(&mut cur)).into_any_element());
            }
            items.push(div().flex_shrink_0().child(crate::classic::emoji_picker::emoji_str_image(&text[r], side, cx)).into_any_element());
        } else {
            cur.extend(text[r].chars().filter(|c| !matches!(c, '\u{FE0F}' | '\u{FE0E}')));
        }
    }
    if !cur.is_empty() {
        items.push(div().min_w_0().truncate().child(cur).into_any_element());
    }
    div().min_w_0().overflow_hidden().flex().flex_row().items_center().children(items).into_any_element()
}

/// White check on the accent dot (share picks).
pub fn check_mark(t: &ui::Theme) -> impl IntoElement {
    ui::icon("circle-check", 18., t.on_accent_fill)
}

/// Small centered modal over a view (Likes list, post options). The owner renders it as a child,
/// closes it on Esc (`close`) and drops it once `is_closed`.
pub struct Sheet {
    kind: SheetKind,
    likers: Option<Vec<u64>>,
    /// Share: your conversations (`None` while loading) and the ones picked.
    share_threads: Option<Vec<mock::Thread>>,
    share_pick: Vec<u64>,
    /// Share: search box and the optional message sent with the post (made on first render).
    share_inputs: Option<(Entity<InputState>, Entity<InputState>)>,
    share_filter: String,
    _share_sub: Option<gpui_kit::Subscription>,
    /// Why the load came back empty (offline, logged out…).
    error: Option<String>,
    appear: Animated<f32>,
    closing: bool,
    _load: Option<Task<()>>,
}

impl Sheet {
    /// The data this sheet shows, on a worker; a failed (empty) load records why.
    fn load_task(kind: &SheetKind, cx: &mut Context<Self>) -> Option<Task<()>> {
        let data = cx.global::<crate::classic::data::Data>().0.clone();
        match kind {
            SheetKind::Likers(p) => {
                let p = p.clone();
                Some(cx.spawn(async move |this, cx| {
                    let (ids, err) = cx.background_spawn(async move { net::health::track(|| data.likers(&p)) }).await;
                    this.update(cx, |s, cx| {
                        crate::classic::data::refresh_users(cx);
                        s.error = err.filter(|_| ids.is_empty());
                        s.likers = Some(ids);
                        cx.notify();
                    })
                    .ok();
                }))
            }
            SheetKind::Options(_) => None,
            SheetKind::Share(_) => Some(cx.spawn(async move |this, cx| {
                // First page at once, then the rest appended in the background. Instagram's pages overlap,
                // so dedupe by chat and stop once a page brings nothing new.
                let d = data.clone();
                let ((first, mut next), err) = cx.background_spawn(async move { net::health::track(|| d.threads_page()) }).await;
                let ok = this
                    .update(cx, |s, cx| {
                        crate::classic::data::refresh_users(cx);
                        s.error = err.filter(|_| first.is_empty());
                        s.share_threads = Some(first);
                        cx.notify();
                    })
                    .is_ok();
                let mut pages = 0;
                while ok && pages < 10 {
                    let Some(c) = next.take() else { break };
                    pages += 1;
                    let d = data.clone();
                    let (more, n) = cx.background_spawn(async move { d.more_threads(&c) }).await;
                    let added = this
                        .update(cx, |s, cx| {
                            crate::classic::data::refresh_users(cx);
                            let list = s.share_threads.get_or_insert_with(Vec::new);
                            let before = list.len();
                            for t in more {
                                if !list.iter().any(|o| o.id == t.id) {
                                    list.push(t);
                                }
                            }
                            cx.notify();
                            list.len() > before
                        })
                        .unwrap_or(false);
                    if !added {
                        break;
                    }
                    next = n;
                }
            })),
        }
    }

    /// "Try again" on a failed load.
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.likers = None;
        self.share_threads = None;
        self.error = None;
        self._load = Self::load_task(&self.kind, cx);
        cx.notify();
    }

    pub fn new(kind: SheetKind, cx: &mut Context<Self>) -> Self {
        let load = Self::load_task(&kind, cx);
        let mut appear = Animated::fade(0.0, Spring::SNAPPY);
        appear.animate_to(1.0);
        Self { kind, likers: None, error: None, share_threads: None, share_pick: Vec::new(), share_inputs: None, share_filter: String::new(), _share_sub: None, appear, closing: false, _load: load }
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.closing = true;
        self.appear.animate_to(0.0);
        cx.notify();
    }

    pub fn is_closed(&self) -> bool {
        self.closing && self.appear.is_settled()
    }

    /// Instagram's share sheet: your chats as a grid (pick one or more), Send, and Copy link.
    fn share_body(&self, post: &mock::Post, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx).clone();
        let Some((query, note)) = self.share_inputs.clone() else { return div().into_any_element() };
        let filter = self.share_filter.clone();
        let matches = |th: &mock::Thread, cx: &App| {
            filter.is_empty() || {
                let u = crate::classic::data::user(cx, th.user);
                th.title.as_deref().unwrap_or("").to_lowercase().contains(&filter) || u.name.to_lowercase().contains(&filter) || u.username.to_lowercase().contains(&filter)
            }
        };
        let shown: Option<Vec<mock::Thread>> = self.share_threads.as_ref().map(|l| l.iter().filter(|th| matches(th, cx)).cloned().collect());
        let field = |input: Entity<InputState>, icon_name: Option<&'static str>| {
            div()
                .h(px(40.))
                .px_3()
                .rounded(radius::LG)
                .bg(t.surface3)
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .type_style(Type::Body)
                .when_some(icon_name, |d, n| d.child(icon(n, 16., t.text_tertiary)))
                .child(div().flex_1().child(Input::new(&input)))
        };
        let searching = !filter.is_empty();
        let grid: AnyElement = match &shown {
            None => crate::classic::widgets::slow_skeleton("share-skel", window, cx, |cx| {
                div()
                    .h(px(240.))
                    .px_3()
                    .py_3()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .children((0..8).map(|_| div().w(px(94.)).py_2().flex().flex_col().items_center().gap_1().child(skeleton(cx).size(px(64.)).rounded(radius::FULL)).child(skeleton(cx).w(px(56.)).h(px(10.)))))
                    .into_any_element()
            }),
            Some(list) if list.is_empty() && searching => div().h(px(240.)).flex().items_center().justify_center().type_style(Type::Body).text_color(t.text_secondary).child("No one found").into_any_element(),
            Some(list) if list.is_empty() => div().h(px(240.)).flex().items_center().justify_center().child(self.empty_or_error("send", "No conversations", "Start a chat first.", cx)).into_any_element(),
            Some(list) => div()
                .id("share-grid")
                .max_h(px(360.))
                .overflow_y_scroll()
                .px_3()
                .py_3()
                .flex()
                .flex_row()
                .flex_wrap()
                .children(list.iter().map(|th| {
                    let u = crate::classic::data::user(cx, th.user).clone();
                    let (id, picked) = (th.id, self.share_pick.contains(&th.id));
                    let name = th.title.clone().unwrap_or_else(|| u.name.to_string());
                    div()
                        .id(ElementId::NamedInteger("share-to".into(), id))
                        .w(px(94.))
                        .py_2()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_1()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(i) = this.share_pick.iter().position(|x| *x == id) {
                                this.share_pick.remove(i);
                            } else {
                                this.share_pick.push(id);
                            }
                            cx.notify();
                        }))
                        .child(
                            div().relative().child(user_avatar(&u, 64., window, cx)).when(picked, |d| {
                                d.child(div().absolute().right(px(-2.)).bottom(px(-2.)).size(px(22.)).rounded(radius::FULL).bg(t.accent_fill).border_2().border_color(t.surface2).flex().items_center().justify_center().child(crate::classic::widgets::check_mark(&t)))
                            }),
                        )
                        .child(div().w_full().text_center().type_style(Type::Caption).text_color(t.text).truncate().child(name))
                }))
                .into_any_element(),
        };
        let picked = !self.share_pick.is_empty();
        let (p1, p2) = (post.clone(), post.clone());
        div()
            .flex()
            .flex_col()
            .child(div().px_3().pt_3().child(field(query, Some("search"))))
            .child(grid)
            .child(div().h(px(1.)).bg(t.border))
            .child(if picked {
                div()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(field(note, None))
                    .child(
                        Pressable::new("share-send")
                            .radius(radius::LG)
                            .fill(t.accent_fill)
                            .h(px(44.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(move |this, _, _, cx| this.send_share(&p1, cx)))
                            .child(div().type_style(Type::BodyStrong).text_color(t.on_accent_fill).child(if self.share_pick.len() > 1 { "Send separately" } else { "Send" })),
                    )
                    .into_any_element()
            } else {
                div()
                    .p_3()
                    .flex()
                    .flex_row()
                    .child(
                        div()
                            .id("share-copy")
                            .w(px(80.))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_1()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| this.copy_link(&p2, cx)))
                            .child(div().size(px(52.)).rounded(radius::FULL).bg(t.surface3).flex().items_center().justify_center().child(icon("copy", 22., t.text)))
                            .child(div().type_style(Type::Caption).text_color(t.text).child("Copy link")),
                    )
                    .into_any_element()
            })
            .into_any_element()
    }

    fn send_share(&mut self, post: &mock::Post, cx: &mut Context<Self>) {
        // One send per picked chat, even if the list ever holds a chat twice (pages overlap).
        let threads: Vec<mock::Thread> = self.share_pick.iter().filter_map(|id| self.share_threads.iter().flatten().find(|t| t.id == *id)).cloned().collect();
        let (data, post) = (cx.global::<crate::classic::data::Data>().0.clone(), post.clone());
        let note = self.share_inputs.as_ref().map(|(_, n)| n.read(cx).value().trim().to_string()).unwrap_or_default();
        self.close(cx);
        cx.spawn(async move |_, cx| {
            let n = threads.len();
            let failed = cx.background_spawn(async move { threads.iter().filter(|t| data.share_post(&post, t).and_then(|_| if note.is_empty() { Ok(()) } else { data.send_message(t, &note) }).map_err(|e| eprintln!("[action] share: {e}")).is_err()).count() }).await;
            cx.update(|cx| {
                if failed == 0 {
                    crate::classic::shell::toast(cx, "Sent", "", 0);
                } else {
                    crate::classic::shell::toast(cx, format!("Couldn't send to {failed} of {n}"), "Try again in a moment.", 3);
                }
            });
        })
        .detach();
    }

    fn copy_link(&mut self, post: &mock::Post, cx: &mut Context<Self>) {
        let data = cx.global::<crate::classic::data::Data>().0.clone();
        match data.post_link(post) {
            Some(url) => {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(url));
                crate::classic::shell::toast(cx, "Link copied to clipboard", "", 0);
            }
            None => crate::classic::shell::toast(cx, "This post has no link", "", 2),
        }
        self.close(cx);
    }

    /// The sheet's empty list, or "Couldn't load" with a retry when the load failed.
    fn empty_or_error(&self, glyph: &str, title: &'static str, body: &'static str, cx: &mut Context<Self>) -> AnyElement {
        match self.error.clone() {
            Some(why) => ui::error_state(why, retry(cx, |this, cx| this.reload(cx)), cx),
            None => ui::empty_state(glyph, title, body, None, cx),
        }
    }

    fn likers_body(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx).clone();
        let Some(ids) = self.likers.clone() else {
            return slow_skeleton("likers-skel", window, cx, |cx| {
                div()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .children((0..6).map(|i| {
                        div().flex().flex_row().items_center().gap_3().child(skeleton(cx).size(px(44.)).rounded(radius::FULL)).child(
                            div().flex().flex_col().gap_2().child(skeleton(cx).w(px(90. + 17. * (i % 4) as f32)).h(px(12.))).child(skeleton(cx).w(px(70.)).h(px(10.))),
                        )
                    }))
                    .into_any_element()
            });
        };
        if ids.is_empty() {
            return self.empty_or_error("heart", "No likes yet", "", cx);
        }
        div()
            .id("likers-scroll")
            .max_h(px(360.))
            .overflow_y_scroll()
            .py_2()
            .children(ids.into_iter().map(|id| {
                let u = crate::classic::data::user(cx, id).clone();
                let go = cx.listener(move |this, _, _, cx| {
                    this.close(cx);
                    crate::classic::shell::open_profile(cx, id);
                });
                div()
                    .px_4()
                    .py_2()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(user_avatar(&u, 44., window, cx))
                    .child(
                        div()
                            .id(ElementId::NamedInteger("liker".into(), id))
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .cursor_pointer()
                            .on_click(go)
                            .child(username(&u, cx))
                            .child(div().type_style(Type::Body).text_color(t.text_secondary).truncate().child(u.name.clone())),
                    )
                    .when(id != 0, |d| d.child(follow_toggle(ElementId::NamedInteger("liker-follow".into(), id), id, false, false, true, cx)))
            }))
            .into_any_element()
    }

    fn options_body(&self, post: &mock::Post, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx).clone();
        let (p1, user) = (post.clone(), post.user);
        let row = |id: &'static str, label: &'static str, first: bool| {
            Pressable::new(id)
                .radius(px(0.))
                .w_full()
                .h(px(48.))
                .flex()
                .items_center()
                .justify_center()
                .when(!first, |d| d.border_t_1().border_color(t.border_subtle))
                .child(div().type_style(Type::Body).text_color(t.text).child(label))
        };
        div()
            .flex()
            .flex_col()
            .child(row("opt-post", "Go to post", true).on_click(cx.listener(move |this, _, _, cx| {
                this.close(cx);
                crate::classic::shell::open_post(cx, p1.clone());
            })))
            .child(row("opt-about", "About this account", false).on_click(cx.listener(move |this, _, _, cx| {
                this.close(cx);
                crate::classic::shell::open_profile(cx, user);
            })))
            .child(row("opt-cancel", "Cancel", false).on_click(cx.listener(|this, _, _, cx| this.close(cx))))
            .into_any_element()
    }
}

impl Render for Sheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let moving = self.appear.tick();
        motion::drive(window, moving);
        if self.is_closed() {
            return div().into_any_element();
        }
        let a = self.appear.value().clamp(0., 1.);
        let t = theme(cx).clone();
        if matches!(self.kind, SheetKind::Share(_)) && self.share_inputs.is_none() {
            let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
            let note = cx.new(|cx| InputState::new(window, cx).placeholder("Write a message…"));
            self._share_sub = Some(cx.subscribe(&query, |this, input, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.share_filter = input.read(cx).value().trim().to_lowercase();
                    cx.notify();
                }
            }));
            query.update(cx, |q, cx| q.focus(window, cx));
            self.share_inputs = Some((query, note));
        }
        let (title, body) = match &self.kind {
            SheetKind::Likers(_) => (Some("Likes"), self.likers_body(window, cx)),
            SheetKind::Options(p) => (None, self.options_body(&p.clone(), cx)),
            SheetKind::Share(p) => (Some("Share"), self.share_body(&p.clone(), window, cx)),
        };
        // While closing, clicks fall through to the view underneath.
        let open = !self.closing;
        div()
            .id("sheet")
            .absolute()
            .inset_0()
            .when(open, |d| d.occlude())
            .child(
                div()
                    .id("sheet-scrim")
                    .absolute()
                    .inset_0()
                    .bg(hsla(0., 0., 0., 0.65 * a))
                    .when(open, |d| d.on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.close(cx)))),
            )
            .child(
                div().absolute().inset_0().flex().items_center().justify_center().child(
                    div()
                        .id("sheet-card")
                        .relative()
                        .top(px((1. - a) * 16.))
                        .opacity(a)
                        .w(px(400.))
                        .flex()
                        .flex_col()
                        .map(|d| crate::classic::widgets::dialog_card(d, radius::LG, t.surface3, &t))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .when_some(title, |d, title| {
                            d.child(
                                div()
                                    .h(px(43.))
                                    .relative()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .border_b_1()
                                    .border_color(t.border)
                                    .child(div().type_style(Type::Body).font_weight(FontWeight::BOLD).text_color(t.text).child(title))
                                    .child(
                                        div()
                                            .absolute()
                                            .right(px(2.))
                                            .top(px(1.5))
                                            .child(IconButton::new("sheet-close", "x").side(22.).color(t.text).tooltip("Close").on_click(cx.listener(|this, _, _, cx| this.close(cx)))),
                                    ),
                            )
                        })
                        .child(body),
                ),
            )
            .into_any_element()
    }
}

struct HoverState {
    trigger: bool,
    card: bool,
    open: bool,
    profile: Option<crate::classic::data::ProfileData>,
    fade: Animated<f32>,
    _timer: Option<Task<()>>,
    _load: Option<Task<()>>,
}

/// Wraps a username: after ~500 ms of hover a profile card fades in below it (counts, Follow).
#[derive(IntoElement)]
pub struct HoverCard {
    id: ElementId,
    user: u64,
    child: AnyElement,
}

pub fn hover_card(id: impl Into<ElementId>, user: u64, child: impl IntoElement) -> HoverCard {
    HoverCard { id: id.into(), user, child: child.into_any_element() }
}

/// Name or card hover changed: open after 500 ms, close after a 150 ms grace so the pointer can
/// travel from the name onto the card.
fn hover_changed(state: &Entity<HoverState>, user: u64, trigger: bool, on: bool, cx: &mut App) {
    state.update(cx, |s, cx| {
        if trigger {
            s.trigger = on
        } else {
            s.card = on
        }
        let want = s.trigger || s.card;
        if want == s.open {
            s._timer = None;
            return;
        }
        let delay = if want { 500 } else { 150 };
        s._timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(delay)).await;
            this.update(cx, |s, cx| {
                s.open = want;
                s.fade.animate_to(if want { 1. } else { 0. });
                if want && s._load.is_none() {
                    let data = cx.global::<crate::classic::data::Data>().0.clone();
                    s._load = Some(cx.spawn(async move |this, cx| {
                        let p = cx.background_spawn(async move { data.profile(user) }).await;
                        this.update(cx, |s, cx| {
                            s.profile = p;
                            cx.notify();
                        })
                        .ok();
                    }));
                }
                cx.notify();
            })
            .ok();
        }));
    });
}

impl RenderOnce for HoverCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| HoverState {
            trigger: false,
            card: false,
            open: false,
            profile: None,
            fade: Animated::fade(0., Spring::SNAPPY),
            _timer: None,
            _load: None,
        });
        let (moving, a, profile) = state.update(cx, |s, _| (s.fade.tick(), s.fade.value(), s.profile.clone()));
        motion::drive(window, moving);
        let user = self.user;
        let (trig, card_state) = (state.clone(), state);
        let card = (a > 0.01).then(|| {
            let t = theme(cx).clone();
            let u = crate::classic::data::user(cx, user).clone();
            let stat = |n: Option<u64>, label: &'static str, cx: &App| {
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(match n {
                        Some(n) => div().type_style(Type::Body).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(mock::compact_count(n.min(u32::MAX as u64) as u32)).into_any_element(),
                        None => skeleton(cx).w(px(36.)).h(px(14.)).my(px(3.)).into_any_element(),
                    })
                    .child(div().type_style(Type::Body).text_color(t.text_secondary).child(label))
            };
            let counts = profile.as_ref().map(|p| (p.posts, p.followers, p.following));
            let follow = (user != 0).then(|| match &profile {
                Some(p) => follow_toggle(ElementId::NamedInteger("hc-follow".into(), user), user, p.you_follow, false, true, cx).w_full().into_any_element(),
                None => skeleton(cx).w_full().h(px(32.)).rounded(radius::MD).into_any_element(),
            });
            div().absolute().top(px(22.)).left(px(-8.)).child(
                deferred(
                    anchored().snap_to_window_with_margin(px(8.)).child(
                        div()
                            .id("hover-card")
                            .occlude()
                            .mt(px(6. - 6. * a))
                            .opacity(a)
                            .w(px(366.))
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .map(|d| crate::classic::widgets::dialog_card(d, radius::LG, t.surface2, &t))
                            .on_hover(move |h, _, cx| hover_changed(&card_state, user, false, *h, cx))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_3()
                                    .child(profile_link("hc-avatar", user, user_avatar(&u, 56., window, cx)))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .child(profile_link("hc-name", user, username(&u, cx)))
                                            .child(div().type_style(Type::Body).text_color(t.text_secondary).truncate().child(u.name.clone())),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .child(stat(counts.map(|c| c.0), "posts", cx))
                                    .child(stat(counts.map(|c| c.1), "followers", cx))
                                    .child(stat(counts.map(|c| c.2), "following", cx)),
                            )
                            .children(follow),
                    ),
                )
                .with_priority(2),
            )
        });
        div().id(self.id).relative().on_hover(move |h, _, cx| hover_changed(&trig, user, true, *h, cx)).child(self.child).children(card)
    }
}

/// A GIF / sticker comment's animation, 120 px tall; a grey box its size while it decodes.
pub fn comment_gif(c: &crate::classic::data::CommentData, cx: &mut App) -> Option<gpui_kit::AnyElement> {
    use gpui_kit::{IntoElement as _, Styled as _, StyledImage as _};
    let (url, aspect) = c.gif.clone()?;
    let (h, w) = (120f32, 120. * aspect.clamp(0.3, 3.));
    Some(match crate::classic::anim::get(&url, (w * 2.) as u32, cx) {
        // Instagram doesn't send the GIF's size: fit it in the box rather than stretch it.
        Some(img) => gpui_kit::img(gpui_kit::ImageSource::Render(img)).w(px(w)).h(px(h)).rounded(ui::radius::MD).object_fit(gpui_kit::ObjectFit::Contain).into_any_element(),
        None => div().w(px(w)).h(px(h)).rounded(ui::radius::MD).bg(theme(cx).surface3).into_any_element(),
    })
}

/// The small "About · Help · Privacy · Terms" footer (feed sidebar, profile). Each opens the repo page it names.
pub fn footer_links(id: &'static str) -> gpui_kit::Div {
    const REPO: &str = "https://github.com/3otxe/taqueria";
    let links = [("About", REPO.to_owned()), ("Help", format!("{REPO}/issues")), ("Privacy", format!("{REPO}#disclaimer")), ("Terms", format!("{REPO}/blob/main/LICENSE.md"))];
    div().flex().flex_row().items_center().gap_1().children(links.into_iter().enumerate().flat_map(move |(i, (label, url))| {
        let link = div()
            .id(ElementId::NamedInteger(id.into(), i as u64))
            .cursor_pointer()
            .hover(|d| d.underline())
            .on_click(move |_, _, cx| cx.open_url(&url))
            .child(label)
            .into_any_element();
        (i > 0).then(|| div().child("·").into_any_element()).into_iter().chain([link])
    }))
}
