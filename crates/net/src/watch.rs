//! New-message delivery by polling. Instagram's web realtime stream is
//! a binary protocol decoded by its own WASM, which the slim page can't run; polling keeps WebView2
//! at ~70 MB. Swap this for a push source later without touching callers: they only see `Update`s.
//!
//! - focused: inbox every `inbox_every`, the open thread every `thread_every`
//! - unfocused or minimized: the inbox only, every `background_every` (new-message notifications)
//! - while Instagram's chat socket is connected (`set_socket`), it pokes on activity, so polling
//!   relaxes to `socket_every`, a safety net; when the socket drops, check now and go back to the
//!   normal pace
//! - `poke()` (open a thread, after sending, on refocus): check now. Instagram's thread query can
//!   lag its inbox by a beat, so an unchanged thread is re-checked a few times right after a poke
//!   (`settle_every` ×1, ×2, ×4), focused or not
//! - errors back off ×2 up to `max_backoff`; unchanged results are not re-sent

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant},
};

use crate::api::{DirectMessage, InboxThread, Page};

#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    Inbox(Page<InboxThread>),
    Thread { id: String, messages: Vec<DirectMessage> },
    /// A check failed; the next one is pushed back. The string is for logs.
    Error(String),
}

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub inbox_every: Duration,
    pub thread_every: Duration,
    /// Inbox interval while Lumen isn't focused.
    pub background_every: Duration,
    /// Inbox and thread interval while the chat socket is connected (it pokes on activity).
    pub socket_every: Duration,
    pub max_backoff: Duration,
    /// First re-check of an unchanged thread after a poke (then ×2, ×4).
    pub settle_every: Duration,
    /// Request budgets (burst, then one more every…): Instagram rate limits accounts that query its
    /// inbox and message list too often, whatever pokes or timers ask for.
    pub inbox_budget: (f32, Duration),
    pub thread_budget: (f32, Duration),
}

impl Default for Timing {
    fn default() -> Self {
        // Instagram's chat socket pokes us the moment something happens, but its hidden page can go
        // quiet without the socket closing; so the fallback stays fast enough that nothing waits long.
        Timing {
            inbox_every: Duration::from_secs(5),
            thread_every: Duration::from_millis(2500),
            background_every: Duration::from_secs(10),
            // The socket pokes on every change; this net keeps the inbox (and new-message
            // notifications) current even when a poke lands before Instagram's inbox shows it.
            socket_every: Duration::from_secs(15),
            max_backoff: Duration::from_secs(120),
            settle_every: Duration::from_millis(600),
            // About 15 inbox and 10 chat fetches a minute at most, with bursts of 4 so a live
            // conversation still updates the moment the socket says so.
            inbox_budget: (4., Duration::from_secs(4)),
            thread_budget: (4., Duration::from_secs(6)),
        }
    }
}

impl Timing {
    fn inbox(&self, focused: bool, socket: bool) -> Duration {
        // Game mode: the socket still pokes on new messages; the fallback poll backs off.
        let base = if focused { self.inbox_every } else if crate::taskbar::game_running() { self.background_every * 3 } else { self.background_every };
        if socket { base.max(self.socket_every) } else { base }
    }

    fn thread(&self, socket: bool) -> Duration {
        // With the socket up, every change pokes us anyway: polling the open chat every 2.5 s on top
        // of that got accounts rate limited on Instagram's message query. A slow safety net is enough.
        if socket { self.socket_every * 8 } else { self.thread_every }
    }
}

/// A request budget: `cap` at once, then one more every `per`. Over budget a fetch waits for its
/// turn instead of going out: Instagram rate limits accounts that query too often.
struct Bucket {
    tokens: f32,
    cap: f32,
    per: Duration,
    at: Instant,
}

impl Bucket {
    fn new(cap: f32, per: Duration) -> Bucket {
        Bucket { tokens: cap, cap, per, at: Instant::now() }
    }

