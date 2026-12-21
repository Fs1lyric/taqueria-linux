//! The new interface (DESIGN.md): generated themes, columns, motion. Lives beside `classic`;
//! shared code reaches it only through `nav`. Phase 2: the shell (title bar, rail, page card,
//! detail column with the fit policy, section transitions) hosting classic's screens, which are
//! replaced one by one in the next phases.

mod columns;
mod messages;
mod notifications;
#[cfg(feature = "demo")]
mod kitchen;
mod palette;
pub(crate) mod settings;

use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement, IntoElement, KeyBinding, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, WindowControlArea, actions, div, point, prelude::FluentBuilder,
};
use motion::{Animated, Ease, Tween, ms};
use crate::classic::shell::{AppView, Section};
use ui::{
    ink::{
        Button, InkText, T, ink,
        Kind, feel, IconButton,
        overlay::{Dialog, DialogAction, Entry, Menu, Toasts, Tone},
        key_hint, glyph, radius,
    },
    px,
};

use crate::settings::Interface;
use ui::ink::theme::Mode;

actions!(ink, [TogglePalette, Dismiss, ToggleMode, GoHome, GoExplore, GoReels, GoMessages, ToggleNotifications]);

/// Change the theme (saved), crossfading every token.
pub fn set_theme(f: impl FnOnce(&mut ui::ink::theme::Spec), cx: &mut App) {
    let mut s = ui::ink::theme::spec();
    f(&mut s);
    ui::ink::theme::set_spec(s, true);
    crate::settings::save_ink_spec(s);
    cx.refresh_windows();
}

pub const TITLE_H: f32 = 38.;

/// The new interface's keys. Bound app-wide like classic's and after them, so they win the tie
/// (GPUI ranks context-free bindings deepest); under classic nothing handles them and classic's run.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-k", TogglePalette, None),
        KeyBinding::new("escape", Dismiss, None),
        KeyBinding::new("ctrl-shift-l", ToggleMode, None),
        KeyBinding::new("ctrl-1", GoHome, None),
        KeyBinding::new("ctrl-2", GoExplore, None),
        KeyBinding::new("ctrl-3", GoReels, None),
        KeyBinding::new("ctrl-4", GoMessages, None),
        KeyBinding::new("ctrl-5", ToggleNotifications, None),
        // Same context as classic's and bound after it, so these win inside the new shell; under
        // the classic interface nothing handles them and classic's own bindings run.
        KeyBinding::new("n", ToggleNotifications, Some("Lumen && !Input")),
        KeyBinding::new("/", TogglePalette, Some("Lumen && !Input")),
    ]);
}

pub const RAIL_W: f32 = 64.;
const ITEM: f32 = 40.;
const ITEM_GAP: f32 = 4.;
const RAIL_PAD: f32 = 12.;

/// What the page card shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Place {
    Home,
    Explore,
    Reels,
    Messages,
    Profile,
    Settings,
    #[cfg(feature = "demo")]
    Kitchen,
}

impl Place {
    fn section(self) -> Section {
        match self {
            Place::Home => Section::Home,
            Place::Explore => Section::Explore,
            Place::Reels => Section::Reels,
            Place::Messages => Section::Messages,
            Place::Profile => Section::Profile,
            Place::Settings => Section::Settings,
            #[cfg(feature = "demo")]
            Place::Kitchen => Section::Home,
        }
    }
    fn from_section(s: Section) -> Self {
        match s {
            Section::Messages => Place::Messages,
            Section::Profile => Place::Profile,
            Section::Settings => Place::Settings,
            Section::Reels => Place::Reels,
            Section::Explore | Section::Collection | Section::Suggested => Place::Explore,
            Section::Home => Place::Home,
        }
    }
}

/// Rail slots: top group (sections, then the Notifications column toggle) and bottom group.
const TOP: [(Option<Place>, &str, &str, &str, &str); 5] = [
    (Some(Place::Home), "house", "house-fill", "Home", "Ctrl 1"),
    (Some(Place::Explore), "compass", "compass", "Explore", "Ctrl 2"),
    (Some(Place::Reels), "clapperboard", "clapperboard-fill", "Reels", "Ctrl 3"),
    (Some(Place::Messages), "send", "send-fill", "Messages", "Ctrl 4"),
    (None, "heart", "heart-fill", "Notifications", "Ctrl 5"),
];
const BOTTOM: [(Place, &str, &str); 2] = [(Place::Profile, "user", "Profile"), (Place::Settings, "settings", "Settings")];

pub struct Shell {
    focus: FocusHandle,
    toasts: Entity<Toasts>,
    dialog: Option<Entity<Dialog>>,
    palette: Option<Entity<palette::Palette>>,
    menu: Option<Entity<Menu>>,
    /// Classic's screens, chrome-less, until each is rebuilt (`None` only in `blank`).
    classic: Option<Entity<AppView>>,
    place: Place,
    /// A section switch in flight: the old page leaves (80 ms), then this one enters (140 ms).
    pending: Option<Place>,
    swap: Tween<f32>,
    /// +1 moving down the rail, -1 up: pages slide 8 px that way.
    dir: f32,
    /// Rail selection pill's y (layout px from the rail's top).
    pill: Animated<f32>,
    pill_placed: bool,
    /// The detail column (Notifications for now): open stamp, its space (0..1, the page narrows
    /// with it), its content's fade, and its width while closing.
    detail: Option<u64>,
    detail_p: Tween<f32>,
    detail_c: Tween<f32>,
    detail_w: f32,
    /// Notifications opened this run (its rail dot clears).
    notif_seen: bool,
    /// The side column (Notifications) is open.
    col_shown: bool,
    /// Home's floating Messages: the pill opened into its panel, and how far (0 pill, 1 panel).
    dock_open: bool,
    dock_p: Tween<f32>,
    /// The tokens classic's `Theme` was last filled from.
    synced: std::sync::Arc<ui::ink::Ink>,
    stamp: u64,
    #[cfg(feature = "demo")]
    sink: Option<Entity<kitchen::Kitchen>>,
}

