//! Call controls that work while a game has focus. Wayland doesn't let an app grab keys
//! system-wide, so the compositor does: bind keys to `taqueria --mute`, or to
//! `taqueria --talk down` / `taqueria --talk up` for push-to-talk (Hyprland: `bind` and `bindr`),
//! and the running taqueria gets them over its single-instance socket. Only acted on during a
//! call, so the rest of the time those binds do nothing.

use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, AtomicU32, Ordering},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hotkey {
    /// Toggle your microphone.
    Mute,
    /// Push-to-talk pressed (`true`) or released.
    Talk(bool),
}

/// The push-to-talk key picked in settings. On Linux the key itself lives in the compositor's
/// binds; this only remembers that push-to-talk is wanted.
pub static PTT_KEY: AtomicU32 = AtomicU32::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static HANDLER: OnceLock<Arc<dyn Fn(Hotkey) + Send + Sync>> = OnceLock::new();

/// Where hotkeys go (once per process). `on` runs on a background thread; forward it.
pub fn start(on: impl Fn(Hotkey) + Send + Sync + 'static) {
    let _ = HANDLER.set(Arc::new(on));
}

/// Arm the hotkeys for a call, or put them away.
pub fn set_active(on: bool) {
    ACTIVE.store(on, Ordering::SeqCst);
}

/// A hotkey arrived (from the socket); passed on only during a call.
pub(crate) fn fire(h: Hotkey) {
    if ACTIVE.load(Ordering::SeqCst)
        && let Some(f) = HANDLER.get()
    {
        f(h);
    }
}

/// Picking a key by pressing it needs a system-wide key grab, which Wayland doesn't allow:
/// always `None`. Push-to-talk is bound in the compositor instead (see the module docs).
pub fn capture() -> Option<u32> {
    std::thread::sleep(std::time::Duration::from_millis(300));
    None
}

/// What to call a key in the UI.
pub fn key_name(vk: u32) -> String {
    match vk {
        0 => "Off".into(),
        2 => "Right mouse button".into(),
        4 => "Middle mouse button".into(),
        5 => "Mouse 4".into(),
        6 => "Mouse 5".into(),
        _ => "Compositor bind (taqueria --talk)".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_buttons_have_names() {
        assert_eq!(key_name(5), "Mouse 4");
        assert_eq!(key_name(0), "Off");
    }

    #[test]
    fn only_fires_during_a_call() {
        static GOT: AtomicU32 = AtomicU32::new(0);
        start(|_| {
            GOT.fetch_add(1, Ordering::SeqCst);
        });
        fire(Hotkey::Mute);
        assert_eq!(GOT.load(Ordering::SeqCst), 0);
        set_active(true);
        fire(Hotkey::Mute);
        set_active(false);
        assert_eq!(GOT.load(Ordering::SeqCst), 1);
    }
}
