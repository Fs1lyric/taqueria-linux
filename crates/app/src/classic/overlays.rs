//! Story viewer, command palette, and toasts.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use ui::px;
use gpui_kit::{
    AnyElement, AppContext as _, Bounds, Context, ElementId, Entity, EventEmitter, FocusHandle, ImageSource,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Point, Render, SharedString, StatefulInteractiveElement, Styled, Task, Window,
    base::input::{Input, InputEvent, InputState},
    StyledImage as _, div, img, linear_color_stop, linear_gradient, point, prelude::FluentBuilder, size,
};
use mock::Story;
use motion::{Animated, Spring};
use ui::{Type, TypeExt, icon, radius, theme};

use crate::classic::{
    data::user,
    images::{self, ImageKey},
    widgets::user_avatar,
};

/// release rules: flick above 0.4 px/ms or drag past 25% of the extent dismisses.
const FLICK_PX_PER_MS: f32 = 0.4;
const DISMISS_FRACTION: f32 = 0.25;
/// logarithmic rubber band for dragging the "wrong" way.
fn rubber_band(d: f32) -> f32 {
    if d <= 0.0 { 0.0 } else { (8.0 * ((d + 1.0).ln() - 2.0)).max(0.0) }
}

/// Tracks pointer position over time to estimate release velocity (px/ms).
#[derive(Default)]
struct Drag {
    start: Point<Pixels>,
    last: Point<Pixels>,
    last_at: Option<std::time::Instant>,
    velocity: Point<f32>,
    active: bool,
}

impl Drag {
    fn begin(&mut self, p: Point<Pixels>) {
        *self = Drag { start: p, last: p, last_at: Some(std::time::Instant::now()), velocity: point(0., 0.), active: true };
    }
    fn update(&mut self, p: Point<Pixels>) -> Point<f32> {
        let now = std::time::Instant::now();
        if let Some(t) = self.last_at {
            let ms = (now - t).as_secs_f32() * 1000.0;
            if ms > 0.5 {
                let v = point((p.x - self.last.x).as_f32() / ms, (p.y - self.last.y).as_f32() / ms);
                // Light smoothing so one jittery event doesn't decide the release.
                self.velocity = point(self.velocity.x * 0.3 + v.x * 0.7, self.velocity.y * 0.3 + v.y * 0.7);
            }
        }
        self.last = p;
        self.last_at = Some(now);
        point((p.x - self.start.x).as_f32(), (p.y - self.start.y).as_f32())
    }
}

// =================================================================================== story viewer

const SEGMENT_SECONDS: f32 = 5.0;
/// The shell's title bar stays above the viewer so the window controls keep working.
use crate::classic::shell::TITLE_H;
const PREVIEW_SCALE: f32 = 0.4;
/// Card edge to neighbour preview: room for a 48 px arrow with 16 px either side.
const PREVIEW_GAP: f32 = 80.;
/// Instagram moves between users over 650 ms cubic-bezier(.34,.84,.17,1): a critically damped ~0.4 s spring.
const RAIL: Spring = Spring::new(0.40, 1.0);
/// A press held longer than this is a pause, not a tap.
const HOLD_MS: u128 = 200;

/// Bounds of the user `o` slots from the centred one (fractional while the rail springs).
fn slot(c: Bounds<Pixels>, o: f32) -> Bounds<Pixels> {
    let (w, h) = (c.size.width.as_f32(), c.size.height.as_f32());
    let pw = w * PREVIEW_SCALE;
    let a = o.abs();
    let (gap, step) = (PREVIEW_GAP * ui::zoom::zoom(), 24. * ui::zoom::zoom());
    let (dx, s) = if a < 1.0 {
        ((w / 2. + gap + pw / 2.) * a, 1.0 + (PREVIEW_SCALE - 1.0) * a)
    } else {
        (w / 2. + gap + pw / 2. + (a - 1.0) * (pw + step), PREVIEW_SCALE)
    };
    let cx = c.origin.x.as_f32() + w / 2. + dx * o.signum();
    let cy = c.origin.y.as_f32() + h / 2.;
    // Already real pixels: ui::px would zoom them twice.
    let rpx = gpui_kit::px;
    Bounds::new(point(rpx(cx - w * s / 2.), rpx(cy - h * s / 2.)), size(rpx(w * s), rpx(h * s)))
}

fn story_age(seed: u64) -> String {
    format!("{}h", 1 + seed % 20)
}

/// Feed tray spacing, used to guess neighbours' avatars until the feed passes exact `origins`.
const TRAY_PITCH: f32 = 104.;

/// Avatar rect of user `i`: exact if known, else `origin` (user `start`) shifted along the tray.
fn origin_of(origins: &[Bounds<Pixels>], origin: Bounds<Pixels>, start: usize, i: usize) -> Bounds<Pixels> {
    origins.get(i).copied().unwrap_or_else(|| {
        let mut b = origin;
        b.origin.x += px((i as f32 - start as f32) * TRAY_PITCH);
        b
    })
}

/// Frames have no audio info yet (mock has none); the mute control and `m` key only show for audio.
fn frame_has_audio(_story: &Story, _segment: usize) -> bool {
    false
}

pub struct StoryViewer {
    stories: Arc<Vec<Story>>,
    index: usize,
    segment: usize,
    progress: f32,
    /// When closing started (the viewer is dropped at most 600 ms later).
    close_at: Option<Instant>,
    /// Measured bounds of the page under the title bar (last layout).
    page: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    /// The story video last started (so a failed start isn't retried every frame).
    video_tried: Option<String>,
    /// Avatar of user `start` in the tray; with `origins` (per user, optional) the zoom flies back
    /// to whichever user is showing on close.
    origin: Bounds<Pixels>,
    origins: Vec<Bounds<Pixels>>,
    start: usize,
    /// Last (user, frame) reported as seen.
    marked: Option<(usize, usize)>,
    frame: Animated<Bounds<Pixels>>,
    /// Card bounds painted last frame; the close flight starts here.
    shown: Bounds<Pixels>,
    scrim: Animated<f32>,
    drag_y: Animated<f32>,
    drag: Drag,
    down_at: Option<Instant>,
    /// Fractional user index the row of cards is centred on.
    rail: Animated<f32>,
    /// Per story, per segment; seeded from Instagram's `has_liked`.
    liked: Vec<Vec<bool>>,
    closing: bool,
    closed: bool,
    paused: bool,
    muted: bool,
    menu: bool,
    replying: bool,
    typing: bool,
    reply: Entity<InputState>,
    focus: FocusHandle,
    last_tick: Option<Instant>,
    _subs: Vec<gpui_kit::Subscription>,
}