impl Shell {
    /// `ask`: someone updating from before the redesign; show the one-time choice.
    pub fn new(ask: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let toasts = cx.new(|_| Toasts::default());
        let t = toasts.downgrade();
        crate::nav::register(cx, move |req, cx| match req {
            crate::nav::Req::Toast { title, body, kind, action } => {
                let t = t.clone();
                cx.defer(move |cx| {
                    let _ = t.update(cx, |t, cx| t.push(title, body, Tone::from_kind(kind), action.map(|(l, a)| (l, std::rc::Rc::new(move |_: &mut Window, cx: &mut App| a(cx)) as ui::ink::overlay::Act)), cx));
                });
            }
            crate::nav::Req::Front => {
                net::tray::show_main_window();
                if let Some(w) = cx.active_window().or_else(|| cx.windows().first().copied()) {
                    cx.defer(move |cx| drop(w.update(cx, |_, window, _| window.activate_window())));
                }
            }
            // Screens that answer these arrive with the messages / profile phases.
            crate::nav::Req::OpenThread(_) | crate::nav::Req::ReloadProfile | crate::nav::Req::Jump(_) => {}
        });
        let handle = ShellHandle(cx.entity().downgrade(), window.window_handle());
        cx.set_global(handle);
        let classic = cx.new(|cx| AppView::embedded(window, cx));
        // Classic registered its own nav handler; toasts come here, the rest goes to its screens.
        let t = toasts.downgrade();
        let me = cx.entity().downgrade();
        crate::nav::register(cx, move |req, cx| match req {
            crate::nav::Req::Toast { title, body, kind, action } => {
                let t = t.clone();
                cx.defer(move |cx| {
                    let _ = t.update(cx, |t, cx| t.push(title, body, Tone::from_kind(kind), action.map(|(l, a)| (l, std::rc::Rc::new(move |_: &mut Window, cx: &mut App| a(cx)) as ui::ink::overlay::Act)), cx));
                });
            }
            crate::nav::Req::OpenThread(id) => crate::classic::shell::open_thread(cx, id),
            crate::nav::Req::Front => crate::classic::shell::bring_to_front(cx),
            crate::nav::Req::ReloadProfile => crate::classic::profile::reload(cx),
            // The jump list's "Notifications" opens the new column; the rest are classic's.
            crate::nav::Req::Jump(3) => {
                let me = me.clone();
                cx.defer(move |cx| {
                    let _ = me.update(cx, |s, cx| {
                        if s.detail.is_none() {
                            s.toggle_notifications(cx);
                        }
                    });
                });
            }
            crate::nav::Req::Jump(target) => crate::classic::shell::jump(cx, target),
        });
        #[cfg(feature = "demo")]
        // `LUMEN_SHOTS`: README screenshots, so the demo-only kitchen sink stays out of them.
        let sink = (crate::demo::on() && std::env::var_os("LUMEN_SHOTS").is_none()).then(|| cx.new(|cx| kitchen::Kitchen::new(window, cx)));
        let mut this = Self {
            focus,
            toasts,
            dialog: None,
            palette: None,
            menu: None,
            classic: Some(classic),
            #[cfg(feature = "demo")]
            place: if sink.is_some() { Place::Kitchen } else { Place::Home },
            #[cfg(not(feature = "demo"))]
            place: Place::Home,
            pending: None,
            swap: Tween::fade(1.0),
            dir: 1.,
            pill: Animated::new(0., feel::INDICATOR),
            pill_placed: false,
            detail: None,
            detail_p: Tween::new(0.0),
            detail_c: Tween::fade(0.0),
            detail_w: columns::DETAIL.default,
            notif_seen: false,
            col_shown: false,
            dock_open: false,
            dock_p: Tween::new(0.0),
            synced: ink(),
            stamp: 0,
            #[cfg(feature = "demo")]
            sink,
        };
        if ask {
            this.ask_interface(window, cx);
        }
        this
    }