    /// Spend one now, or say when one will be there.
    fn take(&mut self, now: Instant) -> Result<(), Instant> {
        self.tokens = (self.tokens + now.saturating_duration_since(self.at).as_secs_f32() / self.per.as_secs_f32()).min(self.cap);
        self.at = now;
        if self.tokens >= 1. {
            self.tokens -= 1.;
            Ok(())
        } else {
            Err(now + self.per.mul_f32(1. - self.tokens))
        }
    }
}

enum Ctl {
    Focused(bool),
    Thread(Option<String>),
    Socket(bool),
    Poke,
    /// A message landed in this thread: the inbox now, and that chat first if it's open.
    Message(String),
    Stop,
}

/// Handle to the polling thread. Dropping it stops the thread.
pub struct Watch {
    tx: Sender<Ctl>,
}

impl Watch {
    /// `inbox` / `thread` do the fetching (blocking); `on_update` receives changes on the watch thread.
    pub fn start<I, T, U>(timing: Timing, inbox: I, thread: T, on_update: U) -> Watch
    where
        I: Fn() -> Result<Page<InboxThread>, String> + Send + 'static,
        T: Fn(&str) -> Result<Vec<DirectMessage>, String> + Send + 'static,
        U: Fn(Update) + Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        LIVE.lock().unwrap().push(tx.clone());
        std::thread::Builder::new()
            .name("dm-watch".into())
            .spawn(move || {
                let mut focused = false;
                let mut socket = SOCKET.load(Ordering::SeqCst);
                let mut open: Option<String> = None;
                let (mut last_inbox, mut last_thread) = (None, None);
                // Starts unfocused: the first background check waits a full interval (the app loads the inbox itself).
                let (mut next_inbox, mut next_thread) = (Instant::now() + timing.inbox(false, socket), Instant::now());
                let mut backoff = Duration::ZERO;
                let (mut inbox_budget, mut thread_budget) = (Bucket::new(timing.inbox_budget.0, timing.inbox_budget.1), Bucket::new(timing.thread_budget.0, timing.thread_budget.1));
                // Re-checks left of the open thread after a poke (it can lag the inbox).
                const SETTLE_TRIES: u8 = 3;
                let mut settle = 0u8;
                // Same for the inbox: a poke can arrive before Instagram's inbox query shows the change.
                let mut inbox_settle = 0u8;
                // A message for the open chat: fetch it before the inbox this round.
                let mut thread_first = false;
                loop {
                    // Unfocused: only the (slower) inbox timer runs, plus re-checks after a poke.
                    let thread_on = open.is_some() && (focused || settle > 0);
                    let due = if thread_on { next_inbox.min(next_thread) } else { next_inbox };
                    let msg = rx.recv_timeout(due.saturating_duration_since(Instant::now()));
                    match msg {
                        Ok(Ctl::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                        Ok(Ctl::Focused(f)) => {
                            // Refocusing counts as a poke.
                            if f && !focused {
                                next_inbox = Instant::now();
                                next_thread = Instant::now();
                            } else if !f && focused {
                                next_inbox = Instant::now() + timing.inbox(false, socket);
                            }
                            focused = f;
                            continue;
                        }
                        Ok(Ctl::Socket(up)) => {
                            // Dropped: anything since the last ping may have been missed, check now.
                            if !up && socket && backoff.is_zero() {
                                next_inbox = Instant::now();
                                next_thread = Instant::now();
                            }
                            socket = up;
                            continue;
                        }
                        Ok(Ctl::Thread(t)) => {
                            if t != open {
                                last_thread = None;
                                next_thread = Instant::now();
                            }
                            open = t;
                            continue;
                        }
                        // While backing off after errors, pokes wait for the backoff too. A poke only
                        // re-checks the inbox: most socket traffic is typing, presence or other chats,
                        // and the open chat is fetched only once the inbox shows it changed.
                        Ok(Ctl::Poke) if backoff.is_zero() => {
                            next_inbox = Instant::now();
                            inbox_settle = SETTLE_TRIES;
                            continue;
                        }
                        Ok(Ctl::Poke) => continue,
                        // The open chat got a message: fetch it before the inbox (it's what's on screen).
                        Ok(Ctl::Message(t)) if backoff.is_zero() => {
                            next_inbox = Instant::now();
                            inbox_settle = SETTLE_TRIES;
                            if open.as_deref() == Some(t.as_str()) {
                                next_thread = Instant::now();
                                settle = SETTLE_TRIES;
                                thread_first = true;
                            }
                            continue;
                        }
                        Ok(Ctl::Message(_)) => continue,
                        Err(RecvTimeoutError::Timeout) => {}
                    }
                    let now = Instant::now();
                    let mut failed = None;
                    // Thread first: the inbox waits for the next turn of the loop (a moment later).
                    let inbox_wait = std::mem::take(&mut thread_first) && open.is_some() && now >= next_thread;
                    if inbox_wait {
                        next_inbox = next_inbox.max(now + Duration::from_millis(1));
                    }
                    if inbox_wait {
                    } else if now >= next_inbox
                        && let Err(when) = inbox_budget.take(now)
                    {
                        next_inbox = when;
                    } else if now >= next_inbox {
                        match inbox() {
                            Ok(p) => {
                                let changed = last_inbox.as_ref() != Some(&p);
                                if changed {
                                    last_inbox = Some(p.clone());
                                    on_update(Update::Inbox(p));
                                    // Something moved in the inbox: the open chat may be what changed
                                    // (its own query can lag the inbox, hence the re-checks).
                                    if open.is_some() {
                                        next_thread = now;
                                        settle = SETTLE_TRIES;
                                    }
                                }
                                next_inbox = now + timing.inbox(focused, socket);
                                // Unchanged right after a poke: look again shortly (0.6, 1.2, 2.4 s).
                                if changed {
                                    inbox_settle = 0;
                                } else if inbox_settle > 0 {
                                    next_inbox = now + timing.settle_every * (1 << (SETTLE_TRIES - inbox_settle));
                                    inbox_settle -= 1;
                                }
                            }
                            Err(e) => failed = Some(e),
                        }
                    }
                    let thread_due = open.clone().filter(|_| (focused || settle > 0) && failed.is_none() && now >= next_thread);
                    let thread_due = match thread_due.map(|id| (id, thread_budget.take(now))) {
                        Some((_, Err(when))) => {
                            next_thread = when;
                            None
                        }
                        Some((id, Ok(()))) => Some(id),
                        None => None,
                    };
                    if let Some(id) = thread_due {
                        match thread(&id) {
                            Ok(m) => {
                                if last_thread.as_ref() != Some(&m) {
                                    last_thread = Some(m.clone());
                                    on_update(Update::Thread { id, messages: m });
                                    settle = 0;
                                    next_thread = now + timing.thread(socket);
                                } else if settle > 0 {
                                    next_thread = now + timing.settle_every * (1 << (SETTLE_TRIES - settle));
                                    settle -= 1;
                                } else {
                                    next_thread = now + timing.thread(socket);
                                }
                            }
                            Err(e) => failed = Some(e),
                        }
                    }
                    match failed {
                        None => backoff = Duration::ZERO,
                        Some(e) => {
                            backoff = (backoff * 2).max(timing.thread_every.min(timing.inbox_every)).min(timing.max_backoff);
                            next_inbox = now + backoff;
                            next_thread = now + backoff;
                            on_update(Update::Error(e));
                        }
                    }
                }
            })
            .expect("spawn dm-watch thread");
        Watch { tx }
    }