impl StoryViewer {
    pub fn new(ev: crate::classic::feed::OpenStory, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut frame = Animated::new(ev.origin, Spring::SMOOTH);
        frame.animate_to(Self::target_in(None, window));
        let mut scrim = Animated::fade(0.0, Spring::QUICK);
        scrim.animate_to(1.0);
        let reply = cx.new(|cx| InputState::new(window, cx));
        let sub = cx.subscribe_in(&reply, window, |this: &mut Self, input, ev: &InputEvent, window, cx| {
            match ev {
                InputEvent::Focus => this.replying = true,
                InputEvent::Blur => this.replying = false,
                InputEvent::Change => this.typing = !input.read(cx).value().is_empty(),
                InputEvent::PressEnter { .. } => this.send_reply(window, cx),
            }
            cx.notify();
        });
        let segment = ev.segment.min(ev.stories.get(ev.index).map_or(0, |s| s.segments.len().saturating_sub(1)));
        Self {
            liked: ev.stories.iter().map(|s| (0..s.segments.len()).map(|i| s.liked.get(i).copied().unwrap_or(false)).collect()).collect(),
            rail: Animated::new(ev.index as f32, RAIL),
            stories: ev.stories,
            index: ev.index,
            segment,
            progress: 0.0,
            video_tried: None,
            close_at: None,
            page: Default::default(),
            origin: ev.origin,
            origins: ev.origins.clone(),
            start: ev.index,
            marked: None,
            frame,
            shown: ev.origin,
            scrim,
            drag_y: Animated::new(0.0, Spring::SMOOTH),
            drag: Drag::default(),
            down_at: None,
            closing: false,
            closed: false,
            paused: false,
            muted: false,
            menu: false,
            replying: false,
            typing: false,
            reply,
            focus,
            last_tick: None,
            _subs: vec![sub],
        }
    }

    /// Centred card: 96% of the page under the title bar, 9:16. Uses the page's measured bounds
    /// (`viewport_size` can disagree with layout under Windows display scaling); the viewport
    /// only before the first layout.
    fn target_in(page: Option<Bounds<Pixels>>, window: &Window) -> Bounds<Pixels> {
        let page = page.unwrap_or_else(|| {
            let vp = window.viewport_size();
            Bounds::new(point(px(0.), px(TITLE_H)), size(vp.width, (vp.height - px(TITLE_H)).max(px(320.))))
        });
        // Fills the page, up to a size that grows with Ctrl +/- zoom.
        let h = (page.size.height * 0.96).min(page.size.width * (16.0 / 9.0) * 0.96).min(px(860.));
        let w = h * (9.0 / 16.0);
        Bounds::new(point(page.origin.x + (page.size.width - w) / 2., page.origin.y + (page.size.height - h) / 2.), size(w, h))
    }

