//! Full-size photo / video viewer, opened like a story: the card zooms out of what you clicked and
//! flies back on close. Videos play with sound and get Instagram-style controls (play/pause, a seek
//! bar, time, mute).

use std::{
    cell::Cell,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

use gpui_kit::{
    App, Bounds, Context, FocusHandle, ImageSource, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement,
    Pixels, Render, StatefulInteractiveElement, Styled, StyledImage as _, Window, div, img, point, prelude::FluentBuilder, size,
};
use motion::{Animated, Spring};
use ui::{Type, TypeExt, icon, px, radius};

use crate::classic::images::{self, ImageKey};

/// What to show, and where it came from.
#[derive(Clone)]
pub struct MediaOpen {
    /// Play key shared with the inline player (same video keeps one player).
    pub key: String,
    pub seed: u64,
    /// width / height
    pub ratio: f32,
    pub video: Option<String>,
    pub origin: Bounds<Pixels>,
}

pub struct MediaViewer {
    open: MediaOpen,
    frame: Animated<Bounds<Pixels>>,
    scrim: Animated<f32>,
    closing: bool,
    closed: bool,
    focus: FocusHandle,
    page: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Seek bar bounds (last layout), for click / drag → position.
    bar: Rc<Cell<Option<Bounds<Pixels>>>>,
    seeking: bool,
    started: bool,
    /// When closing started (dropped at most 600 ms later).
    close_at: Option<std::time::Instant>,
}

const TOP: f32 = crate::classic::shell::TITLE_H;

impl MediaViewer {
    pub fn new(open: MediaOpen, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut frame = Animated::new(open.origin, Spring::SMOOTH);
        frame.animate_to(Self::fit(None, open.ratio, window));
        let mut scrim = Animated::fade(0.0, Spring::QUICK);
        scrim.animate_to(1.0);
        Self { open, frame, scrim, closing: false, closed: false, focus, page: Default::default(), bar: Default::default(), seeking: false, started: false, close_at: None }
    }

    /// The media at its aspect ratio, as large as fits 92% of the page under the title bar.
    fn fit(page: Option<Bounds<Pixels>>, ratio: f32, window: &Window) -> Bounds<Pixels> {
        let page = page.unwrap_or_else(|| {
            let vp = window.viewport_size();
            Bounds::new(point(px(0.), px(TOP)), size(vp.width, (vp.height - px(TOP)).max(px(200.))))
        });
        let (pw, ph) = (page.size.width * 0.92, page.size.height * 0.92);
        let ratio = ratio.max(0.2);
        let (w, h) = if pw / ratio <= ph { (pw, pw / ratio) } else { (ph * ratio, ph) };
        Bounds::new(point(page.origin.x + (page.size.width - w) / 2., page.origin.y + (page.size.height - h) / 2.), size(w, h))
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        self.closing = true;
        self.close_at = Some(std::time::Instant::now());
        crate::classic::media::stop_if(cx, &self.open.key);
        self.frame.set_spring(motion::Spring::SNAPPY);
        self.scrim.set_spring(motion::Spring::SNAPPY);
        self.frame.animate_to(self.open.origin);
        self.scrim.animate_to(0.0);
        cx.notify();
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    fn on_key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = self.open.key.clone();
        match e.keystroke.key.as_str() {
            "escape" => self.close(cx),
            "space" if self.open.video.is_some() => self.toggle(cx),
            "m" if self.open.video.is_some() => drop(crate::classic::media::toggle_mute(cx, &key)),
            "left" | "right" if self.open.video.is_some() => {
                if let Some((pos, dur)) = crate::classic::media::progress(cx, &key) {
                    let ms = if e.keystroke.key == "left" { pos.saturating_sub(5000) } else { (pos + 5000).min(dur) };
                    crate::classic::media::seek(cx, &key, ms);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        if let Some(url) = self.open.video.clone() {
            let b = self.frame.value();
            crate::classic::media::toggle_video(cx, &self.open.key, &url, b.size.width.as_f32() / ui::zoom::zoom(), b.size.height.as_f32() / ui::zoom::zoom(), true);
        }
    }

    /// Seek to where `x` falls on the bar.
    fn seek_to(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(bar) = self.bar.get() else { return };
        let Some((_, dur)) = crate::classic::media::progress(cx, &self.open.key) else { return };
        let f = ((x - bar.origin.x) / bar.size.width).clamp(0., 1.);
        crate::classic::media::seek(cx, &self.open.key, (dur as f32 * f) as u64);
        cx.notify();
    }
}

impl Render for MediaViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settling = self.frame.tick() | self.scrim.tick();
        let timed_out = self.close_at.is_some_and(|t| t.elapsed().as_millis() > 600);
        if self.closing && (!settling || timed_out) && !self.closed {
            self.closed = true;
            // A refresh while drawing is ignored; ask after this frame so the shell drops us.
            crate::classic::shell::overlay_done(cx);
        }
        let target = Self::fit(self.page.get(), self.open.ratio, window);
        let b = if self.frame.is_settled() && !self.closing { target } else { self.frame.value() };
        let open = self.scrim.value();
        let key = self.open.key.clone();

        // Start the video once the card has its size (frames are made at that size).
        if let Some(url) = self.open.video.clone().filter(|_| !self.started && !self.closing && self.frame.is_settled()) {
            self.started = true;
            if !crate::classic::media::is_current(cx, &key) {
                crate::classic::media::toggle_video(cx, &key, &url, target.size.width.as_f32() / ui::zoom::zoom(), target.size.height.as_f32() / ui::zoom::zoom(), true);
            } else {
                crate::classic::media::set_paused(cx, &key, false);
            }
        }
        let playing = crate::classic::media::is_playing(cx, &key);
        motion::drive(window, !self.closed && (settling || playing || self.closing));
        if self.closed {
            return div().id("media-viewer");
        }

        let still = images::get(ImageKey::new(self.open.seed, target.size.width.as_f32(), target.size.height.as_f32(), window.scale_factor()), cx);
        let image = crate::classic::media::frame(window, cx, &key).or(still);
        let corner = px(8. + (1. - open) * 8.);

        let controls = self.open.video.as_ref().map(|_| {
            let (pos, dur) = crate::classic::media::progress(cx, &key).unwrap_or((0, 0));
            let f = if dur > 0 { pos as f32 / dur as f32 } else { 0. };
            let muted = crate::classic::media::is_muted(cx, &key);
            let time = |ms: u64| format!("{}:{:02}", ms / 60_000, ms / 1000 % 60);
            let white = gpui_kit::white();
            let bar = self.bar.clone();
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .px_4()
                .pb_3()
                .pt_8()
                .bg(gpui_kit::linear_gradient(180., gpui_kit::linear_color_stop(gpui_kit::hsla(0., 0., 0., 0.), 0.), gpui_kit::linear_color_stop(gpui_kit::hsla(0., 0., 0., 0.6), 1.)))
                .opacity(open)
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .id("mv-seek")
                        .h(px(16.))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| {
                            this.seeking = true;
                            this.seek_to(e.position.x, cx);
                            cx.stop_propagation();
                        }))
                        .child(
                            div()
                                .relative()
                                .w_full()
                                .h(px(4.))
                                .rounded(radius::FULL)
                                .bg(gpui_kit::hsla(0., 0., 1., 0.3))
                                .child(div().absolute().left_0().top_0().h_full().w(gpui_kit::relative(f)).rounded(radius::FULL).bg(white))
                                .child(div().absolute().top(px(-4.)).left(gpui_kit::relative(f)).ml(px(-6.)).size(px(12.)).rounded(radius::FULL).bg(white))
                                .child(gpui_kit::canvas(move |bounds, _, _| bar.set(Some(bounds)), |_, _, _, _| {}).absolute().inset_0()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .id("mv-play")
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle(cx);
                                    cx.notify();
                                }))
                                .child(icon(if playing { "pause" } else { "play" }, 22., white)),
                        )
                        .child(div().type_style(Type::Caption).text_color(white).child(format!("{} / {}", time(pos), time(dur))))
                        .child(div().flex_1())
                        .child(
                            div()
                                .id("mv-mute")
                                .cursor_pointer()
                                .on_click({
                                    let key = key.clone();
                                    cx.listener(move |_, _, _, cx| {
                                        crate::classic::media::toggle_mute(cx, &key);
                                        cx.notify();
                                    })
                                })
                                .child(icon(if muted { "volume-x" } else { "volume-2" }, 22., white)),
                        ),
                )
        });

        div()
            .id("media-viewer")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .absolute()
            .size_full()
            .on_mouse_move(cx.listener(|this, e: &gpui_kit::MouseMoveEvent, _, cx| {
                if this.seeking && e.pressed_button == Some(MouseButton::Left) {
                    this.seek_to(e.position.x, cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.seeking = false))
            .child(
                div()
                    .id("mv-page")
                    .absolute()
                    .top(px(TOP))
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .when(!self.closing, |d| d.occlude())
                    .bg(gpui_kit::hsla(0., 0., 0., 0.92 * open))
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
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
            .child(
                div()
                    .id("mv-close")
                    .absolute()
                    .top(px(TOP + 16.))
                    .right(px(20.))
                    .opacity(open)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
                    .child(icon("x", 28., gpui_kit::white())),
            )
            .child(
                div()
                    .id("mv-card")
                    .absolute()
                    .left(b.origin.x)
                    .top(b.origin.y)
                    .w(b.size.width)
                    .h(b.size.height)
                    .rounded(corner)
                    .overflow_hidden()
                    .bg(gpui_kit::black())
                    .when(self.closing, |d| d.opacity(open * open))
                    .when(!self.closing, |d| d.occlude())
                    .on_mouse_down(gpui_kit::MouseButton::Right, {
                        let (seed, video) = (self.open.seed, self.open.video.clone());
                        move |e, _, cx| crate::classic::ctxmenu::media_menu(cx, e.position, seed, video.clone(), &format!("{seed:x}"))
                    })
                    // Click the video itself: play / pause.
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle(cx);
                        cx.stop_propagation();
                    }))
                    .when_some(image, |d, im| d.child(img(ImageSource::Render(im)).size_full().rounded(corner).object_fit(gpui_kit::ObjectFit::Contain)))
                    .when(self.open.video.is_some() && !playing && !self.closing, |d| {
                        d.child(
                            div().absolute().inset_0().flex().items_center().justify_center().child(
                                div().size(px(64.)).rounded(radius::FULL).bg(gpui_kit::hsla(0., 0., 0., 0.45)).flex().items_center().justify_center().child(icon("play", 30., gpui_kit::white())),
                            ),
                        )
                    })
                    .children(controls),
            )
    }
}

