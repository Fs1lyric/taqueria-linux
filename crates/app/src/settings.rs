//! Lumen's own small settings (zoom, theme, sound...), in `%LOCALAPPDATA%\Lumen\settings.json`.

use std::path::PathBuf;

fn path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("Lumen").join(if crate::demo::on() { "settings-demo.json" } else { "settings.json" })
}

/// Parsed once, then served from memory (render paths read these); every write refreshes it.
static CACHE: std::sync::Mutex<Option<serde_json::Value>> = std::sync::Mutex::new(None);

fn read() -> serde_json::Value {
    CACHE.lock().unwrap().get_or_insert_with(|| std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(|| serde_json::json!({}))).clone()
}

fn write(v: &serde_json::Value) {
    *CACHE.lock().unwrap() = Some(v.clone());
    let _ = std::fs::write(path(), v.to_string());
}

/// The zoom you left Lumen at.
pub fn zoom() -> Option<f32> {
    read()["zoom"].as_f64().map(|z| z as f32)
}

/// Where the window was last: (x, y, width, height) in logical px, and whether it was maximized.
pub fn window_bounds() -> Option<([f32; 4], bool)> {
    let w = &read()["window"];
    let b: Vec<f32> = w["bounds"].as_array()?.iter().filter_map(|v| v.as_f64().map(|v| v as f32)).collect();
    (b.len() == 4 && b[2] >= 400. && b[3] >= 300.).then(|| ([b[0], b[1], b[2], b[3]], w["maximized"].as_bool().unwrap_or(false)))
}

pub fn save_window_bounds(b: [f32; 4], maximized: bool) {
    let mut v = read();
    v["window"] = serde_json::json!({ "bounds": b, "maximized": maximized });
    if let Some(d) = path().parent() {
        let _ = std::fs::create_dir_all(d);
    }
    write(&v);
}

pub fn save_zoom(z: f32) {
    let mut v = read();
    v["zoom"] = (z as f64).into();
    if let Some(d) = path().parent() {
        let _ = std::fs::create_dir_all(d);
    }
    write(&v);
}

/// The DM list width you dragged it to.
/// The emoji picker's skin tone: 0 default yellow, 1 light … 5 dark.
pub fn emoji_tone() -> usize {
    read()["emoji_tone"].as_u64().map_or(0, |t| (t as usize).min(5))
}

pub fn save_emoji_tone(t: usize) {
    let mut v = read();
    v["emoji_tone"] = (t as u64).into();
    write(&v);
}

pub fn inbox_w() -> Option<f32> {
    read()["inbox_w"].as_f64().map(|w| w as f32)
}

pub fn save_inbox_w(w: f32) {
    let mut v = read();
    v["inbox_w"] = (w as f64).into();
    write(&v);
}

/// Video volume and mute you left on, shared by the feed, reels and chats.
pub fn sound() -> (f32, bool) {
    let v = read();
    (v["volume"].as_f64().map_or(1.0, |x| x as f32), v["muted"].as_bool().unwrap_or(false))
}

pub fn save_sound(volume: f32, muted: bool) {
    let mut v = read();
    v["volume"] = (volume as f64).into();
    v["muted"] = muted.into();
    if let Some(d) = path().parent() {
        let _ = std::fs::create_dir_all(d);
    }
    write(&v);
}

/// Which interface draws taqueria. Switchable any time; survives updates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interface {
    New,
    Classic,
}

/// `None`: never chosen. Someone updating from before the redesign gets asked once.
pub fn interface() -> Option<Interface> {
    match read()["interface"].as_str() {
        Some("new") => Some(Interface::New),
        Some("classic") => Some(Interface::Classic),
        _ => None,
    }
}

pub fn set_interface(i: Interface) {
    set_str("interface", if i == Interface::New { "new" } else { "classic" });
}

/// Settings were saved before (by any version): this isn't a fresh install.
pub fn existing_user() -> bool {
    read().as_object().is_some_and(|o| !o.is_empty())
}

/// Light / dark / follow Windows (default).
pub fn theme_pref() -> ui::Pref {
    ui::Pref::from_key(read()["theme"].as_str().unwrap_or(""))
}

pub fn accent() -> ui::Accent {
    ui::Accent::from_key(read()["accent"].as_str().unwrap_or(""))
}