    fn target(&self, window: &Window) -> Bounds<Pixels> {
        Self::target_in(self.page.get(), window)
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Exact avatar rect of every user in the tray (index-aligned with `stories`), so open and close
    /// fly to the right avatar even after moving between users.
    /// Send the reply box's text to this frame's author (it lands in your DMs with them).
    fn send_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.reply.read(cx).value().trim().to_string();
        let Some(story) = self.stories.get(self.index).cloned().filter(|_| !text.is_empty()) else { return };
        let segment = self.segment;
        self.reply.update(cx, |s, cx| s.set_value("", window, cx));
        self.typing = false;
        let data = cx.global::<crate::classic::data::Data>().0.clone();
        cx.spawn(async move |_, cx| {
            let (t, s) = (text.clone(), story.clone());
            let result = cx.background_spawn(async move { data.story_reply(&s, segment, &t) }).await;
            cx.update(|cx| match result {
                Ok(()) => crate::classic::shell::toast(cx, "Reply sent", "", 0),
                Err(e) => {
                    eprintln!("[action] story reply: {e}");
                    crate::classic::shell::toast(cx, "Couldn't send reply", format!("\u{201C}{text}\u{201D}"), 3);
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Like or unlike the frame on screen; undone if Instagram refuses.
    fn toggle_story_like(&mut self, cx: &mut Context<Self>) {
        let (ix, segment) = (self.index, self.segment);
        let Some(slot) = self.liked.get_mut(ix).and_then(|l| l.get_mut(segment)) else { return };
        let on = !*slot;
        *slot = on;
        let Some(story) = self.stories.get(ix).cloned() else { return };
        let data = cx.global::<crate::classic::data::Data>().0.clone();
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { data.set_story_like(&story, segment, on) }).await;
            if let Err(e) = result {
                eprintln!("[action] story like: {e}");
                this.update(cx, |v, cx| {
                    if let Some(s) = v.liked.get_mut(ix).and_then(|l| l.get_mut(segment)) {
                        *s = !on;
                    }
                    crate::classic::shell::toast(cx, "Couldn't like story", "Try again in a moment.", 3);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        crate::classic::media::stop(cx);
        self.closing = true;
        self.close_at = Some(Instant::now());
        self.menu = false;
        // Fold the drag offset into the frame so the return flight starts where the card is.
        let mut b = self.shown;
        b.origin.y += gpui_kit::px(self.drag_y.value());
        self.frame.snap(b);
        // Dismiss is quicker than open and fades out on the way, so nothing lingers on the avatar.
        self.frame.set_spring(Spring::SNAPPY);
        self.scrim.set_spring(Spring::SNAPPY);
        self.frame.animate_to(origin_of(&self.origins, self.origin, self.start, self.index));
        self.drag_y.snap(0.0);
        self.scrim.animate_to(0.0);
        cx.notify();
    }

    fn is_paused(&self) -> bool {
        // drag.active covers press-and-hold.
        self.paused || self.menu || self.replying || self.drag.active
    }

    fn go_user(&mut self, i: usize, cx: &mut Context<Self>) {
        crate::classic::media::stop(cx);
        self.index = i;
        self.segment = 0;
        self.progress = 0.0;
        self.menu = false;
        self.rail.animate_to(i as f32);
        cx.notify();
    }

    fn step(&mut self, dir: i32, cx: &mut Context<Self>) {
        crate::classic::media::stop(cx);
        let segs = self.stories[self.index].segments.len();
        let next = self.segment as i32 + dir;
        if next >= 0 && (next as usize) < segs {
            self.segment = next as usize;
        } else if dir > 0 && self.index + 1 < self.stories.len() {
            return self.go_user(self.index + 1, cx);
        } else if dir < 0 && self.index > 0 {
            return self.go_user(self.index - 1, cx);
        } else if dir > 0 {
            return self.close(cx);
        }
        self.progress = 0.0;
        cx.notify();
    }

    fn toggle_pause(&mut self, cx: &mut Context<Self>) {
        self.paused = !self.paused;
        cx.notify();
    }

    fn on_key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.replying {
            return; // typing in the reply pill
        }
        match e.keystroke.key.as_str() {
            "left" => self.step(-1, cx),
            "right" => self.step(1, cx),
            "up" if self.index > 0 => self.go_user(self.index - 1, cx),
            "down" if self.index + 1 < self.stories.len() => self.go_user(self.index + 1, cx),
            "space" => self.toggle_pause(cx),
            "m" if frame_has_audio(&self.stories[self.index], self.segment) => {
                self.muted = !self.muted;
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn on_down(&mut self, e: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.closing || self.menu {
            return; // the page handler closes the menu
        }
        self.drag.begin(e.position);
        self.down_at = Some(Instant::now());
        cx.notify();
    }

    fn on_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.drag.active || e.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let d = self.drag.update(e.position);
        // Down follows the pointer; up resists with log curve.
        let y = if d.y >= 0.0 { d.y } else { -rubber_band(-d.y) };
        self.drag_y.snap(y);
        cx.notify();
    }

    fn on_up(&mut self, e: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.drag.active {
            return;
        }
        self.drag.active = false;
        let held = self.down_at.take().is_some_and(|t| t.elapsed().as_millis() > HOLD_MS);
        let dx = (e.position.x - self.drag.start.x).as_f32();
        let moved = (e.position.y - self.drag.start.y).as_f32();
        let b = self.shown;
        if moved.abs() < 4.0 && dx.abs() < 4.0 {
            self.drag_y.snap(0.0);
            if held {
                return cx.notify(); // hold released: resume
            }
            // Tap zones: left 20% back, the rest forward.
            let back = (e.position.x - b.origin.x).as_f32() < b.size.width.as_f32() * 0.2;
            return self.step(if back { -1 } else { 1 }, cx);
        }
        if self.drag.velocity.y > FLICK_PX_PER_MS || moved > b.size.height.as_f32() * DISMISS_FRACTION {
            self.close(cx);
        } else {
            // Spring back, seeded with the release velocity (px/ms → px/s).
            self.drag_y.set_velocity(self.drag.velocity.y * 1000.0);
            self.drag_y.animate_to(0.0);
            cx.notify();
        }
    }

    /// A neighbour user at 0.4 scale: dimmed first frame with the ringed avatar, name and age centred.
    fn preview(&self, i: usize, b: Bounds<Pixels>, alpha: f32, image_size: (f32, f32), window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let story = &self.stories[i];
        let u = user(cx, story.user).clone();
        let seed = story.segments[0];
        let seen = crate::classic::data::story_seen(cx, story.user, story.seen);
        let image = images::get(ImageKey::new(seed, image_size.0, image_size.1, window.scale_factor()), cx);
        // Overlay and label fade in as a card leaves the centre.
        let label = (i as f32 - self.rail.value()).abs().min(1.0);
        div()
            .id(ElementId::NamedInteger("story-preview".into(), i as u64))
            .absolute()
            .left(b.origin.x)
            .top(b.origin.y)
            .w(b.size.width)
            .h(b.size.height)
            .rounded(px(16.))
            .overflow_hidden()
            .bg(gpui_kit::black())
            .cursor_pointer()
            .opacity(alpha)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.go_user(i, cx);
            }))
            // overflow_hidden clips to a rectangle, so the image carries the radius itself.
            .when_some(image, |d, im| d.child(img(ImageSource::Render(im)).size_full().rounded(px(16.)).object_fit(gpui_kit::ObjectFit::Cover)))
            .child(div().absolute().inset_0().rounded(px(16.)).bg(gpui_kit::hsla(0., 0., 0., if seen { 0.7 } else { 0.4 })).opacity(label))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .opacity(label)
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .child(ui::story_ring_close(user_avatar(&u, 56., window, cx), 56., seen, crate::classic::feed::close_story(cx, u.id), theme(cx).bg_app, cx))
                    .child(div().mt_1().type_style(Type::BodyStrong).text_color(gpui_kit::white()).child(u.username.clone()))
                    .child(div().type_style(Type::Callout).text_color(gpui_kit::hsla(0., 0., 1., 0.6)).child(story_age(seed))),
            )
            .into_any_element()
    }
}

impl Render for StoryViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let dt = self.last_tick.map_or(0.0, |t| (now - t).as_secs_f32().min(0.05)) * motion::time_scale();
        self.last_tick = Some(now);
        let settling = self.frame.tick() | self.scrim.tick() | self.drag_y.tick() | self.rail.tick();
        let timed_out = self.close_at.is_some_and(|t| t.elapsed().as_millis() > 600);
        if self.closing && (!settling || timed_out) && !self.closed {
            self.closed = true;
            // Let the parent drop us. A refresh while drawing is ignored, so ask after this frame.
            crate::classic::shell::overlay_done(cx);
        }
        let playing = !self.closing && !self.is_paused() && self.frame.is_settled();
        // A video frame: plays with sound, pauses with the viewer, and sets the segment's length.
        let video = self.stories.get(self.index).and_then(|s| s.videos.get(self.segment).cloned().flatten());
        let vkey = self.stories.get(self.index).map(|s| format!("story-{}-{}", s.user, self.segment)).unwrap_or_default();
        if let Some(url) = &video
            && !self.closing
            && self.video_tried.as_deref() != Some(vkey.as_str())
        {
            self.video_tried = Some(vkey.clone());
            let size = self.target(window).size;
            crate::classic::media::toggle_video(cx, &vkey, url, size.width.as_f32() / ui::zoom::zoom(), size.height.as_f32() / ui::zoom::zoom(), false);
        }
        let video_live = video.is_some() && crate::classic::media::is_current(cx, &vkey);
        if video_live {
            crate::classic::media::set_paused(cx, &vkey, !playing);
        }
        if playing {
            match crate::classic::media::progress(cx, &vkey).filter(|_| video_live) {
                Some((pos, dur)) if dur > 0 => {
                    self.progress = pos as f32 / dur as f32;
                    if crate::classic::media::ended(cx, &vkey) || self.progress >= 0.999 {
                        self.step(1, cx);
                    }
                }
                // Loading a video: hold at 0 instead of running the 5 s photo timer.
                Some(_) => {}
                None => {
                    self.progress += dt / SEGMENT_SECONDS;
                    if self.progress >= 1.0 {
                        self.step(1, cx);
                    }
                }
            }
        }
        // Progress needs every frame while playing; paused (and settled) the viewer goes idle.
        // Keep frames coming while closing so the timeout fallback always gets to run.
        motion::drive(window, !self.closed && (playing || settling || self.closing));
        if self.closed {
            return div().id("story-viewer");
        }

        let t = theme(cx).clone();
        let white = gpui_kit::white();
        let dim = |a: f32| gpui_kit::hsla(0., 0., 1., a);
        let target = self.target(window);
        let rail = self.rail.value();
        let open = self.scrim.value();
        let drag = self.drag_y.value();
        let fade = open * (1.0 - (drag.max(0.0) / 600.0).min(0.6));
        let offset = self.index as f32 - rail;
        // Card chrome belongs to the centred user; it fades while a neighbour grows into place.
        let chrome = open * (1.0 - offset.abs()).max(0.0);
        let mut main = if self.frame.is_settled() && !self.closing { slot(target, offset) } else { self.frame.value() };
        if !self.closing {
            self.shown = main;
        }
        main.origin.y += gpui_kit::px(drag);

        let n = self.stories.len();
        let psize = (target.size.width.as_f32() * PREVIEW_SCALE, target.size.height.as_f32() * PREVIEW_SCALE);
        let lo = (rail - 3.0).ceil().max(0.0) as usize;
        let hi = ((rail + 3.0).floor() as usize).min(n - 1);
        let mut previews = Vec::new();
        for i in (lo..=hi).filter(|&i| i != self.index) {
            // Up to two neighbours each side; the third fades out at the edge.
            let alpha = fade * (3.0 - (i as f32 - rail).abs()).clamp(0.0, 1.0);
            if alpha > 0.01 {
                previews.push(self.preview(i, slot(target, i as f32 - rail), alpha, psize, window, cx));
            }
        }

        // Report each frame once it's on screen; already-seen reels (and highlights) aren't re-sent.
        if !self.closing && self.marked != Some((self.index, self.segment)) {
            self.marked = Some((self.index, self.segment));
            let story = &self.stories[self.index];
            if !story.seen {
                crate::classic::data::mark_story_seen(cx, story, self.segment);
            }
        }
        let story = &self.stories[self.index];
        let u = user(cx, story.user).clone();
        let seed = story.segments[self.segment];
        let segs = story.segments.len();
        let liked = self.liked.get(self.index).and_then(|l| l.get(self.segment)).copied().unwrap_or(false);
        // Generate once at the final size; the zoom just scales that texture.
        let key = ImageKey::new(seed, target.size.width.as_f32(), target.size.height.as_f32(), window.scale_factor());
        let image = images::get(key, cx);
        // Warm the next frame and the neighbours' first frames so tapping through never waits on a download.
        let ahead = [story.segments.get(self.segment + 1).copied(), self.stories.get(self.index + 1).and_then(|s| s.segments.first().copied()), self.index.checked_sub(1).and_then(|i| self.stories.get(i)).and_then(|s| s.segments.first().copied())];
        for s in ahead.into_iter().flatten() {
            images::get(ImageKey::new(s, target.size.width.as_f32(), target.size.height.as_f32(), window.scale_factor()), cx);
        }
        // A playing video frame replaces the still.
        let image = crate::classic::media::frame(window, cx, &format!("story-{}-{}", story.user, self.segment)).or(image);
        // Round as the avatar it zooms out of, square-ish (8 px) once open.
        let corner = px(8.0) + gpui_kit::px((1.0 - open) * main.size.width.min(main.size.height).as_f32() / 2.);
        let has_prev = self.index > 0 || self.segment > 0;
        let has_next = self.index + 1 < n || self.segment + 1 < segs;
        let mid_y = main.origin.y + main.size.height / 2. - px(24.);
        // 48 px hit area with a light 32 px chevron disc, outside the card.
        let arrow = |id: &'static str, glyph: &'static str| {
            div()
                .id(id)
                .size(px(48.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .opacity(chrome * fade)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .size(px(32.))
                        .rounded(radius::FULL)
                        .bg(gpui_kit::hsla(0., 0., 0.98, 0.9))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(glyph, 20., gpui_kit::hsla(0., 0., 0.1, 1.))),
                )
        };
        let header_btn = |id: &'static str, glyph: &'static str, side: f32| {
            div()
                .id(id)
                .size(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(icon(glyph, side, white))
        };

        let header = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .pt(px(20.))
            .px(px(16.))
            .pb(px(32.))
            .opacity(chrome)
            .bg(linear_gradient(180., linear_color_stop(gpui_kit::rgba(0x262626cc), 0.), linear_color_stop(gpui_kit::transparent_black(), 1.)))
            .flex()
            .flex_col()
            .gap_3()
            .child(div().flex().flex_row().gap(px(2.)).children((0..segs).map(|i| {
                let fill = if i < self.segment { 1.0 } else if i == self.segment { self.progress.clamp(0.0, 1.0) } else { 0.0 };
                div().flex_1().h(px(2.)).rounded(px(2.)).bg(dim(0.35)).child(div().h_full().w(gpui_kit::relative(fill)).rounded(px(2.)).bg(white))
            })))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(crate::classic::widgets::profile_link("story-avatar", u.id, user_avatar(&u, 32., window, cx)))
                    .child(crate::classic::widgets::profile_link("story-user", u.id, div().type_style(Type::BodyStrong).text_color(white).child(u.username.clone())))
                    .child(div().type_style(Type::Callout).text_color(dim(0.6)).child(story_age(seed)))
                    .child(div().flex_1())
                    .when(frame_has_audio(story, self.segment), |d| {
                        d.child(header_btn("story-mute", if self.muted { "volume-x" } else { "volume-2" }, 20.).on_click(cx.listener(|this, _, _, cx| {
                            this.muted = !this.muted;
                            cx.notify();
                        })))
                    })
                    .child(header_btn("story-pause", if self.paused { "play" } else { "pause" }, 16.).on_click(cx.listener(|this, _, _, cx| this.toggle_pause(cx))))
                    .child(header_btn("story-more", "ellipsis", 20.).on_click(cx.listener(|this, _, _, cx| {
                        this.menu = !this.menu;
                        cx.notify();
                    }))),
            );

        // Placeholder menu: every row just closes it. Fades and drops 6 px in; stays mounted while fading out.
        let menu_p = crate::classic::widgets::spring_to("story-menu", 0., if self.menu { 1. } else { 0. }, Spring::SNAPPY, true, window, cx);
        let menu = div()
            .absolute()
            .top(px(64. - 6. * (1. - menu_p)))
            .right(px(16.))
            .opacity(menu_p)
            .w(px(200.))
            .py_1()
            .map(|d| crate::classic::widgets::dialog_card(d, radius::LG, t.surface3, &t))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(["Report", "Not interested", "Cancel"].map(|label| {
                // Pressable: the hover tint eases in and out.
                ui::Pressable::new(label)
                    .mx_1()
                    .px_3()
                    .py_2()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.menu = false;
                        cx.notify();
                    }))
                    .child(div().relative().type_style(Type::Body).text_color(if label == "Report" { t.danger } else { t.text }).child(label))
            }));

        // Keyed by (story, liked): each toggle pops from a fresh spring, like the feed's like button.
        let heart_key = ElementId::NamedInteger(if liked { "story-heart-on".into() } else { "story-heart-off".into() }, self.index as u64);
        let heart = crate::classic::widgets::spring_to(heart_key, if liked { 0.6 } else { 0.85 }, 1., Spring::BOUNCY, false, window, cx);
        let send_p = crate::classic::widgets::spring_to("story-send-p", 0., if self.typing { 1. } else { 0. }, Spring::SNAPPY, true, window, cx);
        let reply_bar = div()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .h(px(150.))
            .px_4()
            .pb_4()
            .opacity(chrome)
            .bg(linear_gradient(0., linear_color_stop(gpui_kit::hsla(0., 0., 0., 0.6), 0.), linear_color_stop(gpui_kit::transparent_black(), 1.)))
            .flex()
            .flex_row()
            .items_end()
            .child(
                div()
                    .w_full()
                    .h(px(44.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_4()
                    // Typing or tapping here must never start a drag or a tap-zone step.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .h_full()
                            .rounded(px(22.))
                            .border_1()
                            .border_color(dim(0.6))
                            .px_4()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().type_style(Type::Body).text_color(white).child(Input::new(&self.reply)))
                            // Placeholder and Send cross-fade on the same spring; both stay mounted while fading.
                            .when(send_p < 0.99, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .opacity(1. - send_p)
                                        .left(px(17.))
                                        .top_0()
                                        .bottom_0()
                                        .flex()
                                        .items_center()
                                        .type_style(Type::Body)
                                        .text_color(dim(0.8))
                                        .child(format!("Reply to {}…", u.username)),
                                )
                            })
                            .when(send_p > 0.01, |d| {
                                d.child(
                                    div()
                                        .id("story-send")
                                        .opacity(send_p)
                                        .when(self.typing, |d| d.cursor_pointer().on_click(cx.listener(|this, _, window, cx| this.send_reply(window, cx))))
                                        .type_style(Type::BodyStrong)
                                        .text_color(white)
                                        .child("Send"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id("story-like")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_story_like(cx)))
                            // Fixed 24 px slot so the pop doesn't shift the share icon.
                            .size(px(24.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(if liked { "heart-fill" } else { "heart" }, 24. * heart, if liked { t.heart } else { white })),
                    )
                    .child(div().id("story-share").cursor_pointer().child(icon("send", 24., white))),
            );

        div()
            .id("story-viewer")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .absolute()
            .size_full()
            .child(
                div()
                    .id("story-page")
                    .absolute()
                    .top(px(TITLE_H))
                    .left_0()
                    .right_0()
                    .bottom_0()
                    // Clicks reach the app again the moment you dismiss.
                    .when(!self.closing, |d| d.occlude())
                    .bg(gpui_kit::rgb(0x1A1A1A))
                    .opacity(fade)
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, window, cx| {
                        window.focus(&this.focus, cx);
                        if this.menu {
                            this.menu = false;
                            cx.notify();
                        } else if !this.shown.contains(&e.position) {
                            // The backdrop beside the card dismisses, like Instagram.
                            this.close(cx);
                        }
                    }))
                    .on_mouse_move(cx.listener(Self::on_move))
                    .on_mouse_up(MouseButton::Left, cx.listener(Self::on_up))
                    .child({
                        let page = self.page.clone();
                        gpui_kit::canvas(move |bounds, window, _| {
                            if page.get() != Some(bounds) {
                                page.set(Some(bounds));
                                window.refresh();
                            }
                        }, |_, _, _, _| {})
                        .size_full()
                    }),
            )
            .children(previews)
            .child(
                div()
                    .id("story-card")
                    .absolute()
                    .left(main.origin.x)
                    .top(main.origin.y)
                    .w(main.size.width)
                    .h(main.size.height)
                    .rounded(corner)
                    .overflow_hidden()
                    .when(self.closing, |d| d.opacity(open * open))
                    .bg(gpui_kit::black())
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::on_down))
                    .when_some(image, |d, im| d.child(img(ImageSource::Render(im)).size_full().object_fit(gpui_kit::ObjectFit::Cover)))
                    .child(header)
                    .child(reply_bar)
                    .when(menu_p > 0.01, |d| d.child(menu)),
            )
            .when(has_prev, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(main.origin.x - px(64.))
                        .top(mid_y)
                        .child(arrow("story-prev", "chevron-left").on_click(cx.listener(|this, _, _, cx| this.step(-1, cx)))),
                )
            })
            .when(has_next, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(main.origin.x + main.size.width + px(16.))
                        .top(mid_y)
                        .child(arrow("story-next", "chevron-right").on_click(cx.listener(|this, _, _, cx| this.step(1, cx)))),
                )
            })
            .child(
                div()
                    .id("story-close")
                    .absolute()
                    .top(px(TITLE_H + 12.))
                    .right(px(16.))
                    .p_2()
                    .cursor_pointer()
                    .opacity(fade)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
                    .child(icon("x", 28., white)),
            )
    }
}

