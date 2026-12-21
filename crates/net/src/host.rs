//! The WebKitGTK thread: GTK's main loop, one hidden window, one webview on Instagram's own origin.
//! Every GTK and WebKit call happens here; the app only sends `Command`s and gets replies over
//! channels. A second, off-screen webview runs Instagram's inbox for its realtime socket, and a
//! third Instagram's call page while a call is up.
//!
//! The injected scripts were written for WebView2 (`window.chrome.webview.postMessage`); a small
//! shim maps that onto WebKit's `window.webkit.messageHandlers.lumen`, so they run unchanged.

use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    result::Result,
    sync::mpsc::{Receiver, Sender},
};

use gtk::prelude::*;
use javascriptcore::ValueExt;
use webkit2gtk::{
    CookieManagerExt, CookiePersistentStorage, HardwareAccelerationPolicy, LoadEvent, PermissionRequest, PermissionRequestExt, SettingsExt, UserContentInjectedFrames, UserContentManager,
    UserContentManagerExt, UserMediaPermissionRequest, UserScript, UserScriptInjectionTime, WebContext, WebContextExt, WebView, WebViewExt, WebsiteDataManager,
};

use crate::{CallEvent, Command, Event, Response, browser_login, fetch_script};

pub const BRIDGE_JS: &str = include_str!("bridge.js");
const REALTIME_JS: &str = include_str!("realtime.js");
/// Calls research probe, added to the webviews only when `LUMEN_CALL_PROBE=1`.
const PROBE_JS: &str = include_str!("call_probe.js");
/// Drives Instagram's call page in the hidden call webview.
const CALL_JS: &str = include_str!("call.js");

/// `window.chrome.webview.postMessage(m)` for WebKit. Messages always travel as one string:
/// `S` + a plain string (bridge responses, read as-is) or `J` + JSON (control messages).
const SHIM_JS: &str = r#"(() => {
  const h = window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.lumen;
  if (!h || (window.chrome && window.chrome.webview)) return;
  window.chrome = window.chrome || {};
  window.chrome.webview = { postMessage: (m) => h.postMessage(typeof m === "string" ? "S" + m : "J" + JSON.stringify(m)) };
})();"#;

/// Instagram serves its full web app to Safari; WebKitGTK's own user agent gets a reduced one.
const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.2 Safari/605.1.15";

fn probe_on() -> bool {
    std::env::var("LUMEN_CALL_PROBE").is_ok_and(|v| v == "1")
}

/// Instagram's own web app runs here, hidden, only so its chat socket pushes "new activity" to Lumen.
const REALTIME_URL: &str = "https://www.instagram.com/direct/inbox/";
const IDLE_URL: &str = "https://www.instagram.com/robots.txt";
const LOGIN_URL: &str = "https://www.instagram.com/accounts/login/";
const LOGIN_SIZE: (i32, i32) = (460, 720);

type Reply = Sender<Result<Response, String>>;
type OnEvent = Box<dyn Fn(Event) + Send>;

struct Host {
    /// The login window; hidden unless signing in.
    window: gtk::Window,
    context: WebContext,
    webview: WebView,
    /// The hidden realtime page, in an off-screen window so WebKit treats it as visible and
    /// doesn't throttle its socket keepalives.
    realtime: Option<(WebView, gtk::OffscreenWindow)>,
    realtime_started: bool,
    /// Instagram's call page while a call is up (closed on hang-up).
    call: Option<(WebView, gtk::OffscreenWindow)>,
    on_event: OnEvent,
    /// The bridge on the idle page has reported in; requests can run.
    ready: bool,
    navigating: bool,
    logging_in: bool,
    next_id: u64,
    pending: HashMap<u64, Reply>,
    /// Requests that arrived before the idle page was ready.
    queued: Vec<(u64, String)>,
}

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
    static COMMANDS: RefCell<Option<Receiver<Command>>> = const { RefCell::new(None) };
}

