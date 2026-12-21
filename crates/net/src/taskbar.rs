//! The dock / taskbar side: an unread badge (Unity launcher API, which most docks and bars read,
//! plus the tray icon's attention state), and game mode: a fullscreen window has focus.

use std::{
    io::{Read, Write},
    os::unix::net::UnixStream,
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
    time::Duration,
};

/// Game mode is on in settings (the app sets it at start and when you flip it).
pub static GAME_MODE: AtomicBool = AtomicBool::new(true);

/// A fullscreen window has focus (a game, a video) and game mode is on: stay quiet.
/// Asks Hyprland; on other desktops this is always false.
pub fn game_running() -> bool {
    GAME_MODE.load(Ordering::Relaxed) && hyprland_active_window().is_some_and(|j| fullscreen_in(&j))
}

fn hyprland_active_window() -> Option<String> {
    let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let path = std::path::Path::new(&runtime).join("hypr").join(sig).join(".socket.sock");
    let mut s = UnixStream::connect(path).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(300))).ok()?;
    s.write_all(b"j/activewindow").ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    Some(out)
}

/// Hyprland's `activewindow` JSON says `"fullscreen": 1` or `2` (or `true` on old versions).
fn fullscreen_in(json: &str) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return false };
    match &v["fullscreen"] {
        serde_json::Value::Bool(b) => *b,
        serde_json::Value::Number(n) => n.as_u64().unwrap_or(0) > 0,
        _ => false,
    }
}

/// A DM landed while you're elsewhere. Wayland has no "flash the taskbar button" for a client
/// to ask for; the notification and the tray's attention state cover it.
pub fn flash() {}

/// Unread chats on the dock icon and in the tray. 0 clears it.
pub fn set_badge(n: u32) {
    static SHOWN: AtomicU32 = AtomicU32::new(u32::MAX);
    if SHOWN.swap(n, Ordering::Relaxed) == n {
        return;
    }
    crate::tray::set_unread(n);
    std::thread::spawn(move || {
        let Ok(conn) = zbus::blocking::Connection::session() else { return };
        let mut props = std::collections::HashMap::new();
        props.insert("count", zbus::zvariant::Value::I64(n as i64));
        props.insert("count-visible", zbus::zvariant::Value::Bool(n > 0));
        let _ = conn.emit_signal(None::<&str>, "/com/canonical/unity/launcherentry/taqueria", "com.canonical.Unity.LauncherEntry", "Update", &("application://taqueria.desktop", props));
    });
}

/// Desktop actions (`--go <name>`), in the order the .desktop file lists them.
pub const JUMPS: [(&str, &str); 4] = [("home", "Home"), ("messages", "Messages"), ("notifications", "Notifications"), ("new-message", "New message")];

/// This launch's `--go <name>` as a 1-based index into `JUMPS` (0 = none).
pub fn go_arg() -> usize {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == "--go").and_then(|i| args.get(i + 1)).and_then(|g| JUMPS.iter().position(|(k, _)| k == g)).map_or(0, |i| i + 1)
}

/// The jump list lives in the .desktop file's `Actions=` on Linux (see `packaging/`).
pub fn set_jump_list() -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_hyprland_fullscreen() {
        assert!(fullscreen_in(r#"{"class":"cs2","fullscreen":2}"#));
        assert!(fullscreen_in(r#"{"fullscreen":true}"#));
        assert!(!fullscreen_in(r#"{"class":"kitty","fullscreen":0}"#));
        assert!(!fullscreen_in("{}"));
        assert!(!fullscreen_in("not json"));
    }
}