pub fn set_str(key: &str, val: &str) {
    let mut v = read();
    v[key] = val.into();
    if let Some(d) = path().parent() {
        let _ = std::fs::create_dir_all(d);
    }
    write(&v);
}

/// Closing the window keeps Lumen running in the tray (default on).
pub fn tray() -> bool {
    read()["tray"].as_bool().unwrap_or(true)
}

/// Calm feed: no reels or videos, no suggested posts or people (default off).
pub fn calm_feed() -> bool {
    read()["calm_feed"].as_bool().unwrap_or(false)
}

/// Your call devices: browser device ids for "mic", "cam", "speaker" (missing: Windows' default).
pub fn call_devices() -> serde_json::Value {
    let d = read()["call_devices"].clone();
    if d.is_object() { d } else { serde_json::json!({}) }
}

pub fn set_call_device(which: &str, id: &str) {
    let mut v = read();
    let mut d = call_devices();
    d[which] = id.into();
    *net::CALL_DEVICES.lock().unwrap() = d.to_string();
    v["call_devices"] = d;
    write(&v);
}

/// Push-to-talk key (Windows virtual-key code); 0 is off.
pub fn ptt_key() -> u32 {
    read()["ptt_key"].as_u64().unwrap_or(0) as u32
}

pub fn set_ptt_key(vk: u32) {
    let mut v = read();
    v["ptt_key"] = vk.into();
    write(&v);
    net::hotkey::PTT_KEY.store(vk, std::sync::atomic::Ordering::Relaxed);
}

/// Quiet while a fullscreen game runs (default on).
pub fn game_mode() -> bool {
    read()["game_mode"].as_bool().unwrap_or(true)
}

/// Lumen starts (hidden in the tray) when you sign in to Windows.
pub fn start_with_windows() -> bool {
    read()["start_with_windows"].as_bool().unwrap_or(false)
}

pub fn set(key: &str, on: bool) {
    let mut v = read();
    v[key] = on.into();
    if let Some(d) = path().parent() {
        let _ = std::fs::create_dir_all(d);
    }
    write(&v);
}

/// The account this Lumen runs as (`--account <id>`; else your default account).
pub fn account() -> String {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        let args: Vec<String> = std::env::args().collect();
        args.iter().position(|a| a == "--account").and_then(|i| args.get(i + 1)).filter(|id| id.bytes().all(|b| b.is_ascii_alphanumeric())).cloned().unwrap_or_else(default_account)
    })
    .clone()
}

/// The account a plain launch (Start menu, starting with Windows) opens.
pub fn default_account() -> String {
    read()["default_account"].as_str().filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric())).unwrap_or("main").to_owned()
}

/// Onboarding step to show: `Some(0)` on first run, `None` once finished.
pub fn onboard_step() -> Option<u8> {
    if crate::demo::on() {
        return None;
    }
    match read()["onboard"].as_u64() {
        None => Some(0),
        // 4 (an older "finished") and 100 both mean done.
        Some(s) => (s < 4).then_some(s as u8),
    }
}

/// `None` marks onboarding finished. Stored steps stop at 3, since 4 meant "finished" before the
/// cache step was added; quitting on the last step resumes one step early.
pub fn set_onboard_step(step: Option<u8>) {
    let mut v = read();
    v["onboard"] = step.map_or(100, |s| u64::from(s.min(3))).into();
    if let Some(d) = path().parent() {
        let _ = std::fs::create_dir_all(d);
    }
    write(&v);
}

/// Where the disk cache (images, last inbox) lives: `%LOCALAPPDATA%\Lumen\cache` unless moved.
pub fn cache_dir() -> PathBuf {
    read()["cache_dir"].as_str().filter(|s| !s.is_empty()).map(PathBuf::from).unwrap_or_else(default_cache_dir)
}

pub fn default_cache_dir() -> PathBuf {
    path().with_file_name("cache")
}