// =================================================================================== palette

pub enum PaletteEvent {
    OpenThread(u64),
    /// An action from [`COMMANDS`], by index.
    Run(usize),
    Dismiss,
}

/// What Ctrl K can do besides finding people: (title, icon, shortcut). The shell runs them by index.
pub const COMMANDS: [(&str, &str, &str); 14] = [
    ("Go to Home", "house", ""),
    ("Go to Explore", "compass", ""),
    ("Go to Reels", "clapperboard", ""),
    ("Go to Messages", "send", ""),
    ("Go to Notifications", "heart", "N"),
    ("Go to your profile", "user", ""),
    ("Go to Settings", "settings", ""),
    ("New message", "square-pen", ""),
    ("Refresh the feed", "refresh-cw", "Ctrl+R"),
    ("Switch appearance", "moon", "Ctrl+Shift+L"),
    ("Keyboard shortcuts", "keyboard", "F1"),
    ("Turn game mode on or off", "gamepad-2", ""),
    ("Turn calm feed on or off", "leaf", ""),
    ("Switch to the new interface", "square", ""),
];

#[derive(Clone)]
struct Hit {
    title: SharedString,
    subtitle: SharedString,
    user: u64,
    event_thread: Option<u64>,
    /// An action instead of a person: index into [`COMMANDS`].
    cmd: Option<usize>,
}

