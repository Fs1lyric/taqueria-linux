//! Call controls that work while a game has focus: Ctrl+Shift+M / Ctrl+Shift+D as Windows-wide
//! hotkeys, and push-to-talk on any key or mouse button. Only armed during a call, so the rest of
//! the time those keys belong to other apps.

use std::sync::{
    OnceLock,
    atomic::{AtomicBool, AtomicU32, Ordering},
};
use std::time::{Duration, Instant};

use windows::Win32::{
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyNameTextW, MAPVK_VK_TO_VSC, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MapVirtualKeyW, RegisterHotKey, UnregisterHotKey},
        WindowsAndMessaging::{GetMessageW, MSG, PostThreadMessageW, WM_APP, WM_HOTKEY},
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hotkey {
    Mute,
    /// Push-to-talk held (`true`) or let go.
    Talk(bool),
}

/// Push-to-talk key (Windows virtual-key code); 0 is off.
pub static PTT_KEY: AtomicU32 = AtomicU32::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static THREAD: AtomicU32 = AtomicU32::new(0);
const ARM: u32 = WM_APP + 1;
const MUTE_ID: i32 = 1;

/// Start listening (once per process). `on` runs on a worker thread; forward it.
pub fn start(on: impl Fn(Hotkey) + Send + Sync + 'static) {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }
    let on = std::sync::Arc::new(on);
    let hot = on.clone();
    // Global hotkeys: registered on this thread, so WM_HOTKEY arrives in its queue.
    std::thread::Builder::new()
        .name("hotkeys".into())
        .spawn(move || unsafe {
            THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                match msg.message {
                    ARM if msg.wParam.0 == 1 => {
                        if RegisterHotKey(None, MUTE_ID, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, 'M' as u32).is_err() {
                            eprintln!("[hotkey] Ctrl+Shift+M is taken by another app");
                        }
                    }
                    ARM => {
                        let _ = UnregisterHotKey(None, MUTE_ID);
                    }
                    WM_HOTKEY if msg.wParam.0 as i32 == MUTE_ID => hot(Hotkey::Mute),
                    _ => {}
                }
            }
        })
        .expect("spawn hotkey thread");
    // Push-to-talk: GetAsyncKeyState sees keys and mouse buttons whatever has focus. Polled only
    // during a call with a key set; ~60 checks a second is well under a frame of delay.
    std::thread::Builder::new()
        .name("push-to-talk".into())
        .spawn(move || {
            let mut held = false;
            loop {
                let vk = PTT_KEY.load(Ordering::Relaxed);
                if vk == 0 || !ACTIVE.load(Ordering::Relaxed) {
                    if held {
                        held = false;
                        on(Hotkey::Talk(false));
                    }
                    std::thread::sleep(Duration::from_millis(250));
                    continue;
                }
                let down = is_down(vk);
                if down != held {
                    held = down;
                    on(Hotkey::Talk(down));
                }
                std::thread::sleep(Duration::from_millis(16));
            }
        })
        .expect("spawn push-to-talk thread");
}

/// Arm the hotkeys and push-to-talk for a call, or put them away.
pub fn set_active(on: bool) {
    if ACTIVE.swap(on, Ordering::SeqCst) == on {
        return;
    }
    let t = THREAD.load(Ordering::SeqCst);
    if t != 0 {
        unsafe {
            let _ = PostThreadMessageW(t, ARM, windows::Win32::Foundation::WPARAM(on as usize), windows::Win32::Foundation::LPARAM(0));
        }
    }
}

fn is_down(vk: u32) -> bool {
    (unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000) != 0
}

/// Wait (blocking, up to 10 s) for the next key or mouse button press and return it; `None` on
/// Esc or timeout. The left button is skipped: it's the click that started this.
pub fn capture() -> Option<u32> {
    let keys = || (2u32..=254).filter(|&vk| !matches!(vk, 0x10..=0x12) && is_down(vk)).collect::<Vec<_>>();
    // Let go of whatever is held now (Enter that activated the button, say) first.
    let start = Instant::now();
    while !keys().is_empty() && start.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(16));
    }
    while start.elapsed() < Duration::from_secs(10) {
        if let Some(&vk) = keys().first() {
            return (vk != 0x1B).then_some(vk);
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    None
}

/// What to call a key in the UI: "Mouse 4", "Caps Lock", "V".
pub fn key_name(vk: u32) -> String {
    match vk {
        0 => return "Off".into(),
        2 => return "Right mouse button".into(),
        4 => return "Middle mouse button".into(),
        5 => return "Mouse 4".into(),
        6 => return "Mouse 5".into(),
        _ => {}
    }
    unsafe {
        let scan = MapVirtualKeyW(vk, MAPVK_VK_TO_VSC);
        let mut buf = [0u16; 64];
        let n = GetKeyNameTextW((scan << 16) as i32, &mut buf);
        if n > 0 { String::from_utf16_lossy(&buf[..n as usize]) } else { format!("Key {vk}") }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn mouse_buttons_have_names() {
        assert_eq!(super::key_name(5), "Mouse 4");
        assert_eq!(super::key_name(0), "Off");
    }
}