/// Run queued commands on the GTK thread. `g_main_context_invoke` from another thread queues
/// the closure onto the thread that owns the default context: this one.
pub(crate) fn wake(_thread_id: u32) {
    glib::MainContext::default().invoke(drain);
}

fn drain() {
    loop {
        let cmd = COMMANDS.with(|c| c.borrow().as_ref().and_then(|rx| rx.try_recv().ok()));
        let Some(cmd) = cmd else { return };
        if !handle(cmd) {
            gtk::main_quit();
            return;
        }
    }
}

pub(crate) fn run(profile_dir: PathBuf, rx: Receiver<Command>, id_tx: Sender<u32>, on_event: OnEvent) {
    // The default main context belongs to whichever thread acquires it first; take it here, before
    // anything else in the process can, so `wake` always lands on this thread.
    let ctx = glib::MainContext::default();
    let _guard = ctx.acquire();
    let _ = id_tx.send(0);
    if let Err(e) = gtk::init() {
        on_event(Event::Failed(format!("GTK couldn't start (no display?): {e}")));
        return;
    }
    let host = match create(&profile_dir) {
        Ok(h) => h,
        Err(e) => {
            // Dropping `rx` makes every later reply channel fail fast instead of hanging.
            on_event(Event::Failed(e));
            return;
        }
    };
    COMMANDS.with(|c| *c.borrow_mut() = Some(rx));
    HOST.with(|h| *h.borrow_mut() = Some(Host { on_event, ..host }));
    navigate_idle();
    // Commands sent before the loop existed.
    drain();
    gtk::main();
}

fn settings(hidden: bool) -> webkit2gtk::Settings {
    let s = webkit2gtk::Settings::new();
    s.set_user_agent(Some(USER_AGENT));
    s.set_enable_developer_extras(cfg!(debug_assertions));
    s.set_javascript_can_access_clipboard(false);
    s.set_enable_back_forward_navigation_gestures(false);
    if hidden {
        // Never painted: no GPU memory for it.
        s.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
    }
    s
}

/// A content manager with the message shim, then `scripts`, at document start in the top frame.
fn content_manager(scripts: &[&str]) -> UserContentManager {
    let ucm = UserContentManager::new();
    ucm.register_script_message_handler("lumen");
    for js in std::iter::once(&SHIM_JS).chain(scripts) {
        ucm.add_script(&UserScript::new(js, UserContentInjectedFrames::TopFrame, UserScriptInjectionTime::Start, &[], &[]));
    }
    if probe_on() {
        ucm.add_script(&UserScript::new(PROBE_JS, UserContentInjectedFrames::TopFrame, UserScriptInjectionTime::Start, &[], &[]));
    }
    ucm
}

/// The string a page posted, split into ours: a plain string (`S…`) or a JSON value (`J…`).
#[derive(Debug, PartialEq)]
enum Posted {
    Text(String),
    Json(serde_json::Value),
}

fn parse_posted(raw: &str) -> Option<Posted> {
    if let Some(s) = raw.strip_prefix('S') {
        return Some(Posted::Text(s.to_owned()));
    }
    raw.strip_prefix('J').and_then(|j| serde_json::from_str(j).ok()).map(Posted::Json)
}

fn on_posted(ucm: &UserContentManager, f: impl Fn(Posted) + 'static) {
    ucm.connect_script_message_received(Some("lumen"), move |_, result| {
        if let Some(p) = result.js_value().map(|v| v.to_str().to_string()).as_deref().and_then(parse_posted) {
            f(p);
        }
    });
}