/// Actions whose title has every word of `q` (all of them for an empty `q`).
fn command_hits(q: &str) -> Vec<Hit> {
    let q = q.to_lowercase();
    COMMANDS
        .iter()
        .enumerate()
        .filter(|(_, (title, ..))| q.split_whitespace().all(|w| title.to_lowercase().contains(w)))
        .map(|(i, (title, _, keys))| Hit { title: (*title).into(), subtitle: (*keys).into(), user: 0, event_thread: None, cmd: Some(i) })
        .collect()
}

const PALETTE_W: f32 = 600.;
const HIT_H: f32 = 52.;

pub struct Palette {
    input: Entity<InputState>,
    hits: Vec<Hit>,
    selected: usize,
    highlight: Animated<Pixels>,
    appear: Animated<f32>,
    closing: bool,
    /// Live search in flight (debounce + request); replacing it cancels the previous one.
    searching: Option<Task<()>>,
    _subs: Vec<gpui_kit::Subscription>,
}

impl EventEmitter<PaletteEvent> for Palette {}

impl Palette {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search people, conversations and actions"));
        input.update(cx, |i, cx| i.focus(window, cx));
        let sub = cx.subscribe(&input, |this, input, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                let q = input.read(cx).value().to_string();
                this.search(&q, cx);
            }
        });
        let mut appear = Animated::fade(0.0, Spring::SNAPPY);
        appear.animate_to(1.0);
        let mut this = Self { input, hits: Vec::new(), selected: 0, highlight: Animated::new(px(0.), Spring::SNAPPY), appear, closing: false, searching: None, _subs: vec![sub] };
        this.search("", cx);
        this
    }

    /// Fade and rise out; the shell drops the palette once `is_closed`.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.closing = true;
        self.appear.animate_to(0.0);
        cx.notify();
    }

    pub fn is_closed(&self) -> bool {
        self.closing && self.appear.is_settled()
    }

    fn set_hits(&mut self, hits: Vec<Hit>, cx: &mut Context<Self>) {
        self.hits = hits;
        self.selected = 0;
        self.highlight.animate_to(px(0.));
        cx.notify();
    }

    fn search(&mut self, q: &str, cx: &mut Context<Self>) {
        self.search_live(q.trim().to_owned(), cx);
    }

    /// Instagram's people search, 200 ms after the last keystroke, on a worker.
    fn search_live(&mut self, q: String, cx: &mut Context<Self>) {
        let commands = command_hits(&q);
        if q.is_empty() {
            self.searching = None;
            return self.set_hits(commands, cx);
        }
        // Matching actions show at once; people join them when the search lands.
        self.set_hits(commands.clone(), cx);
        let source = cx.global::<crate::classic::data::Data>().0.clone();
        self.searching = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            let ids = cx.background_executor().spawn(async move { source.search_users(&q) }).await;
            this.update(cx, |this, cx| {
                crate::classic::data::refresh_users(cx);
                let mut hits = commands;
                hits.truncate(4);
                hits.extend(ids.into_iter().take(8).map(|id| {
                    let u = user(cx, id);
                    Hit { title: u.name.clone().into(), subtitle: format!("@{}", u.username).into(), user: id, event_thread: None, cmd: None }
                }));
                this.searching = None;
                this.set_hits(hits, cx);
            })
            .ok();
        }));
        cx.notify();
    }

    fn move_selection(&mut self, d: i32, cx: &mut Context<Self>) {
        if self.hits.is_empty() {
            return;
        }
        self.selected = (self.selected as i32 + d).rem_euclid(self.hits.len() as i32) as usize;
        self.highlight.animate_to(px(self.selected as f32 * HIT_H));
        cx.notify();
    }

    /// Their conversation if there is one (asked on a worker), else their profile.
    fn choose(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(h) = self.hits.get(ix).cloned() else { return };
        if self.closing {
            return;
        }
        if let Some(c) = h.cmd {
            cx.emit(PaletteEvent::Run(c));
            return self.close(cx);
        }
        let source = cx.global::<crate::classic::data::Data>().0.clone();
        cx.spawn(async move |this, cx| {
            let user = h.user;
            let thread = cx.background_executor().spawn(async move { source.thread_for_user(user) }).await.or(h.event_thread);
            this.update(cx, |this, cx| {
                match thread {
                    Some(t) => cx.emit(PaletteEvent::OpenThread(t)),
                    // No conversation: their profile (shell::open_profile, so no new event variant).
                    None => {
                        crate::classic::shell::open_profile(cx, user);
                        cx.emit(PaletteEvent::Dismiss);
                    }
                }
                this.close(cx);
            })
            .ok();
        })
        .detach();
    }

    fn dismiss(&mut self, cx: &mut Context<Self>) {
        if !self.closing {
            cx.emit(PaletteEvent::Dismiss);
            self.close(cx);
        }
    }

    fn on_key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        match e.keystroke.key.as_str() {
            "down" => self.move_selection(1, cx),
            "up" => self.move_selection(-1, cx),
            "enter" => self.choose(self.selected, cx),
            "escape" => self.dismiss(cx),
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let moving = self.highlight.tick() | self.appear.tick();
        motion::drive(window, moving);
        let t = theme(cx).clone();
        let a = self.appear.value();
        // No element scale in GPUI: "scale .96 → 1" is width + a small drop, plus opacity.
        let w = PALETTE_W * (0.96 + 0.04 * a);
        let hl = self.highlight.value();
        div()
            .id("palette-layer")
            .absolute()
            .size_full()
            // Fading out it no longer blocks the app underneath.
            .when(!self.closing, |d| d.occlude().on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.dismiss(cx))))
            .child(div().absolute().size_full().bg(t.scrim).opacity(0.5 * a))
            .child(
                div()
                    .id("palette")
                    .absolute()
                    .top(px(96. - 8. * (1. - a)))
                    .left(gpui_kit::relative(0.5))
                    .ml(px(-w / 2.))
                    .w(px(w))
                    .opacity(a)
                    .map(|d| crate::classic::widgets::dialog_card(d, radius::LG, t.surface3, &t))
                    .overflow_hidden()
                    .capture_key_down(cx.listener(Self::on_key))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .h(px(52.))
                            .px_4()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .border_b_1()
                            .border_color(t.border_subtle)
                            .child(icon("search", 18., t.text_tertiary))
                            .child(div().flex_1().type_style(Type::Body).text_color(t.text).child(Input::new(&self.input))),
                    )
                    .child(
                        div()
                            .p_2()
                            .relative()
                            .when(!self.hits.is_empty(), |d| {
                                d.child(div().absolute().left(px(8.)).right(px(8.)).top(px(8.) + hl).h(px(HIT_H)).rounded(radius::MD).bg(t.overlay_press))
                            })
                            .children(self.hits.iter().enumerate().map(|(i, h)| {
                                let face = match h.cmd {
                                    Some(c) => div().size(px(32.)).rounded(radius::MD).bg(t.surface4).flex().items_center().justify_center().child(icon(COMMANDS[c].1, 16., t.text)).into_any_element(),
                                    None => user_avatar(&user(cx, h.user).clone(), 32., window, cx).into_any_element(),
                                };
                                div()
                                    .id(ElementId::NamedInteger("hit".into(), i as u64))
                                    .h(px(HIT_H))
                                    .px_3()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_3()
                                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                        if this.selected != i {
                                            this.selected = i;
                                            this.highlight.animate_to(px(i as f32 * HIT_H));
                                            cx.notify();
                                        }
                                    }))
                                    .on_click(cx.listener(move |this, _, _, cx| this.choose(i, cx)))
                                    .child(face)
                                    .map(|d| match h.cmd {
                                        // An action: its name, and its shortcut on the right.
                                        Some(_) => d
                                            .child(div().flex_1().type_style(Type::BodyStrong).text_color(t.text).child(h.title.clone()))
                                            .when(!h.subtitle.is_empty(), |d| d.child(div().px(px(8.)).py(px(2.)).rounded(radius::SM).bg(t.surface2).type_style(Type::CalloutStrong).text_color(t.text_secondary).child(h.subtitle.clone()))),
                                        None => d.child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .child(div().type_style(Type::BodyStrong).text_color(t.text).child(h.title.clone()))
                                                .child(div().type_style(Type::Callout).text_color(t.text_secondary).child(h.subtitle.clone())),
                                        ),
                                    })
                            }))
                            .when(self.hits.is_empty(), |d| {
                                let empty_q = self.input.read(cx).value().trim().is_empty();
                                let msg = if self.searching.is_some() { "Searching…" } else if empty_q { "Search for people." } else { "No people, conversations or actions match." };
                                d.child(div().h(px(64.)).flex().items_center().justify_center().type_style(Type::Callout).text_color(t.text_secondary).child(msg))
                            }),
                    ),
            )
    }
}

