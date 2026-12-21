//! Voice calls. Instagram's own call page runs hidden in the net crate and does the media; this
//! keeps the call's state and actions. Each interface draws it (classic: `classic::call_ui`).

use std::{
    sync::{Arc, Mutex},
    task::Waker,
    time::{Duration, Instant},
};

use gpui_kit::{App, Global, RenderImage, Task};
use mock::Thread;
use net::CallEvent;

use crate::data::{Data, user};

/// Unanswered outgoing calls give up after this, like Instagram.
const RING_TIMEOUT: Duration = Duration::from_secs(45);
/// "Call ended" stays on screen this long before the UI goes away.
const ENDED_FOR: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Phase {
    #[default]
    Idle,
    /// Someone is calling you.
    Incoming,
    /// "Sicnorped": you stopped the ring without answering. Instagram still rings them; you can
    /// still Join or Decline until they give up.
    Ignored,
    /// You're calling; the other side is ringing.
    Outgoing,
    Connecting,
    Connected,
    Ended,
}

#[derive(Default)]
pub struct Call {
    pub phase: Phase,
    /// Your chat for this call when known (calls you start; incoming ones only carry a name).
    pub thread: Option<u64>,
    /// The other person, for their avatar.
    pub user: Option<u64>,
    pub name: String,
    pub muted: bool,
    pub me_speaking: bool,
    /// Your camera can be turned on in this call (video calls) / is on.
    pub camera_available: bool,
    pub camera_on: bool,
    /// Everyone else in the call (one in a 1:1), and your self view's newest frame.
    pub(crate) peers: Vec<Peer>,
    /// A group call. A 1:1 call's other side can arrive as several streams (audio and video
    /// apart), which are all the same person, so they're shown as one.
    pub(crate) group: bool,
    pub(crate) frame_me: Option<Arc<RenderImage>>,
    /// Your self-view frame is being decoded (newer ones are dropped meanwhile).
    pub(crate) me_decoding: bool,
    /// The incoming call is a video call (Instagram's ring dialog says so).
    pub incoming_video: bool,
    /// Panel layout: the focused tile (0 you, 1 them), hide tiles without video, and the panel's
    /// height (dragged by its bottom edge; drag = (pointer y, height) at mouse-down).
    pub(crate) focus: Option<usize>,
    pub(crate) hide_nonvideo: bool,
    pub(crate) panel_h: f32,
    pub(crate) drag: Option<(f32, f32)>,
    /// Frames shown per side since `shown_since` (frame-rate diagnostics, logged every 3 s).
    shown: [u32; 2],
    /// Every frame decoded this call, as a clock for `Peer::frame_at`.
    frames: u64,
    shown_since: Option<Instant>,
    pub(crate) since: Option<Instant>,
    toasts: Option<net::toast::Toasts>,
    /// The "calling…" tone while the other side rings; dropping it stops it.
    ringback: Option<net::media::Player>,
    /// Mics, cameras and speakers the call page can use: (kind, id, label).
    pub(crate) devices: Vec<(String, String, String)>,
    /// Your screen is going out in place of your camera.
    pub sharing: bool,
    /// The call is in the pop-out (set before its window exists, which draws before
    /// `open_window` returns), and that window, to close it.
    pub(crate) popped: bool,
    pub(crate) popout: Option<gpui_kit::AnyWindowHandle>,
    _tick: Option<Task<()>>,
}
impl Global for Call {}

/// Someone else in the call, by their media stream id.
#[derive(Default)]
pub(crate) struct Peer {
    pub(crate) id: String,
    /// As Instagram's call page labels them (empty until it does).
    pub(crate) name: String,
    /// Their taqueria user, when the name matches someone in the chat.
    pub(crate) user: Option<u64>,
    pub(crate) video: bool,
    pub(crate) speaking: bool,
    pub(crate) frame: Option<Arc<RenderImage>>,
    /// When `frame` last changed (a counter): in a 1:1 the live stream wins over a stale one.
    pub(crate) frame_at: u64,
    pub(crate) decoding: bool,
}

impl Call {
    fn peer(&mut self, id: &str) -> &mut Peer {
        let i = self.peers.iter().position(|p| p.id == id).unwrap_or_else(|| {
            self.peers.push(Peer { id: id.to_owned(), ..Default::default() });
            self.peers.len() - 1
        });
        &mut self.peers[i]
    }

    pub(crate) fn any_speaking(&self) -> bool {
        self.peers.iter().any(|p| p.speaking)
    }