/// Window, context, webview, bridge script and event handlers. `on_event` is filled in by the caller.
fn create(profile_dir: &Path) -> Result<Host, String> {
    let _ = std::fs::create_dir_all(profile_dir);
    let dir = |d: &str| profile_dir.join(d).to_string_lossy().into_owned();
    let data = WebsiteDataManager::builder().base_data_directory(dir("data")).base_cache_directory(dir("cache")).build();
    let context = WebContext::with_website_data_manager(&data);
    if let Some(cookies) = context.cookie_manager() {
        cookies.set_persistent_storage(&dir("cookies.sqlite"), CookiePersistentStorage::Sqlite);
    }

    let ucm = content_manager(&[BRIDGE_JS]);
    on_posted(&ucm, |p| match p {
        // Responses are plain strings (read as-is); control messages are objects.
        Posted::Text(s) => {
            if let Some((id, status, body)) = parse_response(s) {
                on_response(id, status, body);
            }
        }
        Posted::Json(v) => on_message(&v),
    });
    let webview = WebView::builder().web_context(&context).user_content_manager(&ucm).settings(&settings(false)).build();
    webview.connect_load_failed(|_, _, _, _| {
        with_host(|h| {
            if !h.logging_in {
                fail_all(h, "instagram.com could not be reached");
            }
        });
        false
    });
    webview.connect_load_changed(|_, e| {
        if e == LoadEvent::Finished {
            with_host(|h| h.navigating = false);
        }
    });
    // Only the login window ever shows this webview; nothing in it needs the mic or a location.
    webview.connect_permission_request(|_, r| {
        r.deny();
        true
    });

    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_title("Sign in to Instagram · taqueria");
    window.set_default_size(LOGIN_SIZE.0, LOGIN_SIZE.1);
    window.set_position(gtk::WindowPosition::Center);
    window.add(&webview);
    // Closing the login window cancels login; the window is only ever hidden, never destroyed.
    window.connect_delete_event(|w, _| {
        w.hide();
        with_host(|h| {
            if h.logging_in {
                h.logging_in = false;
                (h.on_event)(Event::LoginClosed);
                navigate_idle_on(h);
            }
        });
        glib::Propagation::Stop
    });
    webview.show();

    Ok(Host {
        window,
        context,
        webview,
        realtime: None,
        realtime_started: false,
        call: None,
        on_event: Box::new(|_| {}),
        ready: false,
        navigating: false,
        logging_in: false,
        next_id: 1,
        pending: HashMap::new(),
        queued: Vec::new(),
    })
}

/// Borrow the host unless it's already borrowed further up the stack (re-entrant signals).
fn with_host(f: impl FnOnce(&mut Host)) {
    HOST.with(|h| {
        if let Ok(mut h) = h.try_borrow_mut()
            && let Some(h) = h.as_mut()
        {
            f(h);
        }
    });
}

/// Returns false on shutdown.
fn handle(cmd: Command) -> bool {
    let mut keep = true;
    with_host(|h| match cmd {
        Command::Request { method, path, body, headers, reply } => {
            let id = h.next_id;
            h.next_id += 1;
            h.pending.insert(id, reply);
            let script = fetch_script(id, method, &path, body.as_deref(), &headers);
            if h.ready {
                exec(h, id, &script);
            } else {
                h.queued.push((id, script));
                if !h.navigating && !h.logging_in {
                    navigate_idle_on(h);
                }
            }
        }
        Command::ShowLogin => show_login(h),
        Command::CallOpen { url, start } => open_call(h, url, start),
        Command::CallJoin { thread, video } => match &h.realtime {
            Some((wv, _)) => run_js(wv, &format!("window.__lumenJoin&&window.__lumenJoin(\"{thread}\",{video})")),
            None => open_call(h, format!("https://www.instagram.com/call/?has_video={video}&ig_thread_id={thread}"), true),
        },
        Command::CallCmd(cmd) => {
            if let Some((wv, _)) = &h.call {
                run_js(wv, &format!("window.__lumenCall&&window.__lumenCall.cmd({})", serde_json::Value::from(cmd)));
            }
        }
        Command::CallClose => close_call(h),
        Command::Typing { thread, on } => {
            // Digits only (checked in `Net::typing`), so it can sit in the script as a string.
            if let Some((wv, _)) = &h.realtime {
                run_js(wv, &format!("window.__lumenTyping&&window.__lumenTyping(\"{thread}\",{on})"));
            }
        }
        Command::CallAnswer(join) => {
            if let Some((wv, _)) = &h.realtime {
                run_js(wv, &format!("window.__lumenAnswer&&window.__lumenAnswer({join})"));
            }
        }
        Command::DebugOpen(url) => {
            h.ready = false;
            h.window.resize(1100, 800);
            h.window.show();
            navigate(h, &url);
        }
        Command::Shutdown => {
            fail_all(h, "shutting down");
            close_call(h);
            if let Some((wv, w)) = h.realtime.take() {
                wv.stop_loading();
                unsafe { w.destroy() };
            }
            unsafe { h.window.destroy() };
            keep = false;
        }
    });
    keep
}

