//! Tray icon (StatusNotifierItem: Open / Quit), one taqueria at a time (a Unix socket that later
//! launches talk to), showing and hiding Lumen's window, and starting on login.
//!
//! GPUI on Linux can't hide a window, so "hide to tray" closes it and Open makes a new one. The
//! app does both; this module only says when (`TrayEvent::Open` / `TrayEvent::Hide`).

use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use ksni::{
    MenuItem,
    blocking::{Handle, TrayMethods},
    menu::StandardItem,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    /// Show the window (make a new one if it was closed to the tray), and focus it.
    Open,
    Quit,
    /// A desktop action / `--go` target: 1-based index into `taskbar::JUMPS`.
    Go(usize),
    /// Close the window to the tray; taqueria keeps running.
    Hide,
}

type Handler = Arc<dyn Fn(TrayEvent) + Send + Sync>;
static HANDLER: OnceLock<Handler> = OnceLock::new();
static TRAY: OnceLock<Handle<Tray>> = OnceLock::new();
/// Whether the main window is open; the app keeps this current.
static VISIBLE: AtomicBool = AtomicBool::new(false);

fn send(e: TrayEvent) {
    if let Some(h) = HANDLER.get() {
        h(e);
    }
}

struct Tray {
    tip: String,
    icon: Vec<ksni::Icon>,
    unread: u32,
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "taqueria".into()
    }
    fn title(&self) -> String {
        crate::APP_NAME.into()
    }
    fn icon_name(&self) -> String {
        // An installed theme icon wins; the built-in picture below is the fallback.
        "taqueria".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icon.clone()
    }
    fn status(&self) -> ksni::Status {
        if self.unread > 0 { ksni::Status::NeedsAttention } else { ksni::Status::Active }
    }
    fn attention_icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icon.clone()
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        let description = match self.unread {
            0 => String::new(),
            1 => "1 unread chat".into(),
            n => format!("{n} unread chats"),
        };
        ksni::ToolTip { title: self.tip.clone(), description, ..Default::default() }
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        send(TrayEvent::Open);
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem { label: "Open taqueria".into(), activate: Box::new(|_: &mut Self| send(TrayEvent::Open)), ..Default::default() }.into(),
            MenuItem::Separator,
            StandardItem { label: "Quit".into(), activate: Box::new(|_: &mut Self| send(TrayEvent::Quit)), ..Default::default() }.into(),
        ]
    }
}

/// The logo as the tray wants it: ARGB32, network byte order.
fn logo_icon() -> Vec<ksni::Icon> {
    const LOGO: &[u8] = include_bytes!("../../../assets/brand/logo.png");
    let Ok(img) = image::load_from_memory_with_format(LOGO, image::ImageFormat::Png) else { return vec![] };
    let img = img.resize(64, 64, image::imageops::FilterType::Triangle).to_rgba8();
    let data = img.pixels().flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
    vec![ksni::Icon { width: img.width() as i32, height: img.height() as i32, data }]
}

/// Show the tray icon (once per process). `on_event` runs on a background thread; forward it.
pub fn start(tooltip: &str, on_event: impl Fn(TrayEvent) + Send + Sync + 'static) {
    if HANDLER.set(Arc::new(on_event)).is_err() {
        return;
    }
    let tray = Tray { tip: tooltip.to_owned(), icon: logo_icon(), unread: 0 };
    // No tray host (a bar without a tray): taqueria still runs, it just can't be reopened from one.
    match tray.spawn() {
        Ok(h) => {
            let _ = TRAY.set(h);
        }
        Err(e) => eprintln!("[tray] {e}"),
    }
}

/// Unread chats, for the tray's tooltip and attention state.
pub(crate) fn set_unread(n: u32) {
    if let Some(h) = TRAY.get() {
        h.update(|t| t.unread = n);
    }
}

fn socket_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    dir.join("taqueria.sock")
}

/// What a later launch asks the running one to do, one line each.
#[derive(Debug, PartialEq)]
enum Request {
    Open(usize),
    Mute,
    Talk(bool),
}

fn parse_request(line: &str) -> Option<Request> {
    let mut words = line.split_whitespace();
    match words.next()? {
        "open" => Some(Request::Open(words.next().and_then(|n| n.parse().ok()).unwrap_or(0))),
        "mute" => Some(Request::Mute),
        "talk-down" => Some(Request::Talk(true)),
        "talk-up" => Some(Request::Talk(false)),
        _ => None,
    }
}

/// The line a launch sends: `--mute`, `--talk down|up` (for compositor key binds) or open.
fn request_line(args: &[String]) -> String {
    if args.iter().any(|a| a == "--mute") {
        return "mute\n".into();
    }
    if let Some(i) = args.iter().position(|a| a == "--talk") {
        return if args.get(i + 1).map(String::as_str) == Some("up") { "talk-up\n".into() } else { "talk-down\n".into() };
    }
    format!("open {}\n", crate::taskbar::go_arg())
}