    pub(crate) fn any_video(&self) -> bool {
        self.peers.iter().any(|p| p.video)
    }

    /// Who a peer is and what to call them: in a 1:1 it's the person you called.
    pub(crate) fn who(&self, p: &Peer) -> (Option<u64>, String) {
        let one = !self.group || self.peers.len() <= 1;
        // 1:1: always the person you called (the page text near a tile can be the call's title).
        if one {
            return (self.user, self.name.clone());
        }
        let name = if p.name.is_empty() { "Participant".into() } else { p.name.clone() };
        (p.user, name)
    }
}

enum Msg {
    Net(CallEvent),
    /// Join / Decline from the Windows notification.
    Toast(bool),
    /// Sicnorp from the Windows notification.
    Ignore,
    /// Ctrl+Shift+M / D or push-to-talk, from anywhere (a game included).
    Hotkey(net::hotkey::Hotkey),
}

/// Events arrive on the WebView2 and toast threads; the app drains them on its own.
static QUEUE: Mutex<(Vec<Msg>, Option<Waker>)> = Mutex::new((Vec::new(), None));

fn enqueue(m: Msg) {
    let mut q = QUEUE.lock().unwrap();
    q.0.push(m);
    if let Some(w) = q.1.take() {
        w.wake();
    }
}

/// From the net callback (any thread).
pub fn push(e: CallEvent) {
    enqueue(Msg::Net(e));
}

pub fn init(cx: &mut App) {
    let toasts = Some(net::toast::Toasts::start(|a| {
        match a {
            net::toast::Action::Call { join } => enqueue(Msg::Toast(join)),
            net::toast::Action::CallIgnore => enqueue(Msg::Ignore),
            _ => {}
        }
    }));
    cx.set_global(Call { toasts, ..Default::default() });
    net::hotkey::PTT_KEY.store(crate::settings::ptt_key(), std::sync::atomic::Ordering::Relaxed);
    *net::CALL_DEVICES.lock().unwrap() = crate::settings::call_devices().to_string();
    net::hotkey::start(|h| enqueue(Msg::Hotkey(h)));
    cx.spawn(async move |cx| {
        loop {
            let batch = std::future::poll_fn(|c| {
                let mut q = QUEUE.lock().unwrap();
                if q.0.is_empty() {
                    q.1 = Some(c.waker().clone());
                    std::task::Poll::Pending
                } else {
                    std::task::Poll::Ready(std::mem::take(&mut q.0))
                }
            })
            .await;
            cx.update(|cx| {
                for m in batch {
                    match m {
                        Msg::Net(e) => apply(e, cx),
                        Msg::Toast(join) => answer(cx, join),
                        Msg::Ignore => ignore(cx),
                        Msg::Hotkey(h) => hotkey(h, cx),
                    }
                }
                cx.refresh_windows();
            });
        }
    })
    .detach();
}