// =================================================================================== toasts

const TOAST_W: f32 = 356.;
const TOAST_H: f32 = 64.;
const TOAST_GAP: f32 = 12.;

struct Toast {
    id: u64,
    title: SharedString,
    body: SharedString,
    kind: usize,
    /// A button on the toast ("Retry"): its label and what it does.
    action: Option<(SharedString, std::rc::Rc<dyn Fn(&mut gpui_kit::App)>)>,
    /// Clicking the toast itself (a new message opens its chat).
    open: Option<std::rc::Rc<dyn Fn(&mut gpui_kit::App)>>,
    /// Whose profile picture to show instead of the icon (a new message's sender).
    face: Option<u64>,
    y: Animated<f32>,
    x: Animated<f32>,
    appear: Animated<f32>,
    leaving: bool,
    _timer: Task<()>,
}

#[derive(Default)]
pub struct Toasts {
    items: Vec<Toast>,
    next_id: u64,
    drag: Drag,
    dragging: Option<u64>,
}

impl Toasts {
    pub fn push_random(&mut self, cx: &mut Context<Self>) {
        const SAMPLES: [(&str, &str, usize); 4] = [
            ("Message sent", "Delivered to Lena Moreau", 0),
            ("Saved to collection", "Added to “Light studies”", 1),
            ("Connection is slow", "Images may take a moment", 2),
            ("Couldn’t refresh feed", "Pull to try again", 3),
        ];
        let (title, body, kind) = SAMPLES[self.next_id as usize % SAMPLES.len()];
        self.push(title.into(), body.into(), kind, cx);
    }

