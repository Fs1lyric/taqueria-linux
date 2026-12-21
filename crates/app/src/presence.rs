//! Who's typing in which chat, and who's active, as Instagram's own page on the hidden realtime
//! webview reports it. Typing shows like Instagram's: until "stopped", or 11 s without a refresh.

use std::{
    collections::HashMap,
    sync::Mutex,
    task::Waker,
    time::{Duration, Instant},
};

use gpui_kit::{App, AppContext as _, Global};

use crate::data::Data;

/// Instagram's `IGD_WEB_TYPING_INDICATOR_TTL`: a typing event lasts this long unless refreshed.
const TYPING_TTL: Duration = Duration::from_millis(11_000);
/// Instagram's own composer keeps a "typing" alive by resending it; we resend this often.
const RESEND: Duration = Duration::from_secs(5);
/// Stop saying you're typing after this long without a keystroke.
const IDLE: Duration = Duration::from_secs(6);

#[derive(Default)]
pub struct Presence {
    /// Chat → (who, until when).
    typing: HashMap<u64, (u64, Instant)>,
    /// Person → (active now, last active unix s).
    active: HashMap<u64, (bool, i64)>,
    /// Your own typing: the chat, when it was last sent, when you last typed.
    mine: Option<(mock::Thread, Instant, Instant)>,
}

impl Global for Presence {}

static QUEUE: Mutex<(Vec<net::Event>, Option<Waker>)> = Mutex::new((Vec::new(), None));

/// From the net callback (any thread): `Event::Typing` and `Event::Presence`.
pub fn push(e: net::Event) {
    let mut q = QUEUE.lock().unwrap();
    q.0.push(e);
    if let Some(w) = q.1.take() {
        w.wake();
    }
}

pub fn init(cx: &mut App) {
    cx.set_global(Presence::default());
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
                let data = cx.global::<Data>().0.clone();
                for e in batch {
                    match e {
                        net::Event::Typing { thread, sender, on } => {
                            let Some((t, who)) = data.typing_match(&thread, &sender) else { continue };
                            let p = cx.global_mut::<Presence>();
                            if on {
                                p.typing.insert(t, (who, Instant::now() + TYPING_TTL));
                            } else {
                                p.typing.remove(&t);
                            }
                        }
                        net::Event::Presence(people) => {
                            let active: HashMap<u64, (bool, i64)> = people.iter().filter_map(|(fbid, on, at)| Some((data.user_by_fbid(fbid)?, (*on, *at)))).collect();
                            let p = cx.global_mut::<Presence>();
                            if active.len() != p.active.len() {
                                eprintln!("[presence] {} from instagram, {} known, {} active now", people.len(), active.len(), active.values().filter(|(on, _)| *on).count());
                            }
                            p.active = active;
                        }
                        _ => {}
                    }
                }
                cx.refresh_windows();
            });
        }
    })
    .detach();
    // Expire typing that was never stopped, and stop yours once you go idle.
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            cx.update(|cx| {
                let now = Instant::now();
                let p = cx.global_mut::<Presence>();
                let before = p.typing.len();
                p.typing.retain(|_, (_, until)| *until > now);
                let idle = p.mine.as_ref().is_some_and(|(_, _, typed)| now - *typed > IDLE);
                if idle {
                    stop_typing(cx);
                }
                if cx.global::<Presence>().typing.len() != before {
                    cx.refresh_windows();
                }
            });
        }
    })
    .detach();
}

/// Who's typing in `thread`, if anyone.
pub fn typing_in(cx: &App, thread: u64) -> Option<u64> {
    cx.try_global::<Presence>()?.typing.get(&thread).map(|(who, _)| *who)
}

/// Minutes since `user` was active (0 = now), when Instagram says so. Like Instagram, only within
/// the last 2 days; older or unknown is `None`.
pub fn active_ago(cx: &App, user: u64) -> Option<i64> {
    let (on, at) = *cx.try_global::<Presence>()?.active.get(&user)?;
    let mins = ((mock::now() - at) / 60).max(0);
    match () {
        _ if on => Some(0),
        _ if at > 0 && mins < 2 * 24 * 60 => Some(mins),
        _ => None,
    }
}

/// A keystroke in `thread`'s composer (`empty`: the box is empty now).
pub fn typed(cx: &mut App, thread: &mock::Thread, empty: bool) {
    if empty {
        return stop_typing(cx);
    }
    let now = Instant::now();
    let mine = cx.global::<Presence>().mine.as_ref().map(|(t, sent, _)| (t.id, *sent));
    let send = match mine {
        Some((t, sent)) if t == thread.id => now - sent > RESEND,
        // Another chat was "typing": stop it first.
        Some(_) => {
            stop_typing(cx);
            true
        }
        None => true,
    };
    let sent = if send {
        let (data, th) = (cx.global::<Data>().0.clone(), thread.clone());
        cx.background_spawn(async move { data.send_typing(&th, true) }).detach();
        now
    } else {
        mine.map_or(now, |(_, s)| s)
    };
    cx.global_mut::<Presence>().mine = Some((thread.clone(), sent, now));
}

/// You sent, cleared the box, left the chat or went idle.
pub fn stop_typing(cx: &mut App) {
    let Some((th, _, _)) = cx.global_mut::<Presence>().mine.take() else { return };
    let data = cx.global::<Data>().0.clone();
    cx.background_spawn(async move { data.send_typing(&th, false) }).detach();
}