fn apply(e: CallEvent, cx: &mut App) {
    let c = cx.global_mut::<Call>();
    match e {
        CallEvent::Ringing { caller, video } if c.phase == Phase::Idle => {
            c.phase = Phase::Incoming;
            c.name = caller;
            c.incoming_video = video;
            if let Some(t) = &c.toasts {
                t.show_call(&c.name, video);
            }
            // Instagram's dialog only names the caller: find them (display name or username) and your chat.
            let name = cx.global::<Call>().name.to_lowercase();
            let who = cx.global::<crate::data::Users>().0.iter().find(|u| u.id != 0 && (u.name.to_lowercase() == name || u.username.to_lowercase() == name)).map(|u| u.id);
            let thread = who.and_then(|u| cx.global::<Data>().0.thread_for_user(u));
            let c = cx.global_mut::<Call>();
            (c.user, c.thread) = (who, thread);
            // A ring from someone we matched is your 1:1 with them; otherwise assume a group.
            c.group = thread.is_none();
            // Like Discord: an incoming call brings taqueria up, even from minimized or the tray.
            net::tray::show_main_window();
            crate::nav::bring_to_front(cx);
        }
        CallEvent::Ringing { .. } => {}
        CallEvent::RingEnded => {
            if let Some(t) = &c.toasts {
                t.hide_call();
            }
            // Rang out or the caller hung up (Instagram adds the "Missed call" card itself).
            if matches!(c.phase, Phase::Incoming | Phase::Ignored) {
                *c = Call { toasts: c.toasts.take(), ..Default::default() };
            }
        }
        CallEvent::State(s) => match s.as_str() {
            "connecting" if matches!(c.phase, Phase::Outgoing | Phase::Incoming) => c.phase = if c.thread.is_some() { Phase::Outgoing } else { Phase::Connecting },
            "connected" if c.phase != Phase::Connected => {
                c.phase = Phase::Connected;
                c.ringback = None;
                c.since = Some(Instant::now());
                start_tick(cx);
            }
            "failed" | "ended" => end(cx),
            _ => {}
        },
        CallEvent::Muted(m) => c.muted = m,
        CallEvent::Speaking { me, peers } => {
            c.me_speaking = me;
            for id in &peers {
                c.peer(id);
            }
            for p in &mut c.peers {
                p.speaking = peers.contains(&p.id);
            }
        }
        CallEvent::Peers(list) => {
            let gone: Vec<Arc<RenderImage>> = c.peers.iter_mut().filter(|p| !list.iter().any(|(id, _)| *id == p.id)).filter_map(|p| p.frame.take()).collect();
            c.peers.retain(|p| list.iter().any(|(id, _)| *id == p.id));
            // Names to people in the chat: display name or username, as Instagram shows either.
            let members: Vec<(u64, String, String)> = cx.global::<crate::data::Users>().0.iter().filter(|u| u.id != 0).map(|u| (u.id, u.name.to_lowercase(), u.username.to_lowercase())).collect();
            let c = cx.global_mut::<Call>();
            for (id, name) in list {
                let n = name.to_lowercase();
                let p = c.peer(&id);
                if !name.is_empty() && p.name != name {
                    p.user = members.iter().find(|(_, a, b)| *a == n || *b == n).map(|m| m.0);
                    p.name = name;
                }
            }
            for f in gone {
                cx.drop_image(f, None);
            }
        }
        CallEvent::Camera { available, on } => (c.camera_available, c.camera_on) = (available, on),
        CallEvent::Video { peer, on } => {
            let p = c.peer(&peer);
            p.video = on;
            if !on && let Some(old) = p.frame.take() {
                cx.drop_image(old, None);
            }
        }
        CallEvent::Frame { me, peer, jpeg } => decode_frame(me, peer, jpeg, cx),
        CallEvent::Devices(list) => c.devices = list,
        CallEvent::Sharing { on, error } => {
            c.sharing = on;
            // Edge's own "is sharing your screen" bar shows up a moment after: hide it once it does.
            if on {
                cx.spawn(async |cx| {
                    for _ in 0..30 {
                        cx.background_executor().timer(Duration::from_millis(100)).await;
                        if net::tray::hide_share_bar() {
                            break;
                        }
                    }
                })
                .detach();
            }
            if let Some(e) = error {
                crate::nav::toast(cx, "Couldn't share your screen", e, 3);
            }
        }
    }
}