/// A bridge response, `"R <id> <status>\n" + body`, split without copying the body.
fn parse_response(mut msg: String) -> Option<(u64, u16, String)> {
    let nl = msg.find('\n')?;
    let mut head = msg[..nl].strip_prefix("R ")?.split(' ');
    let id = head.next()?.parse().ok()?;
    let status = head.next()?.parse().ok()?;
    if head.next().is_some() {
        return None;
    }
    msg.drain(..=nl);
    Some((id, status, msg))
}

fn on_response(id: u64, status: u16, body: String) {
    with_host(|h| {
        if let Some(reply) = h.pending.remove(&id) {
            let _ = reply.send(Ok(Response { status, body }));
        }
    });
}

fn on_message(msg: &serde_json::Value) {
    let user = msg["user"].as_str().map(str::to_owned);
    with_host(|h| match msg["type"].as_str() {
        Some("probe") => (h.on_event)(Event::Probe(msg["text"].as_str().unwrap_or_default().to_owned())),
        Some("ready") if !h.logging_in => {
            h.ready = true;
            for (id, script) in std::mem::take(&mut h.queued) {
                exec(h, id, &script);
            }
            if user.is_some() {
                start_realtime(h);
            }
            (h.on_event)(Event::Ready { user_id: user });
        }
        Some("session") if h.logging_in => {
            h.logging_in = false;
            h.window.hide();
            navigate_idle_on(h);
            (h.on_event)(Event::LoggedIn { user_id: user.unwrap_or_default() });
        }
        _ => {}
    });
}

/// A `{type:"call", …}` message from call.js or realtime.js.
fn call_event(v: &serde_json::Value) -> Option<CallEvent> {
    if let Some(caller) = v["ringing"].as_str() {
        return Some(CallEvent::Ringing { caller: caller.to_owned(), video: v["video"].as_bool() == Some(true) });
    }
    // Frame-rate diagnostics from call.js (per second: frames from the track, frames sent, ms per JPEG).
    if v["fps"].is_object() {
        let f = &v["fps"];
        eprintln!("[call] page fps  me got {} sent {} ({} ms, {})  them got {} sent {} ({} ms, {})", f["me"]["got"], f["me"]["sent"], f["me"]["ms"], f["me"]["size"], f["them"]["got"], f["them"]["sent"], f["them"]["ms"], f["them"]["size"]);
        return None;
    }
    if v["ringEnded"].as_bool() == Some(true) {
        return Some(CallEvent::RingEnded);
    }
    if let Some(s) = v["state"].as_str() {
        return Some(CallEvent::State(s.to_owned()));
    }
    if let Some(m) = v["muted"].as_bool() {
        return Some(CallEvent::Muted(m));
    }
    let peer = || v["peer"].as_str().unwrap_or_default().to_owned();
    if let Some(f) = v["frame"].as_str() {
        return crate::base64_decode(f).map(|jpeg| CallEvent::Frame { me: v["me"].as_bool() == Some(true), peer: peer(), jpeg });
    }
    if let Some(on) = v["video"].as_bool() {
        return Some(CallEvent::Video { peer: peer(), on });
    }
    if let Some(list) = v["devices"].as_array() {
        let s = |d: &serde_json::Value, k: &str| d[k].as_str().unwrap_or_default().to_owned();
        return Some(CallEvent::Devices(list.iter().map(|d| (s(d, "kind"), s(d, "id"), s(d, "label"))).collect()));
    }
    if let Some(on) = v["sharing"].as_bool() {
        return Some(CallEvent::Sharing { on, error: v["shareError"].as_str().map(str::to_owned) });
    }
    if let Some(list) = v["peers"].as_array() {
        return Some(CallEvent::Peers(list.iter().filter_map(|p| Some((p["id"].as_str()?.to_owned(), p["name"].as_str().unwrap_or_default().to_owned()))).collect()));
    }
    let c = &v["camera"];
    if c.is_object() {
        return Some(CallEvent::Camera { available: c["available"].as_bool() == Some(true), on: c["on"].as_bool() == Some(true) });
    }
    let s = &v["speaking"];
    s.is_object().then(|| CallEvent::Speaking { me: s["me"].as_bool() == Some(true), peers: s["peers"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_owned)).collect() })
}