    /// Holds the window while a switch swaps trees (never rendered for long).
    pub fn blank(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            toasts: cx.new(|_| Toasts::default()),
            dialog: None,
            palette: None,
            menu: None,
            classic: None,
            place: Place::Home,
            pending: None,
            swap: Tween::fade(1.0),
            dir: 1.,
            pill: Animated::new(0., feel::INDICATOR),
            pill_placed: false,
            detail: None,
            detail_p: Tween::new(0.0),
            detail_c: Tween::fade(0.0),
            detail_w: columns::DETAIL.default,
            notif_seen: false,
            col_shown: false,
            dock_open: false,
            dock_p: Tween::new(0.0),
            synced: ink(),
            stamp: 0,
            #[cfg(feature = "demo")]
            sink: None,
        }
    }

    // ---------- places and columns ----------

    fn rail_index(p: Place) -> usize {
        match p {
            Place::Home => 0,
            Place::Explore => 1,
            Place::Reels => 2,
            Place::Messages => 3,
            Place::Profile => 10,
            Place::Settings => 11,
            #[cfg(feature = "demo")]
            Place::Kitchen => 9,
        }
    }

    /// Switch the page: the old one leaves upward (80 ms), the new one rises in (140 ms), both
    /// sliding 8 px the way you moved along the rail.
    fn go(&mut self, to: Place, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.pending.unwrap_or(self.place);
        if to == current && to != Place::Profile {
            return;
        }
        self.dir = if Self::rail_index(to) >= Self::rail_index(current) { 1. } else { -1. };
        // Your own profile, even if someone else's was open.
        if to == Place::Profile && self.place == Place::Profile {
            return self.apply(to, window, cx);
        }
        self.pending = Some(to);
        self.swap.animate_to(0., ms(80), Ease::In(2));
        cx.notify();
    }

    fn apply(&mut self, to: Place, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(c) = &self.classic {
            c.update(cx, |a, cx| {
                if to == Place::Profile {
                    a.show_profile(0, window, cx);
                } else {
                    a.select(to.section(), cx);
                }
            });
        }
        self.place = to;
        // Always: the old page's text box can still be on screen this frame, then vanish.
        let fh = self.page_focus(cx);
        window.focus(&fh, cx);
    }

    /// Keys go to the page: classic's handlers (J / K, F1, Ctrl N…) sit on its root, under this
    /// shell's, so focusing there reaches both.
    fn focus_page(&self, window: &mut Window, cx: &mut App) {
        let fh = self.page_focus(cx);
        if !fh.contains_focused(window, cx) {
            window.focus(&fh, cx);
        }
    }

    pub(crate) fn page_focus(&self, cx: &App) -> FocusHandle {
        self.classic.as_ref().map_or_else(|| self.focus.clone(), |c| c.read(cx).page_focus())
    }

    /// Focus is on nothing on screen (what had it was drawn away), and no popup of ours holds it.
    pub(crate) fn focus_lost(&self, window: &Window, cx: &App) -> bool {
        self.palette.is_none() && self.menu.is_none() && self.dialog.is_none() && !self.focus.contains_focused(window, cx)
    }

    /// After a click on the title bar or rail, unless that click opened something holding focus.
    fn chrome_clicked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_none() && self.menu.is_none() && self.dialog.is_none() {
            self.focus_page(window, cx);
        }
    }

    /// Open or close the detail column (stamped: the fit policy closes the oldest first).
    /// Fold choreography: opening, the space opens (280 ms) and the content arrives into it after
    /// 120 ms; closing, the content leaves first (90 ms), then the space closes (240 ms).
    fn toggle_notifications(&mut self, cx: &mut Context<Self>) {
        if self.detail.take().is_none() {
            self.notif_seen = true;
            self.stamp += 1;
            self.detail = Some(self.stamp);
        }
        cx.notify();
    }

    /// Home's Messages pill opens into its floating panel (Instagram web's), and back.
    fn set_dock(&mut self, open: bool, cx: &mut Context<Self>) {
        self.dock_open = open;
        if open {
            self.dock_p.animate_to(1., ms(260), Ease::PANEL);
        } else {
            self.dock_p.animate_to(0., ms(200), Ease::Out(3));
        }
        cx.notify();
    }

    /// The pill (Messages, unread, recent faces) at the page's bottom-right; it grows from that
    /// corner into a 380 px panel (inbox, or a chat with its composer) and shrinks back into it.
    fn dock(&mut self, area_w: f32, main_w: f32, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.place != Place::Home || self.pending.is_some() {
            return None;
        }
        let m = self.classic.as_ref()?.read(cx).messages();
        let i = ink();
        let t = self.dock_p.value().clamp(0., 1.);
        let vh = ui::zoom::viewport(window).height - TITLE_H - 4.;
        let (pw, ph, w, h) = (236., 52., 380., (vh - 40.).min(560.).max(240.));
        let (cw, ch, r) = (pw + (w - pw) * t, ph + (h - ph) * t, 26. + (16. - 26.) * t);
        let pill_o = (1. - t / 0.3).clamp(0., 1.);
        let panel_o = ((t - 0.4) / 0.6).clamp(0., 1.);
        let unread = self.classic.as_ref().map_or(0, |c| c.read(cx).unread_threads(cx));
        let scale = window.scale_factor() * ui::zoom::zoom();
        // Each face opens its chat straight in the panel (its name on hover), as on Instagram.
        let faces: Vec<AnyElement> = m
            .read(cx)
            .recent_threads(3, cx)
            .into_iter()
            .map(|(tid, uid, title)| {
                let u = crate::data::user(cx, uid).clone();
                let img = crate::images::get(crate::images::ImageKey::new(u.avatar_seed, 24., 24., scale), cx);
                let m = m.clone();
                let face = div()
                    .id(gpui_kit::ElementId::NamedInteger("dock-face".into(), tid))
                    .ml(px(-8.))
                    .rounded(px(radius::FULL))
                    .border_2()
                    .border_color(i.overlay)
                    .hover(|s| s.border_color(ink().edge_strong))
                    .role(gpui_kit::Role::Button)
                    .aria_label(u.username.clone())
                    .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, w, cx| {
                        cx.stop_propagation();
                        this.set_dock(true, cx);
                        m.update(cx, |m, cx| m.open_thread(tid, w, cx));
                    }))
                    .child(ui::ink::avatar(img, &u.initials(), 24., None));
                ui::ink::tooltip(face, Some(title), None).into_any_element()
            })
            .collect();
        let pane = m.read(cx).pane.as_ref().map(|p| crate::classic::messages::thread_name(cx, &p.thread));
        let pill = div()
            .absolute()
            .right_0()
            .bottom_0()
            .w(px(pw))
            .h(px(ph))
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(10.))
            .opacity(pill_o)
            .child(div().relative().child(glyph("send", 20.).text_color(i.text)).when(unread > 0, |d| d.child(div().absolute().top(px(-8.)).right(px(-10.)).child(ui::ink::count_pill(unread, false)))))
            .child(div().flex_1().ink(T::BodyStrong).text_color(i.text).child("Messages"))
            .child(div().flex().pl(px(8.)).children(faces));
        let header = div()
            .h(px(52.))
            .flex_shrink_0()
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(4.))
            .border_b_1()
            .border_color(i.edge)
            .when(pane.is_some(), |d| {
                let m = m.clone();
                d.child(IconButton::new("dock-back", "chevron-left").size(32.).on_surface(i.overlay).tooltip("All chats").on_click(move |_, _, cx| {
                    m.update(cx, |m, cx| {
                        m.pane = None;
                        cx.notify();
                    })
                }))
            })
            .child(div().flex_1().min_w_0().pl(px(if pane.is_some() { 2. } else { 8. })).truncate().ink(T::Lg).text_color(i.text).child(pane.clone().unwrap_or_else(|| "Messages".into())))
            .child(IconButton::new("dock-expand", "maximize-2").size(32.).on_surface(i.overlay).tooltip("Open in Messages").on_click(cx.listener(|this, _, w, cx| {
                this.dock_open = false;
                this.dock_p.snap(0.);
                this.go(Place::Messages, w, cx);
            })))
            .child(IconButton::new("dock-close", "x").size(32.).on_surface(i.overlay).tooltip("Close").on_click(cx.listener(|this, _, _, cx| this.set_dock(false, cx))));
        let compose = pane.is_none().then(|| {
            div()
                .id("dock-compose")
                .absolute()
                .right(px(16.))
                .bottom(px(16.))
                .size(px(44.))
                .rounded(px(radius::FULL))
                .bg(i.overlay)
                .border_1()
                .border_color(i.edge_strong)
                .shadow(ui::ink::shadow_md())
                .flex()
                .items_center()
                .justify_center()
                .hover(|s| s.bg(ink().wash3))
                // Over the list, but its own button: the chat under it never gets the click.
                .occlude()
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .role(gpui_kit::Role::Button)
                .aria_label("New message")
                // The New message popup, right here; picking someone opens the chat in this panel.
                .on_click({
                    let m = m.clone();
                    move |_, w, cx| m.update(cx, |m, cx| m.open_new_message(w, cx))
                })
                .child(glyph("square-pen", 18.).text_color(i.text))
        });
        let panel = (t > 0.001).then(|| {
            div()
                .absolute()
                .right_0()
                .bottom_0()
                .w(px(w))
                .h(px(h))
                .flex()
                .flex_col()
                .opacity(panel_o)
                .child(header)
                .child(div().flex_1().min_h_0().relative().child(m.clone()).children(compose))
        });
        let open = self.dock_open;
        Some(
            div()
                .id("ink-dock")
                .absolute()
                .right(px(area_w - main_w + 16.))
                .bottom(px(20.))
                .w(px(cw))
                .h(px(ch))
                .rounded(px(r))
                .bg(i.overlay)
                .border_1()
                .border_color(i.edge)
                .shadow(if t > 0.01 { ui::ink::shadow_lg() } else { ui::ink::shadow_md() })
                .overflow_hidden()
                .occlude()
                .when(!open, |d| {
                    let m = m.clone();
                    d.cursor_pointer()
                        .hover(|s| s.bg(ui::ink::theme::mix(ink().overlay, ink().text, 0.07)).border_color(ink().edge_strong))
                        .role(gpui_kit::Role::Button)
                        .aria_label("Messages")
                        // The pill itself is the inbox; a face is a chat.
                        .on_click(cx.listener(move |this, _, _, cx| {
                            m.update(cx, |m, cx| {
                                m.pane = None;
                                cx.notify();
                            });
                            this.set_dock(true, cx);
                        }))
                })
                .child(pill)
                .children(panel)
                .into_any_element(),
        )
    }

    /// The detail column's width if it fits beside the page in this window (layout px).
    fn detail_fit(&self, window: &Window) -> Option<f32> {
        let area = ui::zoom::viewport(window).width - RAIL_W - 4.;
        columns::fit(area, columns::HOSTED_MIN, &[(columns::DETAIL, self.detail)])[0]
    }

    fn more_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.entity().downgrade();
        let me2 = me.clone();
        let (me4, me5) = (me.clone(), me.clone());
        let dark = ui::ink::theme::spec().mode == Mode::Dark;
        // Everything classic's More menu had, plus the new interface's own.
        let entries = vec![
            Entry::item("Settings", move |w, cx| drop(me.update(cx, |s, cx| s.go(Place::Settings, w, cx)))).icon("settings"),
            Entry::item("Your activity", |_, cx| crate::classic::shell::open_collection(cx, crate::data::CollectionKey::Liked)).icon("activity"),
            Entry::item("Saved", move |w, cx| {
                crate::classic::profile::show_saved_tab(cx);
                drop(me4.update(cx, |s, cx| s.go(Place::Profile, w, cx)));
            })
            .icon("bookmark"),
            Entry::item("Search", move |w, cx| drop(me2.update(cx, |s, cx| s.toggle_palette(w, cx)))).icon("search").shortcut("Ctrl K"),
            Entry::item(if dark { "Light mode" } else { "Dark mode" }, |_, cx| set_theme(|s| s.mode = if s.mode == Mode::Dark { Mode::Light } else { Mode::Dark }, cx)).icon("moon").shortcut("Ctrl Shift L"),
            Entry::item("Replay onboarding", move |_, cx| drop(me5.update(cx, |s, cx| if let Some(c) = &s.classic { c.update(cx, |a, cx| a.replay_onboarding(cx)) }))).icon("play"),
            Entry::item("Support taqueria", |_, cx| cx.open_url("https://ko-fi.com/3otxe")).icon("heart"),
            Entry::Sep,
            Entry::item("Switch to the classic interface", |_, cx| crate::switch_interface(Interface::Classic, cx)).icon("square"),
            Entry::item("Switch accounts", |_, cx| crate::classic::shell::open_accounts(cx)).icon("user"),
            // A fresh account id opens Instagram's sign-in, same as classic's Log out.
            Entry::item("Log out", |_, cx| match crate::settings::switch_to(&format!("a{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0))) {
                Ok(()) => {
                    crate::settings::forget_account(&crate::settings::account());
                    cx.quit()
                }
                Err(e) => crate::nav::toast(cx, "Couldn't log out", e.to_string(), 3),
            })
            .danger(),
        ];
        let vh = ui::zoom::viewport(window).height;
        let at = point(px(RAIL_W - 6.), px(vh - RAIL_PAD - ITEM));
        let m = cx.new(|cx| Menu::new(entries, at, Anchor::BottomLeft, window, cx));
        self.menu = Some(m);
        cx.notify();
    }

    fn rail_button(&self, id: &'static str, icon: &'static str, label: &'static str, keys: Option<&'static str>, on: bool, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::Stateful<gpui_kit::Div> {
        let i = ink();
        let el = div()
            .id(id)
            .group("rail-item")
            .relative()
            .size(px(ITEM))
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .rounded(px(10.))
            .hover(|s| s.bg(ink().hover))
            .role(gpui_kit::Role::Tab)
            .aria_label(label);
        let el = ui::ink::ripple(el, (gpui_kit::ElementId::from(id), "ripple"), 10., i.ripple, window, cx);
        let el = ui::ink::focusable(el, &gpui_kit::ElementId::from(id), i.window, window, cx);
        let el = ui::ink::tooltip(el, Some(label.into()), keys.map(Into::into));
        el.child(glyph(icon, 20.).text_color(if on { i.accent } else { i.text2 }).group_hover("rail-item", move |s| if on { s } else { s.text_color(ink().text) }))
    }

    fn rail(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let i = ink();
        let vh = ui::zoom::viewport(window).height - TITLE_H;
        let shown = self.pending.unwrap_or(self.place);
        // The pill glides to the page you picked (a machined slide, no bounce).
        let y = match shown {
            #[cfg(feature = "demo")]
            Place::Kitchen => RAIL_PAD + 5. * (ITEM + ITEM_GAP) + 8.,
            Place::Profile => vh - RAIL_PAD - 3. * ITEM - 2. * ITEM_GAP,
            Place::Settings => vh - RAIL_PAD - 2. * ITEM - ITEM_GAP,
            p => RAIL_PAD + Self::rail_index(p) as f32 * (ITEM + ITEM_GAP),
        };
        if self.pill_placed {
            self.pill.animate_to(y);
        } else {
            self.pill.snap(y);
            self.pill_placed = true;
        }
        motion::drive(window, self.pill.tick());
        let notifs = self.detail.is_some();
        let unread = self.classic.as_ref().map_or(0, |c| c.read(cx).unread_threads(cx));
        let top: Vec<AnyElement> = TOP
            .iter()
            .map(|&(place, icon, active, label, keys)| {
                let on = place.map_or(notifs, |p| p == shown);
                let mut b = self.rail_button(label, if on { active } else { icon }, label, Some(keys), on, window, cx);
                // Unread chats on Messages; a dot on Notifications until it's first opened this run.
                if place == Some(Place::Messages) && unread > 0 {
                    b = b.child(div().absolute().top(px(-2.)).right(px(-4.)).child(ui::ink::count_pill(unread, false)));
                } else if place.is_none() && !self.notif_seen {
                    b = b.child(div().absolute().top(px(6.)).right(px(6.)).size(px(10.)).rounded(px(radius::FULL)).bg(i.accent).border_2().border_color(i.window));
                }
                match place {
                    Some(p) => b.on_click(cx.listener(move |this, _, w, cx| this.go(p, w, cx))).into_any_element(),
                    // A column, not a page: its own fill, no pill.
                    None => b.when(notifs, |d| d.bg(ink().selected)).on_click(cx.listener(|this, _, _, cx| this.toggle_notifications(cx))).into_any_element(),
                }
            })
            .collect();
        let bottom: Vec<AnyElement> = BOTTOM
            .iter()
            .map(|&(p, icon, label)| self.rail_button(label, icon, label, None, p == shown, window, cx).on_click(cx.listener(move |this, _, w, cx| this.go(p, w, cx))).into_any_element())
            .collect();
        let more = self.rail_button("More", "ellipsis", "More", None, false, window, cx).when(self.menu.is_some(), |d| d.bg(ink().hover)).on_click(cx.listener(|this, _, w, cx| this.more_menu(w, cx)));
        #[cfg(feature = "demo")]
        let kitchen = self.sink.is_some().then(|| self.rail_button("Kitchen sink", "aperture", "Kitchen sink (demo)", None, shown == Place::Kitchen, window, cx).on_click(cx.listener(|this, _, w, cx| this.go(Place::Kitchen, w, cx))));
        #[cfg(not(feature = "demo"))]
        let kitchen: Option<gpui_kit::Stateful<gpui_kit::Div>> = None;
        div()
            .id("ink-rail")
            .relative()
            .w(px(RAIL_W))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_center()
            .py(px(RAIL_PAD))
            .gap(px(ITEM_GAP))
            .role(gpui_kit::Role::TabList)
            .child(div().absolute().left(px((RAIL_W - ITEM) / 2.)).top(px(self.pill.value())).size(px(ITEM)).rounded(px(10.)).bg(i.selected))
            .children(top)
            .when_some(kitchen, |d, k| d.child(div().h(px(4.))).child(k))
            .child(div().flex_1())
            .children(bottom)
            .child(more)
            .into_any_element()
    }

    fn ask_interface(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let d = cx.new(|cx| {
            Dialog::new(
                "Try the new taqueria",
                "taqueria has a new look: columns, a calmer palette and smoother motion. Prefer the old one? Keep it, and switch any time in Settings, More or Ctrl K.",
                vec![
                    DialogAction::new("Keep the classic look", Kind::Secondary, |_, cx| crate::switch_interface(Interface::Classic, cx)),
                    DialogAction::new("Try the new taqueria", Kind::Primary, |_, _| crate::settings::set_interface(Interface::New)),
                ],
                window,
                cx,
            )
        });
        // Closed without picking (Esc, scrim): they're looking at the new one, so that's the answer.
        cx.subscribe(&d, |_, _, _: &gpui_kit::DismissEvent, _| {
            if crate::settings::interface().is_none() {
                crate::settings::set_interface(Interface::New);
            }
        })
        .detach();
        self.dialog = Some(d);
    }

    pub fn toast(&self, title: impl Into<SharedString>, body: impl Into<SharedString>, tone: Tone, cx: &mut App) {
        let (title, body) = (title.into(), body.into());
        self.toasts.update(cx, |t, cx| t.push(title, body, tone, None, cx));
    }

    fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.palette {
            Some(p) => p.update(cx, |p, cx| p.close(cx)),
            None => {
                let p = cx.new(|cx| palette::Palette::new(window, cx));
                cx.subscribe_in(&p, window, |this, _, ev: &palette::Run, window, cx| this.run(ev.clone(), window, cx)).detach();
                self.palette = Some(p);
            }
        }
        cx.notify();
    }

    fn run(&mut self, cmd: palette::Run, window: &mut Window, cx: &mut Context<Self>) {
        use palette::Run;
        self.focus_page(window, cx);
        match cmd {
            Run::Home => self.go(Place::Home, window, cx),
            Run::Explore => self.go(Place::Explore, window, cx),
            Run::Reels => self.go(Place::Reels, window, cx),
            Run::Messages => self.go(Place::Messages, window, cx),
            Run::Profile => self.go(Place::Profile, window, cx),
            Run::Settings => self.go(Place::Settings, window, cx),
            Run::Notifications => {
                if self.detail.is_none() {
                    self.toggle_notifications(cx);
                }
            }
            // Classic's screens still own these: hand them over.
            Run::NewMessage => crate::classic::shell::jump(cx, 4),
            Run::Refresh => window.dispatch_action(Box::new(crate::classic::shell::RefreshFeed), cx),
            Run::Shortcuts => window.dispatch_action(Box::new(crate::classic::shell::ShowShortcuts), cx),
            Run::GameMode => {
                let on = !crate::settings::game_mode();
                crate::settings::set("game_mode", on);
                net::taskbar::GAME_MODE.store(on, std::sync::atomic::Ordering::Relaxed);
                self.toast(if on { "Game mode on" } else { "Game mode off" }, if on { "Quiet while a fullscreen game runs" } else { "Pop-ups show during games too" }, Tone::Info, cx);
            }
            Run::CalmFeed => {
                let on = !crate::settings::calm_feed();
                crate::settings::set("calm_feed", on);
                window.dispatch_action(Box::new(crate::classic::shell::RefreshFeed), cx);
                self.toast(if on { "Calm feed on" } else { "Calm feed off" }, if on { "Photos from people you follow, nothing else" } else { "Reels and suggestions are back" }, Tone::Info, cx);
            }
            Run::Classic => crate::switch_interface(Interface::Classic, cx),
            Run::Mode => set_theme(|s| s.mode = if s.mode == Mode::Dark { Mode::Light } else { Mode::Dark }, cx),
            Run::Base(b) => set_theme(|s| s.base = b, cx),
            Run::Accent(a) => set_theme(|s| s.accent = a, cx),
            Run::Contrast(k) => set_theme(|s| s.contrast = k, cx),
            Run::PersonProfile(user) => crate::classic::shell::open_profile(cx, user),
            Run::Collection(key) => crate::classic::shell::open_collection(cx, key),
            Run::ClearRecent => {}
            Run::Person(user) => {
                let source = cx.global::<crate::data::Data>().0.clone();
                cx.spawn(async move |_, cx| {
                    let thread = cx.background_executor().spawn(async move { source.thread_for_user(user) }).await;
                    let _ = cx.update(|cx| match thread {
                        Some(t) => crate::classic::shell::open_thread(cx, t),
                        None => crate::classic::shell::open_profile(cx, user),
                    });
                })
                .detach();
            }
        }
    }

    fn title_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let i = ink();
        let maximized = window.is_maximized();
        let (back, fwd, update, slow) = self.classic.as_ref().map_or((false, false, None, false), |c| {
            let a = c.read(cx);
            let (b, f) = a.can_go();
            (b, f, a.update_version(), a.slow_motion())
        });
        let caption = |id: &'static str, mark: &'static str, label: &'static str, area: WindowControlArea, close: bool| {
            let (hover, press) = if close { (i.close, i.close.opacity(0.8)) } else { (i.hover, i.wash3) };
            // Windows' own caption glyphs (MDL2 Assets ships on 10 and 11); hover is instant.
            let glyph = |c| div().font_family("Segoe MDL2 Assets").text_size(px(10.)).text_color(c).child(mark);
            div()
                .id(id)
                .group(id)
                .relative()
                .w(px(46.))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .role(gpui_kit::Role::Button)
                .aria_label(label)
                .hover(move |s| s.bg(hover))
                .active(move |s| s.bg(press))
                .window_control_area(area)
                .child(div().group_hover(id, move |s| if close { s.opacity(0.) } else { s }).child(glyph(i.text2)))
                .when(close, |d| d.child(div().absolute().inset_0().flex().items_center().justify_center().opacity(0.).group_hover(id, |s| s.opacity(1.)).child(glyph(i.white))))
        };
        let search = div()
            .id("title-search")
            .w(px(360.))
            .h(px(26.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(radius::R8))
            .bg(i.wash1)
            .border_1()
            .border_color(i.edge)
            .hover(|s| s.border_color(ink().edge_strong))
            .role(gpui_kit::Role::Button)
            .aria_label("Search")
            .child(glyph("search", 14.).text_color(i.text3))
            .child(div().flex_1().ink(T::Body).text_color(i.text3).child("Search"))
            .child(key_hint("Ctrl K"))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_palette(window, cx)));
        div()
            .id("ink-title")
            .h(px(TITLE_H))
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .bg(i.window)
            // Back / forward through screens (mouse 4 / 5 too); outside the drag area so they click.
            .child(div().pl(px(6.)).flex().items_center().gap(px(2.)).children([(false, "nav-back", "chevron-left", "Back", back), (true, "nav-fwd", "chevron-right", "Forward", fwd)].map(|(forward, id, icon, label, can)| {
                div().when(!can, |d| d.opacity(0.4)).child(IconButton::new(id, icon).size(28.).on_surface(i.window).tooltip(label).on_click(cx.listener(move |this, _, w, cx| {
                    if let Some(c) = &this.classic {
                        c.update(cx, |a, cx| a.go_history(forward, w, cx));
                    }
                })))
            })))
            .child(div().id("drag-l").h_full().pl(px(8.)).pr(px(8.)).flex().items_center().window_control_area(WindowControlArea::Drag).child(div().font_family(ui::ink::FONT).text_size(px(12.)).line_height(px(16.)).font_weight(gpui_kit::FontWeight::MEDIUM).text_color(i.text2).child(net::APP_NAME)))
            .child(div().id("drag-m").flex_1().h_full().window_control_area(WindowControlArea::Drag))
            .child(search)
            .child(div().id("drag-r").flex_1().h_full().window_control_area(WindowControlArea::Drag))
            .when(slow, |d| d.child(div().mr(px(8.)).ink(T::Sm).text_color(i.warning).child("0.2× motion")))
            .when_some(update, |d, v| {
                d.child(div().mr(px(8.)).child(Button::new("update-pill", format!("Update to {v}")).primary().size(28.).on_surface(i.window).on_click(cx.listener(|this, _, _, cx| {
                    if let Some(c) = &this.classic {
                        c.update(cx, |a, cx| a.show_update(cx));
                    }
                }))))
            })
            .child(caption("min", "\u{E921}", "Minimize", WindowControlArea::Min, false))
            .child(caption("max", if maximized { "\u{E923}" } else { "\u{E922}" }, if maximized { "Restore" } else { "Maximize" }, WindowControlArea::Max, false))
            .child(caption("close", "\u{E8BB}", "Close", WindowControlArea::Close, true))
    }

    fn body(&self, _cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        #[cfg(feature = "demo")]
        if let (Place::Kitchen, Some(s)) = (self.place, &self.sink) {
            return s.clone().into_any_element();
        }
        if let Some(c) = &self.classic {
            return c.clone().into_any_element();
        }
        let i = ink();
        // Public builds before the shell phase: say so, with the way back.
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .child(div().ink(T::Display).text_color(i.text).child("The new taqueria is on its way"))
            .child(div().ink(T::Body).text_color(i.text2).child("Screens are being rebuilt. Use the classic look meanwhile."))
            .child(Button::new("to-classic", "Back to classic").primary().size(40.).on_click(|_, _, cx| crate::switch_interface(Interface::Classic, cx)))
            .into_any_element()
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A theme switch in flight blends every token this frame; classic's hosted screens follow.
        if ui::ink::theme::tick() {
            window.request_animation_frame();
            cx.notify();
        }
        let now = ink();
        if !std::sync::Arc::ptr_eq(&now, &self.synced) {
            self.synced = now.clone();
            cx.set_global(now.classic());
        }
        let i = ink();
        if self.palette.as_ref().is_some_and(|p| p.read(cx).is_closed()) {
            self.palette = None;
        }
        if self.dialog.as_ref().is_some_and(|d| d.read(cx).is_closed()) {
            self.dialog = None;
        }
        if self.menu.as_ref().is_some_and(|m| m.read(cx).is_closed()) {
            self.menu = None;
        }
        // Focus fell out of the tree (a popup holding it closed): give it back to the page, or no
        // key reaches a handler.
        if self.palette.is_none() && self.menu.is_none() && self.dialog.is_none() && window.focused(cx).is_none() {
            self.focus_page(window, cx);
        }
        div()
            .id("ink-root")
            .key_context("Ink")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(i.window)
            .font_family(ui::ink::FONT)
            .text_color(i.text)
            .on_action(cx.listener(|this, _: &TogglePalette, window, cx| this.toggle_palette(window, cx)))
            .on_action(cx.listener(|this, _: &GoHome, w, cx| this.go(Place::Home, w, cx)))
            .on_action(cx.listener(|this, _: &GoExplore, w, cx| this.go(Place::Explore, w, cx)))
            .on_action(cx.listener(|this, _: &GoReels, w, cx| this.go(Place::Reels, w, cx)))
            .on_action(cx.listener(|this, _: &GoMessages, w, cx| this.go(Place::Messages, w, cx)))
            .on_action(cx.listener(|this, _: &ToggleNotifications, _, cx| this.toggle_notifications(cx)))
            .on_action(|_: &ToggleMode, _, cx| set_theme(|s| s.mode = if s.mode == Mode::Dark { Mode::Light } else { Mode::Dark }, cx))
            .on_action(cx.listener(|this, _: &Dismiss, _, cx| {
                if let Some(p) = &this.palette {
                    p.update(cx, |p, cx| p.close(cx));
                } else if let Some(d) = &this.dialog {
                    d.update(cx, |d, cx| d.close(cx));
                } else {
                    cx.propagate();
                }
            }))
            // Clicking chrome (title bar, rail) mustn't strand the keyboard on a button: shortcuts
            // live on the page, so focus goes back there once the click lands.
            .child(div().on_mouse_up(gpui_kit::MouseButton::Left, cx.listener(|this, _, w, cx| this.chrome_clicked(w, cx))).child(self.title_bar(window, cx)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .child(div().h_full().on_mouse_up(gpui_kit::MouseButton::Left, cx.listener(|this, _, w, cx| this.chrome_clicked(w, cx))).child(self.rail(window, cx)))
                    .child(self.area(window, cx)),
            )
            .child(self.toasts.clone())
            .children(self.dialog.clone())
            .children(self.palette.clone())
            .children(self.menu.clone())
    }
}