// ----------------------------------------------------------------- single click vs double click

static CLICKS: AtomicU64 = AtomicU64::new(0);

/// A click on a photo: open the viewer, unless a second click follows (double-click likes).
pub fn click(cx: &mut App, click_count: usize, open: MediaOpen) {
    let generation = CLICKS.fetch_add(1, Ordering::Relaxed) + 1;
    if click_count != 1 {
        return; // the double-click's second click cancels the pending open
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(260)).await;
        if CLICKS.load(Ordering::Relaxed) == generation {
            let _ = cx.update(|cx| crate::classic::shell::open_media(cx, open));
        }
    })
    .detach();
}

/// Records an element's on-screen rect every frame, so the viewer flies out of (and back into) the
/// real photo at any zoom. Put the returned canvas inside the element; read the cell on click.
pub fn track(id: impl Into<gpui_kit::ElementId>, window: &mut Window, cx: &mut App) -> (Rc<Cell<Option<Bounds<Pixels>>>>, gpui_kit::AnyElement) {
    let cell = window.use_keyed_state(id.into(), cx, |_, _| Rc::<Cell<Option<Bounds<Pixels>>>>::default()).read(cx).clone();
    let c = cell.clone();
    (cell, gpui_kit::canvas(move |b, _, _| c.set(Some(b)), |_, _, _, _| {}).absolute().inset_0().into_any_element())
}

/// Bounds of something `w × h` that was clicked at `at` (its exact origin isn't known in the handler).
pub fn origin_around(at: gpui_kit::Point<Pixels>, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(point(at.x - px(w / 2.), at.y - px(h / 2.)), size(px(w), px(h)))
}