fn run_js(wv: &WebView, js: &str) {
    // `void 0`: nothing comes back, so WebKit never has to serialize a promise or a DOM node.
    wv.evaluate_javascript(&format!("{js};void 0"), None, None, gio::Cancellable::NONE, |r| {
        if let Err(e) = r {
            eprintln!("[net] script: {e}");
        }
    });
}

/// A webview for a page nobody sees, in an off-screen window (so WebKit counts it as visible).
fn hidden_webview(context: &WebContext, ucm: &UserContentManager) -> (WebView, gtk::OffscreenWindow) {
    let wv = WebView::builder().web_context(context).user_content_manager(ucm).settings(&settings(true)).build();
    let w = gtk::OffscreenWindow::new();
    w.set_default_size(800, 600);
    w.add(&wv);
    w.show_all();
    (wv, w)
}

/// Instagram's call page, off-screen, mic and camera allowed for instagram.com only. One call
/// at a time.
fn open_call(h: &mut Host, url: String, start: bool) {
    close_call(h);
    // First load only rings; a reload of the same call page must not ring again.
    let flag = if start { "if(!sessionStorage.getItem('lumen-started')){sessionStorage.setItem('lumen-started','1');window.__lumenStart=true}" } else { "" };
    // Saved devices go in before Instagram asks for the mic and camera.
    let devices = crate::CALL_DEVICES.lock().unwrap().clone();
    let devices = if devices.is_empty() { String::new() } else { format!("window.__lumenDevices={devices};") };
    let script = format!("{flag}\n{devices}\n{CALL_JS}");
    let ucm = content_manager(&[&script]);
    on_posted(&ucm, |p| {
        if let Posted::Json(v) = p
            && v["type"] == "call"
            && let Some(e) = call_event(&v)
        {
            with_host(|h| (h.on_event)(Event::Call(e)));
        }
    });
    let (wv, w) = hidden_webview(&h.context, &ucm);
    if let Some(s) = WebViewExt::settings(&wv) {
        s.set_enable_media_stream(true);
        s.set_enable_webrtc(true);
        s.set_media_playback_requires_user_gesture(false);
    }
    wv.connect_permission_request(|wv, r| {
        let ours = wv.uri().is_some_and(|u| u.starts_with("https://www.instagram.com/"));
        if ours && r.is::<UserMediaPermissionRequest>() {
            r.allow();
        } else {
            r.deny();
        }
        true
    });
    wv.load_uri(&url);
    h.call = Some((wv, w));
}

fn close_call(h: &mut Host) {
    if let Some((wv, w)) = h.call.take() {
        wv.stop_loading();
        unsafe { w.destroy() };
    }
}