impl Shell {
    /// Page card + detail column. The detail slides in over the page's edge while the page keeps
    /// its width; the page reflows once, when the slide ends. Too narrow for both: the detail takes
    /// the whole area, with a way back.
    fn area(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let i = ink();
        // Section switch: once the old page has left, show the new one and let it rise in.
        let mut moving = self.swap.tick() | self.detail_p.tick() | self.detail_c.tick();
        if let Some(to) = self.pending
            && self.swap.is_settled()
        {
            self.pending = None;
            self.apply(to, window, cx);
            self.swap.animate_to(1., ms(140), Ease::Out(3));
            moving = true;
        }
        // Classic can move on its own (a profile link, a notification): follow it, no animation.
        if self.pending.is_none()
            && let Some(c) = &self.classic
        {
            let p = Place::from_section(c.read(cx).section());
            #[cfg(feature = "demo")]
            let kitchen = self.place == Place::Kitchen;
            #[cfg(not(feature = "demo"))]
            let kitchen = false;
            if p != self.place && !kitchen {
                self.place = p;
            }
        }
        let area_w = ui::zoom::viewport(window).width - RAIL_W - 4.;
        // The side column: Notifications when you open it (posts open as a dialog over the page).
        let fits = self.detail_fit(window);
        let shown = self.detail.is_some();
        if shown != self.col_shown {
            // Fold choreography: space first, content after; closing, content first, then space.
            self.col_shown = shown;
            if shown {
                self.detail_p.animate_to(1., feel::PANEL.0, feel::PANEL.1);
                self.detail_c.animate_after(1., ms(120), ms(180), Ease::Out(3));
            } else {
                self.detail_c.animate_to(0., ms(90), Ease::In(2));
                self.detail_p.animate_after(0., ms(90), ms(240), Ease::PANEL);
            }
            moving = true;
        }
        if let Some(w) = fits {
            self.detail_w = w;
        }
        // Messages draws in the floating dock only while it's up (never twice in one frame).
        // Home only: leaving it puts the panel away.
        if self.place != Place::Home && (self.dock_open || self.dock_p.value() > 0.) {
            self.dock_open = false;
            self.dock_p.snap(0.);
        }
        moving |= self.dock_p.tick();
        let as_dock = self.place == Place::Home && (self.dock_open || self.dock_p.value() > 0.001);
        if let Some(c) = &self.classic {
            let m = c.read(cx).messages();
            if m.read(cx).dock != as_dock {
                let on_page = self.place == Place::Messages;
                m.update(cx, |m, cx| {
                    m.dock = as_dock;
                    m.set_visible(as_dock || on_page, cx);
                });
            }
        }
        motion::drive(window, moving);
        let takeover = self.detail.is_some() && fits.is_none();
        let p = self.detail_p.value();
        let s = self.swap.value();
        let reduced = motion::reduced_motion();
        let shift = if reduced { 0. } else if self.pending.is_some() { -8. * self.dir * (1. - s) } else { 8. * self.dir * (1. - s) };
        // One motion: the page narrows exactly as the column opens beside it (no overlap, no
        // snap at the end). Narrow windows: the column takes the whole area over the page.
        let dw = if takeover { area_w } else { self.detail_w };
        let main_w = if takeover { area_w } else { (area_w - (dw + columns::GAP) * p).max(0.) };
        ui::ink::theme::set_page_width(main_w);
        let card = |d: gpui_kit::Div| d.rounded(px(radius::R12)).bg(ink().page).border_1().border_color(ink().edge).overflow_hidden();
        // Messages lays out its own columns (inbox on the window, chat and details on cards).
        let bare = self.place == Place::Messages;
        let frame = div().absolute().left_0().top_0().bottom(px(4.)).w(px(main_w));
        let page = if bare { frame } else { card(frame) }.child(div().size_full().relative().top(px(shift)).opacity(s).child(self.body(cx)));
        let left = if takeover { area_w * (1. - p) } else { main_w + columns::GAP };
        let c = self.detail_c.value();
        let detail = (p > 0.001).then(|| {
            // Laid out at its full width and clipped while the space opens: nothing inside squeezes.
            let frame = card(div().absolute().top_0().bottom(px(4.)).left(px(left)).w(px(dw)));
            frame
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(48.))
                        .px(px(12.))
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(8.))
                        .border_b_1()
                        .border_color(i.edge)
                        .opacity(c)
                        .when(takeover, |d| d.child(IconButton::new("detail-back", "chevron-left").size(28.).tooltip("Back").on_click(cx.listener(|this, _, _, cx| this.toggle_notifications(cx)))))
                        .child(div().flex_1().ink(T::Lg).text_color(i.text).child("Notifications"))
                        .when(!takeover, |d| d.child(IconButton::new("detail-close", "x").size(28.).tooltip("Close").shortcut("Ctrl 5").on_click(cx.listener(|this, _, _, cx| this.toggle_notifications(cx))))),
                )
                .child(div().flex_1().min_h_0().relative().top(px(if reduced { 0. } else { 6. * (1. - c) })).opacity(c).child(notifications::view(window, cx)))
        });
        let dock = self.dock(area_w, main_w, window, cx);
        div().relative().flex_1().h_full().mr(px(4.)).overflow_hidden().child(page).children(detail).children(dock).into_any_element()
    }
}