/// Move the cache into `<picked>\taqueria-cache` (or back to the default with `None`). Blocking:
/// files move by rename on the same drive, else copy then delete. Returns the new folder.
pub fn move_cache(picked: Option<PathBuf>) -> Result<PathBuf, String> {
    let old = cache_dir();
    let new = picked.map_or_else(default_cache_dir, |p| p.join("taqueria-cache"));
    if new == old {
        return Ok(new);
    }
    if new.starts_with(&old) {
        return Err("That folder is inside the current cache".into());
    }
    std::fs::create_dir_all(&new).map_err(|e| format!("Can't use that folder: {e}"))?;
    move_tree(&old, &new).map_err(|e| format!("Moving the cache failed: {e}"))?;
    let mut v = read();
    v["cache_dir"] = if new == default_cache_dir() { serde_json::Value::Null } else { new.to_string_lossy().into_owned().into() };
    write(&v);
    crate::images::reset_disk_dir();
    // Only ever our own folder: the default one or a `taqueria-cache` we made.
    if old == default_cache_dir() || old.file_name().is_some_and(|n| n == "taqueria-cache") {
        let _ = std::fs::remove_dir_all(&old);
    }
    Ok(new)
}

fn move_tree(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    let Ok(rd) = std::fs::read_dir(from) else { return Ok(()) };
    for e in rd.flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if e.file_type()?.is_dir() {
            std::fs::create_dir_all(&dst)?;
            move_tree(&src, &dst)?;
        } else if std::fs::rename(&src, &dst).is_err() {
            std::fs::copy(&src, &dst)?;
            let _ = std::fs::remove_file(&src);
        }
    }
    Ok(())
}

/// Each account signs in with its own WebView2 profile, so sessions never mix.
pub fn profile_dir(base: std::path::PathBuf, id: &str) -> std::path::PathBuf {
    if id == "main" { base } else { base.with_file_name(format!("WebView2-{id}")) }
}

/// Accounts you've signed in to here: (id, username).
pub fn accounts() -> Vec<(String, String)> {
    let mut list: Vec<(String, String)> = read()["accounts"].as_array().into_iter().flatten().filter_map(|a| Some((a["id"].as_str()?.to_owned(), a["username"].as_str().unwrap_or("").to_owned()))).collect();
    if !list.iter().any(|(id, _)| id == "main") {
        list.insert(0, ("main".into(), String::new()));
    }
    list
}

/// Remember which username an account id is signed in as.
pub fn remember_account(id: &str, username: &str) {
    let mut list = accounts();
    match list.iter_mut().find(|(i, _)| i == id) {
        Some(a) if a.1 == username => return,
        Some(a) => a.1 = username.to_owned(),
        None => list.push((id.to_owned(), username.to_owned())),
    }
    let mut v = read();
    v["accounts"] = list.iter().map(|(id, u)| serde_json::json!({ "id": id, "username": u })).collect::<Vec<_>>().into();
    if let Some(d) = path().parent() {
        let _ = std::fs::create_dir_all(d);
    }
    write(&v);
}

/// Drop an account from the saved list (its WebView2 profile stays on disk).
pub fn forget_account(id: &str) {
    let list: Vec<_> = accounts().into_iter().filter(|(i, _)| i != id).collect();
    let mut v = read();
    v["accounts"] = list.iter().map(|(id, u)| serde_json::json!({ "id": id, "username": u })).collect::<Vec<_>>().into();
    write(&v);
    crate::live::drop_cache(id);
}

/// Restart Lumen signed in as account `id` (a new id: Instagram's sign-in opens for it).
pub fn switch_to(id: &str) -> std::io::Result<()> {
    std::process::Command::new(std::env::current_exe()?).args(["--account", id]).spawn().map(drop)
}

/// The new interface's theme (mode, base, accent, contrast); default Graphite + Orange, dark.
pub fn ink_spec() -> ui::ink::theme::Spec {
    use ui::ink::theme::{Accent, Base, Mode, Spec};
    let v = read();
    let d = Spec::default();
    Spec {
        mode: match v["ink_mode"].as_str() {
            Some("light") => Mode::Light,
            _ => d.mode,
        },
        base: Base::ALL.into_iter().find(|b| Some(b.key()) == v["ink_base"].as_str()).unwrap_or(d.base),
        accent: Accent::ALL.into_iter().find(|a| Some(a.key()) == v["ink_accent"].as_str()).unwrap_or(d.accent),
        contrast: v["ink_contrast"].as_f64().map_or(d.contrast, |c| c as f32),
    }
}

pub fn save_ink_spec(s: ui::ink::theme::Spec) {
    let mut v = read();
    v["ink_mode"] = (if s.mode == ui::ink::theme::Mode::Light { "light" } else { "dark" }).into();
    v["ink_base"] = s.base.key().into();
    v["ink_accent"] = s.accent.key().into();
    v["ink_contrast"] = (s.contrast as f64).into();
    write(&v);
}
