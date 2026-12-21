//! One-click installer for taqueria, per user (no admin): copies the app to
//! `%LOCALAPPDATA%\Programs\taqueria`, adds a Start menu shortcut and an entry in Settings → Apps,
//! then starts it. The same exe, copied next to the app as `uninstall.exe`, is the uninstaller.
#![windows_subsystem = "windows"]

use std::{env, fs, os::windows::process::CommandExt, path::{Path, PathBuf}, process::Command};

use windows::{
    Win32::{
        System::{
            Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile},
            Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_DWORD, REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW, RRF_RT_REG_SZ},
        },
        UI::{
            Shell::{IShellLinkW, ShellLink},
            WindowsAndMessaging::{IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_YESNO, MESSAGEBOX_STYLE, MessageBoxW},
        },
    },
    core::{HSTRING, Interface},
};

/// Helpers run without flashing a console window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const APP: &[u8] = include_bytes!(env!("TAQUERIA_APP_EXE"));
const NAME: &str = "taqueria";
const EXE: &str = "taqueria.exe";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\taqueria";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Toast identity the app registers on first run (net::toast::AUMID).
const AUMID_KEY: &str = r"Software\Classes\AppUserModelId\Lumen.Desktop";
const WEBVIEW2: &str = r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

fn main() {
    let result = if env::args().any(|a| a == "--uninstall") { uninstall() } else { install() };
    if let Err(e) = result {
        message(&format!("Something went wrong:\n\n{e}"), MB_OK | MB_ICONERROR);
    }
}

fn message(text: &str, style: MESSAGEBOX_STYLE) -> i32 {
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(NAME), style).0 }
}

fn install_dir() -> PathBuf {
    PathBuf::from(env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA")).join("Programs").join(NAME)
}

fn shortcut() -> PathBuf {
    PathBuf::from(env::var_os("APPDATA").expect("APPDATA")).join(r"Microsoft\Windows\Start Menu\Programs").join(format!("{NAME}.lnk"))
}

/// Close a running taqueria so its exe can be replaced or removed.
fn stop_running() {
    let _ = Command::new("taskkill").args(["/IM", EXE, "/F"]).creation_flags(CREATE_NO_WINDOW).output();
    std::thread::sleep(std::time::Duration::from_millis(400));
}

fn set_str(key: &str, name: &str, value: &str) -> windows::core::Result<()> {
    let wide: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), REG_SZ.0, Some(wide.as_ptr().cast()), (wide.len() * 2) as u32).ok() }
}

fn set_dword(key: &str, name: &str, value: u32) -> windows::core::Result<()> {
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), REG_DWORD.0, Some((&value as *const u32).cast()), 4).ok() }
}

fn has_value(root: HKEY, key: &str, name: &str) -> bool {
    let mut buf = [0u16; 64];
    let mut len = (buf.len() * 2) as u32;
    unsafe { RegGetValueW(root, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut len)).is_ok() }
}

fn install() -> Result<(), String> {
    let dir = install_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
    stop_running();
    let app = dir.join(EXE);
    fs::write(&app, APP).map_err(|e| format!("Couldn't write {}: {e}", app.display()))?;
    let uninstaller = dir.join("uninstall.exe");
    let me = env::current_exe().map_err(|e| e.to_string())?;
    if me != uninstaller {
        fs::copy(&me, &uninstaller).map_err(|e| format!("Couldn't write the uninstaller: {e}"))?;
    }
    make_shortcut(&shortcut(), &app, &dir).map_err(|e| format!("Couldn't create the Start menu shortcut: {e}"))?;
    register(&dir, &app, &uninstaller).map_err(|e| format!("Couldn't register with Windows: {e}"))?;

    // The app draws its login in WebView2, which Windows 11 ships but some Windows 10 installs lack.
    if !has_value(HKEY_LOCAL_MACHINE, WEBVIEW2, "pv") && !has_value(HKEY_CURRENT_USER, &WEBVIEW2.replace(r"WOW6432Node\", ""), "pv") {
        message(
            "taqueria is installed, but it needs Microsoft's WebView2 Runtime, which this PC doesn't have yet.\n\nGet the \"Evergreen Bootstrapper\" from Microsoft's WebView2 page, run it, then open taqueria from the Start menu.",
            MB_OK | MB_ICONINFORMATION,
        );
        return Ok(());
    }
    Command::new(&app).current_dir(&dir).spawn().map_err(|e| format!("Installed, but couldn't start taqueria: {e}"))?;
    Ok(())
}

fn make_shortcut(lnk: &Path, target: &Path, dir: &Path) -> windows::core::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(target.as_os_str()))?;
        link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        link.SetIconLocation(&HSTRING::from(target.as_os_str()), 0)?;
        link.SetDescription(&HSTRING::from("Instagram for your PC"))?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(lnk.as_os_str()), true)
    }
}

/// The entry in Settings → Apps (and Control Panel's "Programs and Features").
fn register(dir: &Path, app: &Path, uninstaller: &Path) -> windows::core::Result<()> {
    set_str(UNINSTALL_KEY, "DisplayName", NAME)?;
    set_str(UNINSTALL_KEY, "DisplayVersion", env!("CARGO_PKG_VERSION"))?;
    set_str(UNINSTALL_KEY, "Publisher", "3otxe")?;
    set_str(UNINSTALL_KEY, "DisplayIcon", &format!("{},0", app.display()))?;
    set_str(UNINSTALL_KEY, "InstallLocation", &dir.display().to_string())?;
    set_str(UNINSTALL_KEY, "UninstallString", &format!("\"{}\" --uninstall", uninstaller.display()))?;
    set_str(UNINSTALL_KEY, "URLInfoAbout", "https://github.com/3otxe/taqueria")?;
    set_dword(UNINSTALL_KEY, "NoModify", 1)?;
    set_dword(UNINSTALL_KEY, "NoRepair", 1)?;
    set_dword(UNINSTALL_KEY, "EstimatedSize", (APP.len() / 1024) as u32)
}

fn uninstall() -> Result<(), String> {
    if message("Uninstall taqueria?", MB_YESNO | MB_ICONQUESTION) != IDYES.0 {
        return Ok(());
    }
    let wipe = message("Also delete your sign-ins, settings and cache?\n\nChoose No to keep them for a reinstall.", MB_YESNO | MB_ICONQUESTION) == IDYES.0;
    stop_running();
    let _ = fs::remove_file(shortcut());
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(UNINSTALL_KEY));
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN_KEY), &HSTRING::from(NAME));
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(AUMID_KEY));
    }
    let dir = install_dir();
    let _ = fs::remove_file(dir.join(EXE));
    if wipe && let Some(local) = env::var_os("LOCALAPPDATA") {
        let _ = fs::remove_dir_all(PathBuf::from(local).join("Lumen"));
    }
    message("taqueria was uninstalled.", MB_OK | MB_ICONINFORMATION);
    // This exe is still running from the folder: let cmd remove it once we've exited.
    // raw_arg: cmd /C has its own quoting rules.
    let _ = Command::new("cmd").raw_arg(format!("/C ping -n 3 127.0.0.1 >nul & rmdir /S /Q \"{}\"", dir.display())).creation_flags(CREATE_NO_WINDOW).spawn();
    Ok(())
}