/// Settings > Appearance on one card (the kitchen sink shows it too).
#[cfg(feature = "demo")]
pub(crate) fn appearance(window: &mut Window, cx: &mut App) -> AnyElement {
    div().w(px(640.)).child(settings::card(appearance_rows(window, cx))).into_any_element()
}

/// Which interface, and the theme's four inputs.
pub(crate) fn appearance_rows(window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
    use ui::ink::theme::{Accent, Base};
    let i = ink();
    let spec = ui::ink::theme::spec();
    let row = |label: &'static str, hint: &'static str, control: AnyElement| settings::row(label, hint, control);
    let accents = div()
        .flex()
        .gap(px(8.))
        .children(Accent::ALL.map(|a| {
            let on = spec.accent == a;
            let el = div()
                .id(SharedString::from(format!("accent-{}", a.key())))
                .size(px(28.))
                .p(px(3.))
                .rounded(px(radius::FULL))
                .border_2()
                .border_color(if on { i.text } else { gpui_kit::transparent_black() })
                .hover(|s| s.border_color(ink().edge_strong))
                .role(gpui_kit::Role::Button)
                .aria_label(a.label())
                .child(div().size_full().rounded(px(radius::FULL)).bg(a.swatch()))
                .on_click(move |_, _, cx| set_theme(|s| s.accent = a, cx));
            ui::ink::tooltip(el, Some(a.label().into()), None)
        }))
        .into_any_element();
    vec![
        row(
            "Interface",
            "The classic look stays available; switch back any time",
            ui::ink::segmented("set-interface", &["New", "Classic"], 0, |ix, _, cx| {
                if ix == 1 {
                    crate::switch_interface(Interface::Classic, cx);
                }
            }, window, cx),
        ),
        row("Mode", "Light or dark.", ui::ink::segmented("set-mode", &["Dark", "Light"], (spec.mode == Mode::Light) as usize, |ix, _, cx| set_theme(|s| s.mode = if ix == 0 { Mode::Dark } else { Mode::Light }, cx), window, cx)),
        row("Theme", "Every colour is generated from these.", ui::ink::segmented("set-base", &Base::ALL.map(|b| b.label()), Base::ALL.iter().position(|b| *b == spec.base).unwrap_or(0), |ix, _, cx| set_theme(|s| s.base = Base::ALL[ix], cx), window, cx)),
        row("Contrast", "How far text and edges stand apart.", ui::ink::segmented("set-contrast", &["Soft", "Normal", "High"], if spec.contrast < 0.3 { 0 } else if spec.contrast < 0.8 { 1 } else { 2 }, |ix, _, cx| set_theme(|s| s.contrast = [0.15, 0.5, 1.0][ix], cx), window, cx)),
        row("Accent", "Marks what matters: unread, selection, likes.", accents),
    ]
}