fn start_realtime(h: &mut Host) {
    if std::mem::replace(&mut h.realtime_started, true) {
        return;
    }
    let ucm = content_manager(&[REALTIME_JS]);
    on_posted(&ucm, |p| {
        let Posted::Json(v) = p else { return };
        match v["type"].as_str() {
            Some("rt") => with_host(|h| (h.on_event)(Event::Realtime)),
            Some("msg") => {
                if let Some(thread) = v["thread"].as_str().filter(|t| !t.is_empty()) {
                    with_host(|h| (h.on_event)(Event::NewMessage { thread: thread.to_owned() }));
                }
            }
            Some("call") => {
                eprintln!("[net] call from inbox page: {}", if v["ringing"].is_string() { "ringing" } else if v["ringEnded"].is_boolean() { "ring ended" } else { "open" });
                // Joining from the ring dialog: open its call page in our hidden call webview.
                if let Some(url) = v["open"].as_str().filter(|u| u.starts_with("https://www.instagram.com/call/")) {
                    let url = url.to_owned();
                    with_host(|h| open_call(h, url, true));
                } else if let Some(e) = call_event(&v) {
                    with_host(|h| (h.on_event)(Event::Call(e)));
                }
            }
            Some("probe") => {
                let text = v["text"].as_str().unwrap_or_default().to_owned();
                with_host(|h| (h.on_event)(Event::Probe(format!("[inbox] {text}"))));
            }
            Some("typing") => {
                let (thread, sender) = (v["thread"].as_str().unwrap_or_default(), v["sender"].as_str().unwrap_or_default());
                if !thread.is_empty() && !sender.is_empty() {
                    let on = v["on"].as_bool().unwrap_or(false);
                    with_host(|h| (h.on_event)(Event::Typing { thread: thread.to_owned(), sender: sender.to_owned(), on }));
                }
            }
            Some("presence") => {
                let people = v["people"].as_array().into_iter().flatten().filter_map(|p| Some((p[0].as_str()?.to_owned(), p[1].as_bool().unwrap_or(false), p[2].as_i64().unwrap_or(0)))).collect();
                with_host(|h| (h.on_event)(Event::Presence(people)));
            }
            Some("rt-open") => {
                eprintln!("[net] realtime socket open");
                crate::watch::set_socket(true);
            }
            Some("rt-closed") => {
                eprintln!("[net] realtime socket closed");
                crate::watch::set_socket(false);
            }
            _ => {}
        }
    });
    let (wv, w) = hidden_webview(&h.context, &ucm);
    // No sounds and no web notifications from Instagram's page: Lumen shows its own.
    wv.set_is_muted(true);
    wv.connect_permission_request(|_, r: &PermissionRequest| {
        r.deny();
        true
    });
    wv.load_uri(REALTIME_URL);
    h.realtime = Some((wv, w));
}

fn exec(h: &mut Host, id: u64, script: &str) {
    // The reply comes back through the bridge; a script that couldn't even run fails the request.
    h.webview.evaluate_javascript(&format!("{script}void 0"), None, None, gio::Cancellable::NONE, move |r| {
        if let Err(e) = r {
            with_host(|h| {
                if let Some(reply) = h.pending.remove(&id) {
                    let _ = reply.send(Err(format!("script: {e}")));
                }
            });
        }
    });
}

fn fail_all(h: &mut Host, why: &str) {
    h.ready = false;
    h.queued.clear();
    for (_, reply) in h.pending.drain() {
        let _ = reply.send(Err(why.to_owned()));
    }
}

fn navigate_idle() {
    with_host(navigate_idle_on);
}

fn navigate_idle_on(h: &mut Host) {
    h.ready = false;
    navigate(h, IDLE_URL);
}

fn navigate(h: &mut Host, url: &str) {
    h.navigating = true;
    h.webview.load_uri(url);
}

/// How long to wait for a sign-in in the browser before giving up.
const BROWSER_LOGIN_WAIT: std::time::Duration = std::time::Duration::from_secs(15 * 60);

fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn browser_session() -> Option<(String, Vec<browser_login::BrowserCookie>)> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    browser_login::find_session(&home, unix_now())
}

