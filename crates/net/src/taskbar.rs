//! The taskbar button: an unread badge, a flash when a DM lands while you're elsewhere, and the
//! jump list. Also game mode: Windows' own "a fullscreen app is running" state.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use windows::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateCompatibleDC, CreateDIBSection, CreateFontW, DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject,
        DrawTextW, FW_BOLD, HGDIOBJ, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
    },
    System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize},
    UI::{
        Shell::{ITaskbarList3, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState, TaskbarList},
        WindowsAndMessaging::{CreateIconIndirect, DestroyIcon, FLASHW_TIMERNOFG, FLASHW_TRAY, FLASHWINFO, FlashWindowEx, HICON, ICONINFO},
    },
};
use windows_core::{HSTRING, PCWSTR};

/// Game mode is on in settings (the app sets it at start and when you flip it).
pub static GAME_MODE: AtomicBool = AtomicBool::new(true);

/// A fullscreen game (or presentation) is running and game mode is on: stay quiet and poll less.
pub fn game_running() -> bool {
    GAME_MODE.load(Ordering::Relaxed) && unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_BUSY || s == QUNS_PRESENTATION_MODE)
}

/// Flash the taskbar button until the window comes to the front.
pub fn flash() {
    let Some(hwnd) = crate::tray::main_window() else { return };
    let info = FLASHWINFO { cbSize: size_of::<FLASHWINFO>() as u32, hwnd, dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG, uCount: 0, dwTimeout: 0 };
    unsafe {
        let _ = FlashWindowEx(&info);
    }
}

/// Show `n` unread chats on the taskbar button (none at 0). Cheap to call every frame: only a
/// change does any work, on its own thread.
pub fn set_badge(n: u32) {
    static SHOWN: AtomicU32 = AtomicU32::new(0);
    if SHOWN.swap(n, Ordering::Relaxed) == n {
        return;
    }
    let Some(hwnd) = crate::tray::main_window() else {
        // No window yet: try again on the next call.
        SHOWN.store(u32::MAX, Ordering::Relaxed);
        return;
    };
    let hwnd = hwnd.0 as isize;
    std::thread::spawn(move || unsafe {
        let hwnd = HWND(hwnd as _);
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        if let Ok(bar) = CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER) {
            let _ = bar.HrInit();
            if n == 0 {
                let _ = bar.SetOverlayIcon(hwnd, HICON::default(), PCWSTR::null());
            } else if let Some(icon) = badge_icon(&if n > 9 { "9+".to_owned() } else { n.to_string() }) {
                let _ = bar.SetOverlayIcon(hwnd, icon, &HSTRING::from(format!("{n} unread chats")));
                let _ = DestroyIcon(icon);
            }
        }
        if init {
            CoUninitialize();
        }
    });
}

