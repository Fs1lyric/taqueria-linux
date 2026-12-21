//! How shared code (data, calls, media, the tray) asks "the interface" for something without
//! knowing which one is on screen. The active interface registers one handler; with none
//! registered (between a switch's teardown and build) requests are dropped.

use std::rc::Rc;

use gpui_kit::{App, Global, SharedString};

pub type Action = Rc<dyn Fn(&mut App)>;

pub enum Req {
    /// `kind`: 0 success, 1 saved, 2 info, 3 error. `action`: a button (label, what it runs).
    Toast { title: SharedString, body: SharedString, kind: usize, action: Option<(SharedString, Action)> },
    OpenThread(u64),
    /// Restore and focus the window (a Windows notification was clicked).
    Front,
    /// Your profile changed on Instagram (repost, edit): reload what shows it.
    ReloadProfile,
    /// A jump list / tray target (1-based `net::taskbar::JUMPS`; 5 is Settings).
    Jump(usize),
}

struct Handler(Rc<dyn Fn(Req, &mut App)>);
impl Global for Handler {}

/// Called by the interface that's being built.
pub fn register(cx: &mut App, f: impl Fn(Req, &mut App) + 'static) {
    cx.set_global(Handler(Rc::new(f)));
}

pub fn send(cx: &mut App, req: Req) {
    if let Some(f) = cx.try_global::<Handler>().map(|h| h.0.clone()) {
        f(req, cx);
    }
}

pub fn toast(cx: &mut App, title: impl Into<SharedString>, body: impl Into<SharedString>, kind: usize) {
    send(cx, Req::Toast { title: title.into(), body: body.into(), kind, action: None });
}

pub fn toast_with(cx: &mut App, title: impl Into<SharedString>, body: impl Into<SharedString>, kind: usize, label: &'static str, f: impl Fn(&mut App) + 'static) {
    send(cx, Req::Toast { title: title.into(), body: body.into(), kind, action: Some((label.into(), Rc::new(f))) });
}

pub fn open_thread(cx: &mut App, thread: u64) {
    send(cx, Req::OpenThread(thread));
}

pub fn bring_to_front(cx: &mut App) {
    send(cx, Req::Front);
}

pub fn reload_profile(cx: &mut App) {
    send(cx, Req::ReloadProfile);
}

pub fn jump(cx: &mut App, target: usize) {
    send(cx, Req::Jump(target));
}