/// The new shell's window and view, for opening its overlays from anywhere.
struct ShellHandle(gpui_kit::WeakEntity<Shell>, gpui_kit::AnyWindowHandle);
impl gpui_kit::Global for ShellHandle {}

/// A right-click menu at `pos` from classic's items (classic's screens call `context_menu`):
/// same actions, the new menu's look and motion. It opens away from the window's edges.
pub(crate) fn open_menu(cx: &mut App, pos: gpui_kit::Point<gpui_kit::Pixels>, items: Vec<crate::classic::ctxmenu::Item>) {
    let Some((shell, window)) = cx.try_global::<ShellHandle>().map(|h| (h.0.clone(), h.1)) else { return };
    let entries: Vec<Entry> = items
        .into_iter()
        .map(|it| {
            if it.header {
                return Entry::Header(it.label);
            }
            let run = std::cell::RefCell::new(Some(it.run));
            let e = Entry::item(it.label, move |_, cx| {
                if let Some(f) = run.borrow_mut().take() {
                    f(cx);
                }
            });
            let e = if it.checked { e.icon("check") } else { e };
            if it.danger { e.danger() } else { e }
        })
        .collect();
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, cx| {
            let v = window.viewport_size();
            let right = pos.x.as_f32() > v.width.as_f32() - ui::px(260.).as_f32();
            let low = pos.y.as_f32() > v.height.as_f32() * 0.62;
            let corner = match (right, low) {
                (false, false) => Anchor::TopLeft,
                (true, false) => Anchor::TopRight,
                (false, true) => Anchor::BottomLeft,
                (true, true) => Anchor::BottomRight,
            };
            let _ = shell.update(cx, |s, cx| {
                s.menu = Some(cx.new(|cx| Menu::new(entries, pos, corner, window, cx)));
                cx.notify();
            });
        });
    });
}