/// A 32 px red disc with `label` in white, as an icon.
fn badge_icon(label: &str) -> Option<HICON> {
    const S: i32 = 32;
    unsafe {
        let dc = CreateCompatibleDC(None);
        let bmi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: S, biHeight: -S, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        // The label alone, white on black, so its anti-aliasing can be read back as coverage.
        let mut bits = std::ptr::null_mut();
        let Ok(dib) = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            return None;
        };
        let old = SelectObject(dc, HGDIOBJ(dib.0));
        let font = CreateFontW(if label.len() > 1 { -19 } else { -23 }, 0, 0, 0, FW_BOLD.0 as i32, 0, 0, 0, Default::default(), Default::default(), Default::default(), Default::default(), 0, &HSTRING::from("Segoe UI"));
        let old_font = SelectObject(dc, HGDIOBJ(font.0));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, windows::Win32::Foundation::COLORREF(0x00ff_ffff));
        let mut text: Vec<u16> = label.encode_utf16().collect();
        let mut rect = windows::Win32::Foundation::RECT { left: 0, top: 0, right: S, bottom: S };
        DrawTextW(dc, &mut text, &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        SelectObject(dc, old_font);
        let _ = DeleteObject(HGDIOBJ(font.0));
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
        // Disc (Instagram's badge red), anti-aliased edge, label blended in by coverage.
        let px = std::slice::from_raw_parts_mut(bits as *mut u32, (S * S) as usize);
        let (r0, g0, b0) = (0xffu32, 0x30u32, 0x40u32);
        let c = S as f32 / 2.;
        for y in 0..S {
            for x in 0..S {
                let i = (y * S + x) as usize;
                let d = ((x as f32 + 0.5 - c).powi(2) + (y as f32 + 0.5 - c).powi(2)).sqrt();
                let a = (c - d).clamp(0., 1.);
                let t = (px[i] & 0xff) as u32;
                let mix = |base: u32| (base * (255 - t) + 255 * t) / 255;
                px[i] = ((a * 255.) as u32) << 24 | mix(r0) << 16 | mix(g0) << 8 | mix(b0);
            }
        }
        let mask = CreateBitmap(S, S, 1, 1, None);
        let info = ICONINFO { fIcon: true.into(), hbmMask: mask, hbmColor: dib, ..Default::default() };
        let icon = CreateIconIndirect(&info).ok();
        let _ = DeleteObject(HGDIOBJ(mask.0));
        let _ = DeleteObject(HGDIOBJ(dib.0));
        icon
    }
}

/// Jump list targets: (`--go` value, title). The running copy receives them through the tray
/// window (see `tray::claim_single_instance`); a fresh launch reads its own arguments.
pub const JUMPS: [(&str, &str); 4] = [("home", "Home"), ("messages", "Messages"), ("notifications", "Notifications"), ("new-message", "New message")];

/// `--go <target>` from this process's arguments, as 1-based index into [`JUMPS`] (0: none).
pub fn go_arg() -> usize {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == "--go").and_then(|i| args.get(i + 1)).and_then(|g| JUMPS.iter().position(|(k, _)| k == g)).map_or(0, |i| i + 1)
}

/// Register the jump list's tasks (right-click on the taskbar button). Blocking; run it off the UI thread.
pub fn set_jump_list() -> Result<(), String> {
    use windows::Win32::{
        Storage::EnhancedStorage::PKEY_Title,
        System::{
            Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0},
            Variant::VT_LPWSTR,
        },
        UI::Shell::{
            Common::{IObjectArray, IObjectCollection},
            DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW,
            PropertiesSystem::IPropertyStore,
            ShellLink,
        },
    };
    use windows_core::{Interface, PWSTR};
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let r = (|| -> windows_core::Result<()> {
            let list: ICustomDestinationList = CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
            let mut slots = 0u32;
            let _removed: IObjectArray = list.BeginList(&mut slots)?;
            let tasks: IObjectCollection = CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
            for (key, title) in JUMPS {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                link.SetPath(&HSTRING::from(exe.as_os_str()))?;
                link.SetArguments(&HSTRING::from(format!("--go {key}")))?;
                link.SetIconLocation(&HSTRING::from(exe.as_os_str()), 0)?;
                let store: IPropertyStore = link.cast()?;
                // The title lives in a PROPVARIANT that borrows `wide`; never cleared, so nothing frees it.
                let mut wide: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
                let value = PROPVARIANT {
                    Anonymous: PROPVARIANT_0 {
                        Anonymous: std::mem::ManuallyDrop::new(PROPVARIANT_0_0 { vt: VT_LPWSTR, Anonymous: PROPVARIANT_0_0_0 { pwszVal: PWSTR(wide.as_mut_ptr()) }, ..Default::default() }),
                    },
                };
                store.SetValue(&PKEY_Title, &value)?;
                store.Commit()?;
                std::mem::forget(value);
                tasks.AddObject(&link)?;
            }
            list.AddUserTasks(&tasks.cast::<IObjectArray>()?)?;
            list.CommitList()
        })();
        if init {
            CoUninitialize();
        }
        r.map_err(|e| e.to_string())
    }
}