    /// A toast with your own text. `kind`: 0 success, 1 saved, 2 info, 3 error.
    pub fn push(&mut self, title: SharedString, body: SharedString, kind: usize, cx: &mut Context<Self>) {
        self.push_with(title, body, kind, None, cx);
    }

    /// A toast with a button; it stays a little longer so there's time to press it.
    pub fn push_with(&mut self, title: SharedString, body: SharedString, kind: usize, action: Option<(SharedString, std::rc::Rc<dyn Fn(&mut gpui_kit::App)>)>, cx: &mut Context<Self>) {
        self.push_full(title, body, kind, action, None, cx);
    }

    /// A toast that does `open` when clicked.
    pub fn push_open(&mut self, title: SharedString, body: SharedString, kind: usize, face: Option<u64>, open: std::rc::Rc<dyn Fn(&mut gpui_kit::App)>, cx: &mut Context<Self>) {
        self.push_full(title, body, kind, None, Some(open), cx);
        if let Some(t) = self.items.first_mut() {
            t.face = face;
        }
    }

    fn push_full(&mut self, title: SharedString, body: SharedString, kind: usize, action: Option<(SharedString, std::rc::Rc<dyn Fn(&mut gpui_kit::App)>)>, open: Option<std::rc::Rc<dyn Fn(&mut gpui_kit::App)>>, cx: &mut Context<Self>) {
        let id = self.next_id;
        let stay = if action.is_some() { 7000 } else { 4200 };
        self.next_id += 1;
        let mut appear = Animated::fade(0.0, Spring::SNAPPY);
        appear.animate_to(1.0);
        let timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(stay)).await;
            this.update(cx, |t, cx| t.dismiss(id, 0.0, cx)).ok();
        });
        // New toasts enter at the bottom (index 0) from slightly below.
        self.items.insert(0, Toast { id, title, body, kind, action, open, face: None, y: Animated::new(TOAST_H * 0.5, Spring::SMOOTH), x: Animated::new(0.0, Spring::SMOOTH), appear, leaving: false, _timer: timer });
        self.relayout();
        cx.notify();
    }

    fn relayout(&mut self) {
        let mut i = 0;
        for t in self.items.iter_mut().filter(|t| !t.leaving) {
            t.y.animate_to(-(i as f32) * (TOAST_H + TOAST_GAP));
            i += 1;
        }
    }

    /// Fly out horizontally (direction from swipe velocity), then remove.
    fn dismiss(&mut self, id: u64, velocity_px_s: f32, cx: &mut Context<Self>) {
        if let Some(t) = self.items.iter_mut().find(|t| t.id == id && !t.leaving) {
            t.leaving = true;
            let dir = if velocity_px_s < 0.0 || t.x.value() < 0.0 { -1.0 } else { 1.0 };
            if velocity_px_s != 0.0 {
                t.x.set_velocity(velocity_px_s);
            }
            t.x.animate_to(dir * (TOAST_W + 40.0));
            t.appear.animate_to(0.0);
        }
        self.relayout();
        cx.notify();
    }

    fn on_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.dragging else { return };
        if e.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let d = self.drag.update(e.position);
        if let Some(t) = self.items.iter_mut().find(|t| t.id == id) {
            t.x.snap(d.x);
            cx.notify();
        }
    }

    fn on_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.dragging.take() else { return };
        let v = self.drag.velocity.x;
        let Some(t) = self.items.iter_mut().find(|t| t.id == id) else { return };
        if v.abs() > FLICK_PX_PER_MS || t.x.value().abs() > TOAST_W * DISMISS_FRACTION {
            self.dismiss(id, v * 1000.0, cx);
        } else {
            t.x.set_velocity(v * 1000.0);
            t.x.animate_to(0.0);
            cx.notify();
        }
    }
}

