// Release builds are GUI-subsystem: no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod anim;
mod budget;
mod chrome;
mod call;
mod classic;
mod data;
#[cfg(feature = "demo")]
mod demo;
/// Public builds: no demo mode at all, just the answer "off".
#[cfg(not(feature = "demo"))]
mod demo {
    pub fn on() -> bool {
        false
    }
    pub fn sample(_seed: u64, _w: u32, _h: u32) -> Option<image::DynamicImage> {
        None
    }
}
mod images;
mod ink;
mod live;
mod media;
mod nav;
mod presence;
mod settings;

use std::sync::Arc;

use gpui_kit::{
    App, AppContext as _, AssetSource, InteractiveElement as _, ParentElement as _, Styled as _, Bounds, Context, Entity, IntoElement, Render, Result, SharedString,
    TitlebarOptions, WeakEntity, Window, WindowBackgroundAppearance, WindowBounds, WindowOptions, px, size,
};

use crate::data::{Data, Users};
use crate::settings::Interface;

/// The window's root: builds exactly one interface and swaps it live (250 MB cap: never both).
pub struct Root {
    ui: Ui,
}

enum Ui {
    Classic(Entity<classic::shell::AppView>),
    New(Entity<ink::Shell>),
}

struct RootHandle(WeakEntity<Root>, gpui_kit::AnyWindowHandle);
impl gpui_kit::Global for RootHandle {}

/// Keeps Root alive while its window is closed to the tray, so its polling and notifications go on.
struct KeptRoot(Entity<Root>);
impl gpui_kit::Global for KeptRoot {}

impl Root {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let me = cx.entity().downgrade();
        cx.set_global(RootHandle(me, window.window_handle()));
        // Fresh installs start on the new interface; someone updating gets asked once (the new
        // interface shows the choice), and until they answer the new one is what they see.
        let (choice, ask) = match settings::interface() {
            Some(i) => (i, false),
            None if settings::existing_user() => (Interface::New, true),
            None => {
                settings::set_interface(Interface::New);
                (Interface::New, false)
            }
        };
        Self { ui: Self::build(choice, ask, window, cx) }
    }

    /// A new window for a Root kept from a closed one: rebuild the interface in it, since the old
    /// one's subscriptions and handles belonged to the old window.
    fn rehome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.entity().downgrade();
        cx.set_global(RootHandle(me, window.window_handle()));
        let i = settings::interface().unwrap_or(Interface::New);
        // Placeholder first, so the old interface is released before the new one exists.
        self.ui = Ui::New(cx.new(|cx| ink::Shell::blank(cx)));
        self.ui = Self::build(i, false, window, cx);
        cx.notify();
    }

    fn build(i: Interface, ask: bool, window: &mut Window, cx: &mut Context<Self>) -> Ui {
        match i {
            Interface::Classic => {
                ui::ink::theme::set_hosting(false);
                set_appearance(*cx.global::<ui::Appearance>(), cx);
                Ui::Classic(cx.new(|cx| classic::shell::AppView::new(window, cx)))
            }
            Interface::New => {
                ui::ink::theme::set_hosting(true);
                set_appearance(*cx.global::<ui::Appearance>(), cx);
                Ui::New(cx.new(|cx| ink::Shell::new(ask, window, cx)))
            }
        }
    }
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = match &self.ui {
            Ui::Classic(v) => v.clone().into_any_element(),
            Ui::New(v) => v.clone().into_any_element(),
        };
        // Every key passes here first. If focus is on something that's gone (the page it was on
        // was swapped away), no shortcut would hear the key: give focus back to the page and
        // replay the key there, so shortcuts work whatever had focus.
        gpui_kit::div()
            .size_full()
            .capture_key_down(cx.listener(|this, e: &gpui_kit::KeyDownEvent, window, cx| {
                let lost = match &this.ui {
                    Ui::Classic(v) => v.read(cx).focus_lost(window, cx).then(|| v.read(cx).page_focus()),
                    Ui::New(v) => v.read(cx).focus_lost(window, cx).then(|| v.read(cx).page_focus(cx)),
                };
                if let Some(fh) = lost {
                    window.focus(&fh, cx);
                    cx.stop_propagation();
                    let ks = e.keystroke.clone();
                    window.defer(cx, move |window, cx| {
                        window.dispatch_keystroke(ks, cx);
                    });
                }
            }))
            .child(view)
    }
}