fn serve(listener: UnixListener) {
    let _ = std::thread::Builder::new().name("single-instance".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            if BufReader::new(stream).read_line(&mut line).is_err() {
                continue;
            }
            match parse_request(&line) {
                Some(Request::Open(go)) => {
                    send(TrayEvent::Open);
                    if (1..=crate::taskbar::JUMPS.len()).contains(&go) {
                        send(TrayEvent::Go(go));
                    }
                }
                Some(Request::Mute) => crate::hotkey::fire(crate::hotkey::Hotkey::Mute),
                Some(Request::Talk(down)) => crate::hotkey::fire(crate::hotkey::Hotkey::Talk(down)),
                None => {}
            }
        }
    });
}

/// One taqueria at a time. Returns `false` if another one is running: unless `quiet`, it's asked to
/// show its window (or, for `--mute` / `--talk`, to do that) and this one should exit. An account
/// switch (`wait`) starts while the old process is still quitting, so it waits for it instead
/// (up to 10 s).
pub fn claim_single_instance(wait: bool, quiet: bool) -> bool {
    let path = socket_path();
    let start = Instant::now();
    loop {
        match UnixStream::connect(&path) {
            Ok(mut s) if !wait => {
                if !quiet {
                    let args: Vec<String> = std::env::args().collect();
                    let _ = s.write_all(request_line(&args).as_bytes());
                }
                return false;
            }
            Ok(_) if start.elapsed() < Duration::from_secs(10) => std::thread::sleep(Duration::from_millis(100)),
            // Nobody answers: a stale socket from a crash, or the old process finally let go.
            _ => {
                let _ = std::fs::remove_file(&path);
                match UnixListener::bind(&path) {
                    Ok(l) => serve(l),
                    Err(e) => eprintln!("[single instance] {e}"),
                }
                return true;
            }
        }
    }
}

/// Close Lumen's window to the tray (it keeps running).
pub fn hide_main_window() {
    send(TrayEvent::Hide);
}

/// Bring Lumen's window back from the tray.
pub fn show_main_window() {
    send(TrayEvent::Open);
}

pub fn main_window_visible() -> bool {
    VISIBLE.load(Ordering::SeqCst)
}

/// The app reports when its window opens or closes.
pub fn set_main_window_visible(on: bool) {
    VISIBLE.store(on, Ordering::SeqCst);
}

/// The app draws its own frame on Linux; nothing to do.
pub fn set_dark_frame(_dark: bool) {}

fn autostart_file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("autostart").join("taqueria.desktop"))
}

fn autostart_entry(exe: &std::path::Path) -> String {
    let exe = exe.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
    format!("[Desktop Entry]\nType=Application\nName=taqueria\nExec=\"{exe}\" --background\nIcon=taqueria\nX-GNOME-Autostart-enabled=true\nNoDisplay=true\n")
}

/// Start Lumen (hidden in the tray) when you log in, or stop doing so: an XDG autostart entry.
/// The name is the Windows one the app already uses.
pub fn set_start_with_windows(on: bool) -> Result<(), String> {
    let file = autostart_file().ok_or("no home folder")?;
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        std::fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(&file, autostart_entry(&exe)).map_err(|e| e.to_string())
    } else {
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

/// WebView2 showed its own "sharing your screen" bar; WebKit doesn't. Nothing to hide.
pub fn hide_share_bar() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_round_trip() {
        assert_eq!(parse_request("open 2\n"), Some(Request::Open(2)));
        assert_eq!(parse_request("open\n"), Some(Request::Open(0)));
        assert_eq!(parse_request("mute\n"), Some(Request::Mute));
        assert_eq!(parse_request("talk-down"), Some(Request::Talk(true)));
        assert_eq!(parse_request("talk-up"), Some(Request::Talk(false)));
        assert_eq!(parse_request("rm -rf"), None);
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(request_line(&args(&["taqueria", "--mute"])), "mute\n");
        assert_eq!(request_line(&args(&["taqueria", "--talk", "up"])), "talk-up\n");
        assert_eq!(request_line(&args(&["taqueria", "--talk", "down"])), "talk-down\n");
    }

    #[test]
    fn autostart_quotes_the_path() {
        let e = autostart_entry(std::path::Path::new("/opt/my apps/taqueria"));
        assert!(e.contains("Exec=\"/opt/my apps/taqueria\" --background\n"));
    }

    #[test]
    fn logo_decodes() {
        let icon = logo_icon();
        assert_eq!(icon.len(), 1);
        assert_eq!(icon[0].data.len() as i32, icon[0].width * icon[0].height * 4);
    }
}