impl Render for Toasts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut moving = false;
        for t in &mut self.items {
            moving |= t.y.tick() | t.x.tick() | t.appear.tick();
        }
        self.items.retain(|t| !(t.leaving && t.appear.is_settled() && t.x.is_settled()));
        motion::drive(window, moving);
        let th = theme(cx).clone();
        let dragging = self.dragging.is_some();
        let toasts: Vec<AnyElement> = self
            .items
            .iter()
            .map(|t| {
                let (glyph, color) = match t.kind {
                    0 => ("circle-check", th.success),
                    1 => ("bookmark", th.accent),
                    2 => ("info", th.warning),
                    _ => ("triangle-alert", th.danger),
                };
                let id = t.id;
                let a = t.appear.value();
                let x_id = ElementId::NamedInteger("toast-x".into(), id);
                // Keyed hover spring so the × tint eases instead of snapping.
                let (x_press, _, x_hover) = ui::use_press(&x_id, window, cx);
                let x_btn = div()
                    .id(x_id)
                    .p_1()
                    .rounded(radius::FULL)
                    .cursor_pointer()
                    .bg(gpui_kit::Hsla { a: th.overlay_hover.a * x_hover, ..th.overlay_hover })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.dismiss(id, 1200.0, cx);
                    }))
                    .child(icon("x", 14., th.text_secondary));
                div()
                    .id(ElementId::NamedInteger("toast".into(), id))
                    .absolute()
                    .bottom(px(-t.y.value()))
                    .left(px(t.x.value()))
                    .w(px(TOAST_W))
                    .h(px(TOAST_H))
                    .opacity(a)
                    .px_4()
                    .rounded(radius::LG)
                    .bg(th.surface3)
                    .shadow(th.e2())
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, e: &MouseDownEvent, _, _| {
                        this.drag.begin(e.position);
                        this.dragging = Some(id);
                    }))
                    .when_some(t.open.clone(), |d, f| {
                        let swiped = t.x.value().abs() > 4.;
                        d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                            // A swipe ends in a click too; only a still press opens.
                            if !swiped {
                                f(cx);
                                this.dismiss(id, 0.0, cx);
                            }
                        }))
                    })
                    .child(match t.face {
                        Some(uid) => user_avatar(&crate::classic::data::user(cx, uid).clone(), 32., window, cx).into_any_element(),
                        None => icon(glyph, 18., color).into_any_element(),
                    })
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(div().type_style(Type::BodyStrong).text_color(th.text).child(t.title.clone()))
                            .child(div().type_style(Type::Callout).text_color(th.text_secondary).child(t.body.clone())),
                    )
                    .when_some(t.action.clone(), |d, (label, f)| {
                        d.child(
                            ui::Pressable::new(ElementId::NamedInteger("toast-act".into(), id))
                                .radius(radius::FULL)
                                .fill(th.surface4)
                                .px(px(12.))
                                .h(px(28.))
                                .flex()
                                .items_center()
                                .child(div().type_style(Type::CalloutStrong).text_color(th.text).child(label))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    f(cx);
                                    this.dismiss(id, 1200.0, cx);
                                })),
                        )
                    })
                    // Swipe still dismisses; the button is the obvious way for a mouse.
                    .child(ui::press_handlers(x_btn, &x_press, true))
                    .into_any_element()
            })
            .collect();
        div()
            .id("toast-layer")
            .absolute()
            .size_full()
            // Track the swipe anywhere in the window, only while one is active.
            .when(dragging, |d| d.on_mouse_move(cx.listener(Self::on_move)).on_mouse_up(MouseButton::Left, cx.listener(Self::on_up)))
            .child(div().absolute().bottom(px(24.)).right(px(24.)).w(px(TOAST_W)).h(px(TOAST_H)).children(toasts))
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_of_prefers_exact_then_shifts_along_tray() {
        let o = Bounds::new(point(px(100.), px(50.)), size(px(74.), px(74.)));
        assert_eq!(origin_of(&[], o, 2, 2), o);
        assert_eq!(origin_of(&[], o, 2, 4).origin.x, px(100. + 2. * TRAY_PITCH));
        assert_eq!(origin_of(&[], o, 2, 1).origin.x, px(100. - TRAY_PITCH));
        let exact = Bounds::new(point(px(7.), px(8.)), size(px(74.), px(74.)));
        assert_eq!(origin_of(&[o, exact], o, 0, 1), exact);
    }
}