/// Sign in through the default browser: reuse its Instagram session if it has one, otherwise open
/// the login page there and watch its cookies until a session shows up.
fn show_login(h: &mut Host) {
    if h.logging_in {
        let _ = browser_login::open(LOGIN_URL);
        return;
    }
    h.logging_in = true;
    if let Some((user, cookies)) = browser_session() {
        import_session(h, user, cookies);
        return;
    }
    if let Err(e) = browser_login::open(LOGIN_URL) {
        h.logging_in = false;
        (h.on_event)(Event::Failed(e));
        return;
    }
    (h.on_event)(Event::LoginShown);
    let started = std::time::Instant::now();
    glib::timeout_add_local(std::time::Duration::from_secs(2), move || {
        let mut keep = false;
        with_host(|h| {
            if !h.logging_in {
                return;
            }
            if let Some((user, cookies)) = browser_session() {
                import_session(h, user, cookies);
            } else if started.elapsed() > BROWSER_LOGIN_WAIT {
                h.logging_in = false;
                (h.on_event)(Event::LoginClosed);
            } else {
                keep = true;
            }
        });
        if keep { glib::ControlFlow::Continue } else { glib::ControlFlow::Break }
    });
}

/// Copy the browser's Instagram cookies into WebKit's store, then carry on as signed in.
fn import_session(h: &mut Host, user: String, cookies: Vec<browser_login::BrowserCookie>) {
    let Some(manager) = h.context.cookie_manager() else {
        h.logging_in = false;
        (h.on_event)(Event::Failed("WebKit has no cookie store".into()));
        return;
    };
    let left = std::rc::Rc::new(std::cell::Cell::new(cookies.len()));
    let finish = move || {
        with_host(|h| {
            if !h.logging_in {
                return;
            }
            h.logging_in = false;
            navigate_idle_on(h);
            (h.on_event)(Event::LoggedIn { user_id: user.clone() });
        })
    };
    let finish = std::rc::Rc::new(finish);
    for c in cookies {
        let mut cookie = soup::Cookie::new(&c.name, &c.value, &c.host, &c.path, -1);
        if let Ok(t) = glib::DateTime::from_unix_utc(c.expiry) {
            cookie.set_expires(&t);
        }
        cookie.set_secure(c.secure);
        cookie.set_http_only(c.http_only);
        cookie.set_same_site_policy(match c.same_site {
            0 => soup::SameSitePolicy::None,
            2 => soup::SameSitePolicy::Strict,
            _ => soup::SameSitePolicy::Lax,
        });
        let (left, finish) = (left.clone(), finish.clone());
        manager.add_cookie(&mut cookie, None::<&gio::Cancellable>, move |_| {
            left.set(left.get() - 1);
            if left.get() == 0 {
                finish();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_responses_split_once() {
        let body = "{\"a\":\"line\\nbreak\"}\nsecond line";
        assert_eq!(parse_response(format!("R 7 200\n{body}")), Some((7, 200, body.to_owned())));
        assert_eq!(parse_response("R 3 0\nTypeError: Failed to fetch".into()), Some((3, 0, "TypeError: Failed to fetch".into())));
        assert_eq!(parse_response("R 9 204\n".into()), Some((9, 204, String::new())));
        for bad in ["R 7 200", "X 7 200\n{}", "R x 200\n{}", "R 7\n{}", "R 7 200 1\n{}", "{\"type\":\"ready\"}"] {
            assert_eq!(parse_response(bad.into()), None, "{bad:?}");
        }
    }

    #[test]
    fn posted_messages_keep_their_kind() {
        assert_eq!(parse_posted("SR 1 200\nok"), Some(Posted::Text("R 1 200\nok".into())));
        assert_eq!(parse_posted(r#"J{"type":"ready","user":null}"#), Some(Posted::Json(serde_json::json!({"type":"ready","user":null}))));
        assert_eq!(parse_posted("J{broken"), None);
        assert_eq!(parse_posted("Xwhatever"), None);
    }

    #[test]
    fn shim_wraps_both_kinds() {
        assert!(SHIM_JS.contains("\"S\" + m") && SHIM_JS.contains("\"J\" + JSON.stringify(m)"));
    }
}