    /// Focused: full speed. Unfocused: inbox only, every `background_every`.
    pub fn set_focused(&self, focused: bool) {
        let _ = self.tx.send(Ctl::Focused(focused));
    }

    /// The thread on screen (its `InboxThread::id`), or `None` when no thread is open.
    pub fn set_thread(&self, id: Option<String>) {
        let _ = self.tx.send(Ctl::Thread(id));
    }

    /// Check right now (thread opened, message sent).
    pub fn poke(&self) {
        let _ = self.tx.send(Ctl::Poke);
    }
}

/// Every running watch, for `poke_all` and `set_socket`.
static LIVE: std::sync::Mutex<Vec<mpsc::Sender<Ctl>>> = std::sync::Mutex::new(Vec::new());
/// Instagram's chat socket is connected (watches started later read it too).
static SOCKET: AtomicBool = AtomicBool::new(false);

/// A message landed in `thread` (Instagram's client said so): every watch fetches it now. Still
/// within the request budgets, so a burst of messages can't turn into a burst of queries.
pub fn new_message(thread: &str) {
    LIVE.lock().unwrap().retain(|tx| tx.send(Ctl::Message(thread.to_owned())).is_ok());
}

/// Instagram pushed something: every watch checks now (stopped ones drop out).
pub fn poke_all() {
    LIVE.lock().unwrap().retain(|tx| tx.send(Ctl::Poke).is_ok());
}

