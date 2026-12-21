//! What recent requests said about the network and the session. The app's banner reads `state()`;
//! screens wrap a load in `track` to learn why it came back empty.

use std::{cell::RefCell, sync::atomic::{AtomicU8, Ordering}};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Health {
    Online,
    /// The fetch itself failed (status 0): no network.
    Offline,
    /// 401, `login_required` or `checkpoint_required`: the session is gone.
    LoggedOut,
}

static STATE: AtomicU8 = AtomicU8::new(0);

thread_local! {
    static LAST: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Cleared by the next successful (2xx) request.
pub fn state() -> Health {
    match STATE.load(Ordering::Relaxed) {
        1 => Health::Offline,
        2 => Health::LoggedOut,
        _ => Health::Online,
    }
}

fn set(h: Health, why: String) {
    STATE.store(h as u8, Ordering::Relaxed);
    LAST.with(|l| *l.borrow_mut() = Some(why));
}

/// Record one response; called for every request.
pub(crate) fn note(status: u16, body: &str) {
    match status {
        0 => set(Health::Offline, "You're offline.".into()),
        401 => set(Health::LoggedOut, "You've been logged out.".into()),
        400..=599 if body.contains("login_required") || body.contains("checkpoint_required") => set(Health::LoggedOut, "You've been logged out.".into()),
        200..=299 => STATE.store(0, Ordering::Relaxed),
        s => LAST.with(|l| *l.borrow_mut() = Some(format!("Instagram answered with an error (HTTP {s})."))),
    }
}

/// Instagram is rate limiting one of its queries for this account.
pub(crate) fn rate_limited(wait: std::time::Duration) {
    let mins = wait.as_secs().div_ceil(60).max(1);
    LAST.with(|l| *l.borrow_mut() = Some(format!("Instagram is limiting this account for a bit. Trying again in {mins} min.")));
}

/// The home page came back without session tokens: signed out.
pub(crate) fn signed_out() {
    set(Health::LoggedOut, "You've been logged out.".into());
}

/// The user signed in again on Instagram's login window.
pub fn logged_in() {
    STATE.store(0, Ordering::Relaxed);
}

/// Run a blocking load; the reason of the last failed request made on this thread during it, if any.
pub fn track<T>(f: impl FnOnce() -> T) -> (T, Option<String>) {
    LAST.with(|l| *l.borrow_mut() = None);
    let v = f();
    (v, LAST.with(|l| l.borrow_mut().take()))
}