/// Switch interface now (Settings, More, Ctrl K, the one-time choice). Saved, no restart: the old
/// tree is dropped first, then the other one is built over the same data.
pub fn switch_interface(i: Interface, cx: &mut App) {
    settings::set_interface(i);
    let Some((root, window)) = cx.try_global::<RootHandle>().and_then(|r| Some((r.0.upgrade()?, r.1))) else { return };
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, cx| {
            root.update(cx, |r, cx| {
                let same = matches!((&r.ui, i), (Ui::Classic(_), Interface::Classic) | (Ui::New(_), Interface::New));
                if !same {
                    // Placeholder first, so the old interface is released before the new one exists.
                    r.ui = Ui::New(cx.new(|cx| ink::Shell::blank(cx)));
                    r.ui = Root::build(i, false, window, cx);
                    cx.notify();
                }
            })
        });
    });
}

/// Lumen icons/fonts/emoji first, then gpui-kit's component icons.
struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        match ui::assets::LumenAssets.load(path)? {
            Some(b) => Ok(Some(b)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }
    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut v = ui::assets::LumenAssets.list(path)?;
        v.extend(gpui_kit::assets::Assets.list(path)?);
        Ok(v)
    }
}

/// Start the hidden WebView2 (in parallel with the first frame) and the live data source.
fn start_live() -> live::InstagramDataSource {
    use std::sync::atomic::{AtomicBool, Ordering};
    static NET: std::sync::OnceLock<net::Net> = std::sync::OnceLock::new();
    // Ready can arrive before NET is set; remember it so login still opens.
    static WANTS_LOGIN: AtomicBool = AtomicBool::new(false);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(mock::NOW, |d| d.as_secs() as i64);
    mock::set_now(now);
    mock::set_utc_offset(net::local_utc_offset());
    let net = net::Net::start(settings::profile_dir(net::Net::default_profile_dir(), &settings::account()), |event| {
        if let net::Event::NewMessage { thread } = &event {
            eprintln!("[rt] message {:?}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() % 100_000).unwrap_or(0));
            return net::watch::new_message(thread);
        }
        if event == net::Event::Realtime {
            eprintln!("[rt] poke {:?}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() % 100_000).unwrap_or(0));
            return net::watch::poke_all();
        }
        if let net::Event::Call(e) = event {
            return crate::call::push(e);
        }
        if matches!(event, net::Event::Typing { .. } | net::Event::Presence(_)) {
            return crate::presence::push(event);
        }
        eprintln!("[net] {event:?}");
        if let net::Event::LoggedIn { .. } = event {
            net::health::logged_in();
            // Views opened while signed out loaded empty; rebuild them now that there's a session.
            RELOAD_AFTER_LOGIN.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        // No session yet: Instagram's own login page, once.
        if event == (net::Event::Ready { user_id: None }) {
            match NET.get() {
                Some(net) => net.show_login(),
                None => WANTS_LOGIN.store(true, Ordering::SeqCst),
            }
        }
    });
    let _ = NET.set(net.clone());
    if WANTS_LOGIN.load(Ordering::SeqCst) {
        net.show_login();
    }
    let client = net::api::Client::new(net);
    // The home page's session tokens from last launch: skips a ~4 s fetch before anything loads.
    client.save_tokens_at(live::tokens_path(&settings::account()));
    live::InstagramDataSource::new(Arc::new(client))
}

/// Remember the window's place for the next launch (its restored size when maximized).
fn save_bounds(window: &gpui_kit::Window) {
    let (b, max) = match window.window_bounds() {
        WindowBounds::Windowed(b) => (b, false),
        WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => (b, true),
    };
    settings::save_window_bounds([b.origin.x.as_f32(), b.origin.y.as_f32(), b.size.width.as_f32(), b.size.height.as_f32()], max);
}

/// Tray icon: Open brings the window back, Quit exits.
fn start_tray(cx: &mut gpui_kit::App) {
    net::taskbar::GAME_MODE.store(settings::game_mode(), std::sync::atomic::Ordering::Relaxed);
    std::thread::spawn(|| {
        if let Err(e) = net::taskbar::set_jump_list() {
            eprintln!("[jump list] {e}");
        }
    });
    use std::sync::{Arc, Mutex};
    #[derive(Default)]
    struct Mail {
        events: Vec<net::tray::TrayEvent>,
        waker: Option<std::task::Waker>,
    }
    let mail: Arc<Mutex<Mail>> = Arc::default();
    let m = mail.clone();
    net::tray::start(net::APP_NAME, move |e| {
        let mut m = m.lock().unwrap();
        m.events.push(e);
        if let Some(w) = m.waker.take() {
            w.wake();
        }
    });
    cx.spawn(async move |cx| loop {
        let events = std::future::poll_fn(|c| {
            let mut m = mail.lock().unwrap();
            if m.events.is_empty() {
                m.waker = Some(c.waker().clone());
                std::task::Poll::Pending
            } else {
                std::task::Poll::Ready(std::mem::take(&mut m.events))
            }
        })
        .await;
        for e in events {
            match e {
                net::tray::TrayEvent::Open => cx.update(open_main_window),
                net::tray::TrayEvent::Hide => cx.update(hide_main_window),
                net::tray::TrayEvent::Go(target) => cx.update(|cx| nav::jump(cx, target)),
                net::tray::TrayEvent::Quit => cx.update(|cx| {
                    for w in cx.windows() {
                        let _ = w.update(cx, |_, window, _| save_bounds(window));
                    }
                    cx.quit()
                }),
            }
        }
    })
    .detach();
}

/// Set from the network thread when a sign-in lands; the UI thread rebuilds the views.
static RELOAD_AFTER_LOGIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Watch for a finished sign-in and rebuild the interface in place, so the feed, notes and chats
/// that loaded empty while signed out load again.
fn reload_after_login(cx: &mut App) {
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
        if !RELOAD_AFTER_LOGIN.swap(false, std::sync::atomic::Ordering::SeqCst) {
            continue;
        }
        let _ = cx.update(|cx| {
            let Some(RootHandle(root, handle)) = cx.try_global::<RootHandle>().map(|h| RootHandle(h.0.clone(), h.1)) else { return };
            let _ = handle.update(cx, |_, window, cx| {
                if let Some(root) = root.upgrade() {
                    root.update(cx, |r, cx| r.rehome(window, cx));
                }
            });
        });
    })
    .detach();
}

/// Re-read Windows' app mode and accent and rebuild the theme from the saved choices.
pub fn apply_appearance(cx: &mut App) {
    let mut a = *cx.global::<ui::Appearance>();
    a.system_dark = net::accent::system_dark();
    a.windows_accent = net::accent::windows_accent().unwrap_or(a.windows_accent);
    set_appearance(a, cx);
}

pub fn set_appearance(a: ui::Appearance, cx: &mut App) {
    cx.set_global(a);
    // While the new interface hosts classic's screens, they draw with its generated theme.
    let t = if ui::ink::theme::hosting() { ui::ink::ink().classic() } else { a.theme() };
    net::tray::set_dark_frame(t.mode == ui::Mode::Dark);
    cx.set_global(t);
    cx.refresh_windows();
}

/// Windows tells us on a worker thread when its mode or accent changes: flag it and wake a task
/// on the main thread that rebuilds the theme.
fn watch_system(cx: &mut App) {
    #[derive(Default)]
    struct Flag {
        dirty: bool,
        waker: Option<std::task::Waker>,
    }
    let flag: Arc<std::sync::Mutex<Flag>> = Arc::default();
    let f = flag.clone();
    net::accent::watch(move || {
        let mut f = f.lock().unwrap();
        f.dirty = true;
        if let Some(w) = f.waker.take() {
            w.wake();
        }
    });
    cx.spawn(async move |cx| loop {
        std::future::poll_fn(|c| {
            let mut f = flag.lock().unwrap();
            if std::mem::take(&mut f.dirty) {
                std::task::Poll::Ready(())
            } else {
                f.waker = Some(c.waker().clone());
                std::task::Poll::Pending
            }
        })
        .await;
        cx.update(apply_appearance);
    })
    .detach();
}

fn main() {
    let started = std::time::Instant::now();
    // One taqueria at a time: a second launch brings the running one back (from the tray too).
    // `--account` launches come from switching accounts, while the old process is still quitting.
    let args: Vec<String> = std::env::args().collect();
    // `--demo` runs beside your real taqueria (its own settings, no account, no network).
    if !demo::on() && !net::tray::claim_single_instance(args.iter().any(|a| a == "--account"), args.iter().any(|a| a == "--background")) {
        return;
    }
    gpui_kit::application().with_assets(Assets).run(move |cx: &mut App| {
        gpui_kit::init(cx);
        // A blinking caret in every text box, like Windows (530 ms phases).
        gpui_kit::base::Theme::global_mut(cx).cursor_blink = gpui_kit::base::input::CursorBlink::blinking(std::time::Duration::from_millis(530));
        ui::assets::register_fonts(cx);

        ui::theme::self_check();
        cx.set_global(ui::Appearance { pref: settings::theme_pref(), accent: settings::accent(), system_dark: net::accent::system_dark(), windows_accent: net::accent::windows_accent().unwrap_or(0x0095f6) });
        cx.set_global(cx.global::<ui::Appearance>().theme());
        watch_system(cx);
        #[cfg(feature = "demo")]
        let source: Arc<dyn crate::data::DataSource> = if demo::on() { Arc::new(demo::DemoSource) } else { Arc::new(start_live()) };
        #[cfg(not(feature = "demo"))]
        let source: Arc<dyn crate::data::DataSource> = Arc::new(start_live());
        cx.set_global(Users(Arc::new(source.users())));
        cx.set_global(crate::data::Overrides::default());
        cx.set_global(Data(source));
        images::init(cx);
        media::init(cx);
        classic::emoji_picker::init(cx);
        call::init(cx);
        presence::init(cx);
        budget::start(cx);
        // gpui-base read Windows "Animation effects" into App::reduce_motion during init.
        motion::set_reduced_motion(cx.reduce_motion());

        classic::bind_keys(cx);
        ink::bind_keys(cx);
        ui::ink::theme::set_spec(settings::ink_spec(), false);

        // Closing the window doesn't quit: with the tray on taqueria keeps running in it.
        cx.set_quit_mode(gpui_kit::QuitMode::Explicit);
        open_main_window(cx);
        if let Some(w) = main_window(cx) {
            // Cold-start metric: time from process start to the first frame being scheduled.
            let _ = w.update(cx, move |_, window, _| window.on_next_frame(move |_, _| eprintln!("first frame after {:?}", started.elapsed())));
        }
        cx.activate(true);
        start_tray(cx);
        reload_after_login(cx);
        // Started at login: Root needs a window to be built, so open one and close it to the tray
        // on its first frame.
        if std::env::args().any(|a| a == "--background") {
            if let Some(w) = main_window(cx) {
                let _ = w.update(cx, |_, window, _| window.on_next_frame(|_, cx| hide_main_window(cx)));
            }
        }
    });
}

/// The main window, if it's open.
fn main_window(cx: &App) -> Option<gpui_kit::AnyWindowHandle> {
    let handle = cx.try_global::<RootHandle>()?.1;
    cx.windows().into_iter().find(|w| *w == handle)
}

/// Show the main window: bring it forward if it's open, else open a new one over the kept Root.
fn open_main_window(cx: &mut App) {
    if let Some(w) = main_window(cx) {
        let _ = w.update(cx, |_, window, _| window.activate_window());
        return;
    }
    // Where you left it, if that spot is still on a connected screen; else centered.
    let centered = Bounds::centered(None, size(px(1280.), px(840.)), cx);
    let window_bounds = match settings::window_bounds() {
        Some(([x, y, w, h], max)) => {
            let b = Bounds::new(gpui_kit::point(px(x), px(y)), size(px(w), px(h)));
            let visible = cx.displays().iter().any(|d| d.bounds().intersects(&b));
            match (visible, max) {
                (true, true) => WindowBounds::Maximized(b),
                (true, false) => WindowBounds::Windowed(b),
                (false, _) => WindowBounds::Windowed(centered),
            }
        }
        None => WindowBounds::Windowed(centered),
    };
    let options = WindowOptions {
        window_bounds: Some(window_bounds),
        window_min_size: Some(size(px(960.), px(620.))),
        titlebar: Some(TitlebarOptions { title: Some(net::APP_NAME.into()), appears_transparent: true, traffic_light_position: None }),
        window_background: WindowBackgroundAppearance::Opaque,
        app_id: Some("taqueria".into()),
        ..Default::default()
    };
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        // Zoom you left taqueria at (Ctrl + / Ctrl -).
        if let Some(z) = settings::zoom() {
            ui::zoom::set_zoom(z);
            window.set_rem_size(gpui_kit::px(16. * ui::zoom::zoom()));
        }
        let view = match cx.try_global::<KeptRoot>().map(|k| k.0.clone()) {
            Some(root) => {
                root.update(cx, |r, cx| r.rehome(window, cx));
                root
            }
            None => {
                let root = cx.new(|cx| Root::new(window, cx));
                cx.set_global(KeptRoot(root.clone()));
                root
            }
        };
        window.on_window_should_close(cx, close_main);
        view
    });
    match opened {
        Ok(_) => net::tray::set_main_window_visible(true),
        Err(e) => eprintln!("[window] couldn't open: {e}"),
    }
}

/// The main window is closing (its close button or the compositor). Returns whether it may close:
/// with the tray on it closes to the tray and taqueria keeps running; with it off taqueria quits.
pub fn close_main(window: &mut Window, cx: &mut App) -> bool {
    save_bounds(window);
    if settings::tray() {
        // In the tray: posts / reels / notes go quiet (calls aren't media, they keep going).
        media::pause(cx);
        net::tray::set_main_window_visible(false);
    } else {
        cx.quit();
    }
    true
}

/// Close the main window to the tray (the tray menu, `--background`).
fn hide_main_window(cx: &mut App) {
    let Some(w) = main_window(cx) else { return };
    let _ = w.update(cx, |_, window, cx| {
        save_bounds(window);
        media::pause(cx);
        window.remove_window();
    });
    net::tray::set_main_window_visible(false);
}