/// The chat socket connected (`true`) or dropped (`false`): polling relaxes or tightens back.
pub fn set_socket(up: bool) {
    SOCKET.store(up, Ordering::SeqCst);
    LIVE.lock().unwrap().retain(|tx| tx.send(Ctl::Socket(up)).is_ok());
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.tx.send(Ctl::Stop);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    use super::*;

    const T: Timing = Timing {
        inbox_every: Duration::from_millis(60),
        thread_every: Duration::from_millis(30),
        background_every: Duration::from_millis(1000),
        socket_every: Duration::from_millis(1000),
        max_backoff: Duration::from_millis(200),
        settle_every: Duration::from_millis(20),
        inbox_budget: (1000., Duration::from_millis(1)),
        thread_budget: (1000., Duration::from_millis(1)),
    };

    #[test]
    fn socket_relaxes_polling_and_a_drop_checks_now() {
        let socket = |w: &Watch, up: bool| w.tx.send(Ctl::Socket(up)).unwrap();
        let (thread_calls, inbox_calls) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (tc, ic) = (thread_calls.clone(), inbox_calls.clone());
        let w = Watch::start(T, move || { ic.fetch_add(1, Ordering::SeqCst); Ok(page(0)) }, move |_| { tc.fetch_add(1, Ordering::SeqCst); Ok(vec![]) }, |_| {});
        w.set_thread(Some("t".into()));
        w.set_focused(true);
        std::thread::sleep(Duration::from_millis(50));
        socket(&w, true);
        // Checks already scheduled at the old pace run once more, then the relaxed pace applies.
        std::thread::sleep(Duration::from_millis(100));
        let (t0, i0) = (thread_calls.load(Ordering::SeqCst), inbox_calls.load(Ordering::SeqCst));
        std::thread::sleep(Duration::from_millis(250));
        // Unrelaxed, 250 ms would be ~8 thread and ~4 inbox checks; relaxed, none fall due.
        assert_eq!((thread_calls.load(Ordering::SeqCst), inbox_calls.load(Ordering::SeqCst)), (t0, i0), "socket up: polling relaxes");
        socket(&w, false);
        std::thread::sleep(Duration::from_millis(20));
        assert!(inbox_calls.load(Ordering::SeqCst) > i0 && thread_calls.load(Ordering::SeqCst) > t0, "socket drop: checks now");
        std::thread::sleep(Duration::from_millis(150));
        assert!(thread_calls.load(Ordering::SeqCst) >= t0 + 3, "and polls at the normal pace again");
    }

    #[test]
    fn poke_rechecks_a_lagging_thread_even_unfocused() {
        // A message lands: the inbox shows it, but the thread query lags (first fetch still old).
        let calls = Arc::new(AtomicUsize::new(0));
        let fresh_from = Arc::new(AtomicUsize::new(usize::MAX));
        let updates = Arc::new(Mutex::new(Vec::new()));
        let (c, f, u) = (calls.clone(), fresh_from.clone(), updates.clone());
        let f2 = fresh_from.clone();
        let msg = |id: &str| vec![DirectMessage { id: id.into(), ..Default::default() }];
        let w = Watch::start(T, move || Ok(page(usize::from(f2.load(Ordering::SeqCst) != usize::MAX))), move |_| Ok(msg(if c.fetch_add(1, Ordering::SeqCst) >= f.load(Ordering::SeqCst) { "new" } else { "old" })), move |x| u.lock().unwrap().push(x));
        w.tx.send(Ctl::Socket(true)).unwrap();
        w.set_thread(Some("t".into()));
        w.set_focused(true);
        std::thread::sleep(Duration::from_millis(60));
        // Unfocused, with the socket up the plain thread timer is 500 ms away.
        w.set_focused(false);
        fresh_from.store(calls.load(Ordering::SeqCst) + 1, Ordering::SeqCst);
        w.poke();
        std::thread::sleep(Duration::from_millis(120));
        let got = updates.lock().unwrap().iter().any(|x| matches!(x, Update::Thread { messages, .. } if messages[0].id == "new"));
        assert!(got, "the lagging thread is re-checked within the settle window");
    }

    fn thread_(n: usize) -> InboxThread {
        InboxThread { id: "t".into(), thread_key: "k".into(), title: String::new(), usernames: vec![], avatar_urls: vec![], user_ids: vec![], last_activity_ms: n as i64, unread: false, muted: false, viewer_fbid: String::new(), last_message: None, reaction_preview: None, is_group: false, pinned: false, viewer_read_ms: 0, seen_by_others_ms: 0, image_url: String::new() , nicknames: vec![], viewer_nickname: String::new(), user_fbids: vec![], thread_id: String::new()}
    }

    fn page(n: usize) -> Page<InboxThread> {
        Page { items: vec![thread_(n)], next_cursor: None }
    }

    #[test]
    fn slow_until_focused_then_polls_and_dedups() {
        let calls = Arc::new(AtomicUsize::new(0));
        let updates = Arc::new(Mutex::new(Vec::new()));
        let (c, u) = (calls.clone(), updates.clone());
        let w = Watch::start(T, move || { c.fetch_add(1, Ordering::SeqCst); Ok(page(1)) }, |_| Ok(vec![]), move |x| u.lock().unwrap().push(x));
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(calls.load(Ordering::SeqCst), 0, "background pace while unfocused");

        w.set_focused(true);
        std::thread::sleep(Duration::from_millis(200));
        let n = calls.load(Ordering::SeqCst);
        assert!((3..=6).contains(&n), "polls on its interval, got {n}");
        assert_eq!(updates.lock().unwrap().len(), 1, "an unchanged inbox is sent once");

        w.set_focused(false);
        std::thread::sleep(Duration::from_millis(30));
        let paused = calls.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(calls.load(Ordering::SeqCst), paused, "slows to the background pace when unfocused");
    }

    #[test]
    fn poke_without_an_inbox_change_leaves_the_chat_alone() {
        // Typing, presence, other chats: the socket pokes, the inbox is unchanged, no chat fetch.
        let thread_calls = Arc::new(AtomicUsize::new(0));
        let tc = thread_calls.clone();
        let slow = Timing { thread_every: Duration::from_secs(60), ..T };
        let w = Watch::start(slow, || Ok(page(0)), move |_| { tc.fetch_add(1, Ordering::SeqCst); Ok(vec![]) }, |_| {});
        w.set_thread(Some("t".into()));
        w.set_focused(true);
        std::thread::sleep(Duration::from_millis(50));
        let before = thread_calls.load(Ordering::SeqCst);
        for _ in 0..5 {
            w.poke();
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(thread_calls.load(Ordering::SeqCst), before);
    }

    #[test]
    fn poke_rechecks_a_lagging_inbox() {
        // The socket pokes, but Instagram's inbox shows the new message only on the second look.
        let calls = Arc::new(AtomicUsize::new(0));
        let updates = Arc::new(AtomicUsize::new(0));
        let (c, u) = (calls.clone(), updates.clone());
        let slow = Timing { inbox_every: Duration::from_secs(60), socket_every: Duration::from_secs(60), ..T };
        let w = Watch::start(slow, move || Ok(page(usize::from(c.fetch_add(1, Ordering::SeqCst) >= 2))), |_| Ok(vec![]), move |x| if matches!(x, Update::Inbox(_)) { u.fetch_add(1, Ordering::SeqCst); });
        w.set_focused(true);
        std::thread::sleep(Duration::from_millis(50));
        w.poke();
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(updates.load(Ordering::SeqCst), 2, "the first look after the poke is stale; a re-check finds the change");
    }

    #[test]
    fn budget_caps_a_poke_storm() {
        let inbox_calls = Arc::new(AtomicUsize::new(0));
        let ic = inbox_calls.clone();
        let tight = Timing { inbox_every: Duration::from_secs(60), inbox_budget: (3., Duration::from_secs(60)), ..T };
        let w = Watch::start(tight, move || { ic.fetch_add(1, Ordering::SeqCst); Ok(page(0)) }, |_| Ok(vec![]), |_| {});
        w.set_focused(true);
        for _ in 0..20 {
            w.poke();
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(inbox_calls.load(Ordering::SeqCst), 3, "20 pokes, a burst of 3, the rest wait their turn");
    }

    #[test]
    fn poke_checks_immediately() {
        let calls = Arc::new(AtomicUsize::new(0));
        let c = calls.clone();
        let slow = Timing { inbox_every: Duration::from_secs(60), ..T };
        let w = Watch::start(slow, move || Ok(page(c.fetch_add(1, Ordering::SeqCst))), |_| Ok(vec![]), |_| {});
        w.set_focused(true);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        w.poke();
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn open_thread_polls_faster_and_errors_back_off() {
        let thread_calls = Arc::new(AtomicUsize::new(0));
        let inbox_calls = Arc::new(AtomicUsize::new(0));
        let (tc, ic) = (thread_calls.clone(), inbox_calls.clone());
        let w = Watch::start(T, move || { ic.fetch_add(1, Ordering::SeqCst); Ok(page(0)) }, move |_| { tc.fetch_add(1, Ordering::SeqCst); Ok(vec![]) }, |_| {});
        w.set_thread(Some("t".into()));
        w.set_focused(true);
        std::thread::sleep(Duration::from_millis(200));
        assert!(thread_calls.load(Ordering::SeqCst) > inbox_calls.load(Ordering::SeqCst), "thread polls more often");
        drop(w);

        let errs = Arc::new(AtomicUsize::new(0));
        let e = errs.clone();
        let w = Watch::start(T, || Err("offline".into()), |_| Ok(vec![]), move |x| if matches!(x, Update::Error(_)) { e.fetch_add(1, Ordering::SeqCst); });
        w.set_focused(true);
        std::thread::sleep(Duration::from_millis(400));
        // Without backoff a 60 ms interval would fail ~7 times in 400 ms; doubling from 30 ms allows ~4.
        let n = errs.load(Ordering::SeqCst);
        assert!((2..=5).contains(&n), "backs off on errors, got {n}");
    }
}

#[cfg(test)]
mod budget_tests {
    use super::*;

    #[test]
    fn bucket_bursts_then_paces() {
        let t0 = Instant::now();
        let mut b = Bucket::new(4., Duration::from_secs(6));
        for _ in 0..4 {
            assert!(b.take(t0).is_ok());
        }
        let wait = b.take(t0).unwrap_err();
        assert!(wait > t0 + Duration::from_secs(5) && wait <= t0 + Duration::from_secs(6));
        assert!(b.take(t0 + Duration::from_secs(6)).is_ok());
        assert!(b.take(t0 + Duration::from_secs(6)).is_err());
    }
}