/// Decode a call video frame off the UI thread and swap it in. Runs outside render, so dropping the
/// previous frame reaches every window's atlas (no leak).
fn decode_frame(me: bool, peer: String, jpeg: Vec<u8>, cx: &mut App) {
    let i = me as usize;
    let c = cx.global_mut::<Call>();
    if c.phase == Phase::Idle {
        return;
    }
    let busy = if me { &mut c.me_decoding } else { &mut c.peer(&peer).decoding };
    if *busy {
        return;
    }
    *busy = true;
    cx.spawn(async move |cx| {
        let img = cx
            .background_executor()
            .spawn(async move { image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg).ok().map(|i| ui::assets::rgba_to_render_image(i.into_rgba8())) })
            .await;
        cx.update(|cx| {
            let c = cx.global_mut::<Call>();
            if me {
                c.me_decoding = false;
            } else if let Some(p) = c.peers.iter_mut().find(|p| p.id == peer) {
                p.decoding = false;
            }
            let live = c.phase != Phase::Idle && (me || c.peers.iter().any(|p| p.id == peer && p.video));
            let Some(img) = img.filter(|_| live) else { return };
            c.shown[i] += 1;
            let since = *c.shown_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= Duration::from_secs(3) {
                let s = since.elapsed().as_secs_f32();
                eprintln!("[call] shown fps  me {:.1}  them {:.1}", c.shown[1] as f32 / s, c.shown[0] as f32 / s);
                (c.shown, c.shown_since) = ([0, 0], Some(Instant::now()));
            }
            c.frames += 1;
            let tick = c.frames;
            let slot = if me {
                &mut c.frame_me
            } else {
                let p = c.peer(&peer);
                p.frame_at = tick;
                &mut p.frame
            };
            if let Some(old) = slot.replace(img) {
                cx.drop_image(old, None);
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

/// Free a finished call's frames (outside render).
fn drop_frames(cx: &mut App) {
    let c = cx.global_mut::<Call>();
    let frames: Vec<_> = c.peers.iter_mut().filter_map(|p| p.frame.take()).chain(c.frame_me.take()).collect();
    for f in frames {
        cx.drop_image(f, None);
    }
}

pub fn toggle_camera(cx: &mut App) {
    let on = !cx.global::<Call>().camera_on;
    cx.global::<Data>().0.clone().call_cmd(if on { "camera-on" } else { "camera-off" });
}

pub(crate) const PANEL_H: f32 = 300.;

pub fn resizing(cx: &App) -> bool {
    cx.try_global::<Call>().is_some_and(|c| c.drag.is_some())
}

/// Drag the panel's bottom edge (`y` logical px). `held: false` ends the drag.
pub fn resize_to(y: f32, held: bool, cx: &mut App) {
    if cx.try_global::<Call>().is_none() {
        return;
    }
    let c = cx.global_mut::<Call>();
    match c.drag {
        Some((y0, h0)) if held => c.panel_h = (h0 + y - y0).clamp(200., 640.),
        Some(_) => c.drag = None,
        None => return,
    }
    cx.refresh_windows();
}

pub(crate) fn toggle_focus(cx: &mut App, i: usize) {
    let c = cx.global_mut::<Call>();
    c.focus = if c.focus == Some(i) { None } else { Some(i) };
    cx.refresh_windows();
}

/// Back to the call's chat, with its full panel (the strip's maximize button).
pub fn open(cx: &mut App) {
    if let Some(id) = cx.global::<Call>().thread {
        crate::nav::open_thread(cx, id);
    }
}

/// Close the pop-out; the call shows in the app again.
pub fn pop_in(cx: &mut App) {
    cx.global_mut::<Call>().popped = false;
    if let Some(w) = cx.global_mut::<Call>().popout.take() {
        let _ = w.update(cx, |_, window, _| window.remove_window());
    }
    cx.refresh_windows();
}

/// The call is popped out and this isn't the pop-out drawing: show it there only.
pub(crate) fn elsewhere(c: &Call, in_popout: bool) -> bool {
    c.popped && !in_popout
}

fn hotkey(h: net::hotkey::Hotkey, cx: &mut App) {
    let c = cx.global::<Call>();
    if c.phase != Phase::Connected {
        return;
    }
    match h {
        net::hotkey::Hotkey::Mute => toggle_mute(cx),
        net::hotkey::Hotkey::Talk(down) if c.muted == down => toggle_mute(cx),
        net::hotkey::Hotkey::Talk(_) => {}
    }
}

/// Redraw once a second for the call timer. Also arms the in-game hotkeys; with push-to-talk on,
/// you start muted until you hold the key.
fn start_tick(cx: &mut App) {
    net::hotkey::set_active(true);
    let c = cx.global::<Call>();
    if net::hotkey::PTT_KEY.load(std::sync::atomic::Ordering::Relaxed) != 0 && !c.muted {
        toggle_mute(cx);
    }
    let task = cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let on = cx.update(|cx| {
                cx.refresh_windows();
                cx.global::<Call>().phase == Phase::Connected
            });
            if !on {
                net::hotkey::set_active(false);
                break;
            }
        }
    });
    cx.global_mut::<Call>()._tick = Some(task);
}

/// The call is over: show "Call ended", close the call page (frees its memory), then go idle.
fn end(cx: &mut App) {
    if matches!(cx.global::<Call>().phase, Phase::Idle | Phase::Ended) {
        return;
    }
    let c = cx.global_mut::<Call>();
    c.phase = Phase::Ended;
    c.ringback = None;
    net::hotkey::set_active(false);
    pop_in(cx);
    let data = cx.global::<Data>().0.clone();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(ENDED_FOR).await;
        data.call_close();
        cx.update(|cx| {
            drop_frames(cx);
            let c = cx.global_mut::<Call>();
            if c.phase == Phase::Ended {
                *c = Call { toasts: c.toasts.take(), ..Default::default() };
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

pub fn is_active(cx: &App) -> bool {
    cx.try_global::<Call>().is_some_and(|c| c.phase != Phase::Idle)
}

/// Call this chat (voice). Rings the other side.
pub fn start(cx: &mut App, thread: &Thread) {
    begin(cx, thread, false);
}

/// Join the call already going in this chat (on your phone, say): no ringback, nothing rings.
pub fn join(cx: &mut App, thread: &Thread) {
    begin(cx, thread, true);
}

fn begin(cx: &mut App, thread: &Thread, join: bool) {
    if is_active(cx) {
        return crate::nav::toast(cx, "You're already in a call", "Hang up first.", 2);
    }
    // A call's start-up (Instagram's call page, camera) is the biggest memory jump: make room first.
    crate::budget::trim(cx, "call starting");
    let data = cx.global::<Data>().0.clone();
    let started = if join { data.call_join(thread, false) } else { data.call_start(thread, false) };
    if let Err(e) = started {
        return crate::nav::toast(cx, if join { "Couldn't join the call" } else { "Couldn't start the call" }, e, 3);
    }
    let name = thread.title.clone().unwrap_or_else(|| user(cx, thread.user).username.to_string());
    let c = cx.global_mut::<Call>();
    const RINGBACK: &[u8] = include_bytes!("../../../assets/sounds/ringback.aac");
    let ringback = (!join).then(|| net::media::Player::bundled("ringback.aac", RINGBACK, true).map_err(|e| eprintln!("[call] ringback: {e}")).ok()).flatten();
    let phase = if join { Phase::Connecting } else { Phase::Outgoing };
    *c = Call { phase, thread: Some(thread.id), user: Some(thread.user), name, group: thread.members.len() > 1, toasts: c.toasts.take(), ringback, ..Default::default() };
    let id = thread.id;
    cx.spawn(async move |cx| {
        cx.background_executor().timer(RING_TIMEOUT).await;
        cx.update(|cx| {
            let c = cx.global::<Call>();
            if c.thread == Some(id) && c.phase == phase {
                hang_up(cx);
                crate::nav::toast(cx, if join { "Couldn't join the call" } else { "No answer" }, "", 2);
            }
        });
    })
    .detach();
    cx.refresh_windows();
}

/// Sicnorp: stop ringing here, answer nothing. Instagram's ring dialog stays open on its side, so
/// the caller keeps ringing and Join / Decline still work from the strip.
pub fn ignore(cx: &mut App) {
    let c = cx.global_mut::<Call>();
    if c.phase != Phase::Incoming {
        return;
    }
    c.phase = Phase::Ignored;
    if let Some(t) = &c.toasts {
        t.hide_call();
    }
    cx.refresh_windows();
}

/// Join or decline the incoming call (ring card, Windows notification, or the Sicnorped strip).
pub fn answer(cx: &mut App, join: bool) {
    if !matches!(cx.global::<Call>().phase, Phase::Incoming | Phase::Ignored) {
        return;
    }
    if let Some(t) = &cx.global::<Call>().toasts {
        t.hide_call();
    }
    if join {
        crate::budget::trim(cx, "call starting");
    }
    cx.global::<Data>().0.clone().call_answer(join);
    let c = cx.global_mut::<Call>();
    if join {
        c.phase = Phase::Connecting;
    } else {
        *c = Call { toasts: c.toasts.take(), ..Default::default() };
    }
    cx.refresh_windows();
}

pub fn hang_up(cx: &mut App) {
    cx.global::<Data>().0.clone().call_cmd("end");
    end(cx);
    cx.refresh_windows();
}

pub fn toggle_mute(cx: &mut App) {
    let c = cx.global_mut::<Call>();
    c.muted = !c.muted;
    let cmd = if c.muted { "mute" } else { "unmute" };
    cx.global::<Data>().0.clone().call_cmd(cmd);
    cx.refresh_windows();
}

pub(crate) fn status(c: &Call) -> String {
    match c.phase {
        Phase::Incoming if c.incoming_video => "Incoming video call…".into(),
        Phase::Incoming => "Incoming audio call…".into(),
        Phase::Ignored => "Still ringing".into(),
        Phase::Outgoing => "Calling…".into(),
        Phase::Connecting => "Connecting…".into(),
        Phase::Connected => {
            let s = c.since.map_or(0, |t| t.elapsed().as_secs());
            format!("{}:{:02}", s / 60, s % 60)
        }
        Phase::Ended => "Call ended".into(),
        Phase::Idle => String::new(),
    }
}