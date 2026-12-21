//! Windows' own look: app light/dark mode and the accent color, plus a change hook.

use std::sync::OnceLock;
use windows::{
    UI::ViewManagement::{UIColorType, UISettings},
    Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
    core::w,
};

/// The user's Windows accent color as 0xRRGGBB.
pub fn windows_accent() -> Option<u32> {
    let c = UISettings::new().ok()?.GetColorValue(UIColorType::Accent).ok()?;
    Some(u32::from(c.R) << 16 | u32::from(c.G) << 8 | u32::from(c.B))
}

/// Windows' "app mode" is dark (Settings > Personalization > Colors).
pub fn system_dark() -> bool {
    let mut v = 1u32;
    let mut n = 4u32;
    // SAFETY: `v`/`n` outlive the call and `n` is the size of `v`.
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"), w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as _), Some(&mut n)) };
    r.is_ok() && v == 0
}

static SETTINGS: OnceLock<UISettings> = OnceLock::new();

/// Call `f` (on a Windows worker thread: just flag and wake, don't touch UI) whenever the system
/// colors, accent or app mode change. Call once.
pub fn watch(f: impl Fn() + Send + 'static) {
    let Ok(s) = UISettings::new() else { return };
    let f = std::sync::Mutex::new(f);
    // The registration stays alive as long as `s` does: keep it for the whole process.
    let _ = s.ColorValuesChanged(&windows::Foundation::TypedEventHandler::new(move |_, _| {
        (f.lock().unwrap())();
        Ok(())
    }));
    let _ = SETTINGS.set(s);
}
