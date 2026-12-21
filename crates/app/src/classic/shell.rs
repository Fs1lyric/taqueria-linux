//! Window chrome: custom title bar, Instagram-style nav, side panels, screen switching, overlays.

use ui::px;
use gpui_kit::{
    AnyElement, AppContext as _, BoxShadow, Context, DebugFrameOverlayMode, Entity, FocusHandle, FontWeight,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, Transformation, Window, WindowControlArea, actions, div, prelude::FluentBuilder, size,
};
use motion::{Animated, Spring};
use ui::{IconButton, Pressable, Theme, Type, TypeExt, icon, radius, theme};

use crate::classic::{
    feed::FeedView,
    messages::MessagesView,
    overlays::{Palette, PaletteEvent, StoryViewer, Toasts},
    panels::{PANEL_W, SearchEvent, SearchPanel},
    widgets::user_avatar,
};

actions!(lumen, [TogglePalette, ToggleSlowMotion, ToggleFrameOverlay, ToggleTheme, Dismiss, OpenSearch, OpenNotifications, ShowShortcuts, ZoomIn, ZoomOut, ZoomReset, RefreshFeed]);
// Keyboard navigation (bound only while no text input has focus): J/K, arrows, L, S, C/Enter, M, Space.
actions!(lumen, [NavNext, NavPrev, NavUp, NavDown, NavLeft, NavRight, NavLike, NavSave, NavOpen, NavMute, NavPlay]);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NavKey {
    Next,
    Prev,
    Up,
    Down,
    Left,
    Right,
    Like,
    Save,
    Open,
    Mute,
    Play,
}

/// Window chrome sizes other views lay out around.
pub const TITLE_H: f32 = 40.;
/// Offline / logged-out bar height.
const BANNER_H: f32 = 36.;
pub const SIDEBAR_W: f32 = 72.;
const SIDEBAR_WIDE: f32 = 244.;
/// Below this the Messages pill collapses to a round button.
const PILL_MIN_W: f32 = 1100.;
const NAV_ITEM: f32 = 48.;

/// Width the screens have to lay out in: the window beside classic's rail, or the new shell's page
/// card while it hosts them.
pub fn content_w(window: &Window) -> f32 {
    if ui::ink::theme::hosting() { ui::ink::theme::page_width() } else { ui::zoom::viewport(window).width - SIDEBAR_W }
}

/// Width of the nav slot beside the content: always the 72 px rail; hovering expands it over the content.
pub fn sidebar_w(_window: &Window) -> f32 {
    SIDEBAR_W
}

/// Where you are, for mouse back / forward.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Place {
    section: Section,
    profile_user: u64,
}

const HISTORY_MAX: usize = 50;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Home,
    Messages,
    Profile,
    Settings,
    Reels,
    Explore,
    /// A hashtag's or place's posts (`App::collection`).
    Collection,
    /// "Suggested" people, like instagram.com/explore/people.
    Suggested,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Search,
    Notifications,
}

#[derive(Clone, Copy)]
enum Nav {
    Go(Section),
    Panel(Panel),
    More,
}

/// (target, icon, active icon, label). An empty icon is the profile avatar.
type NavItem = (Nav, &'static str, &'static str, &'static str);
const NAV: [NavItem; 7] = [
    (Nav::Go(Section::Home), "house", "house-fill", "Home"),
    (Nav::Go(Section::Explore), "grid-3x3", "grid-3x3-fill", "Explore"),
    (Nav::Go(Section::Reels), "clapperboard", "clapperboard-fill", "Reels"),
    (Nav::Go(Section::Messages), "send", "send-fill", "Messages"),
    (Nav::Panel(Panel::Search), "search", "search-bold", "Search"),
    (Nav::Panel(Panel::Notifications), "heart", "heart-fill", "Notifications"),
    (Nav::Go(Section::Profile), "", "", "Profile"),
];
const MORE: NavItem = (Nav::More, "menu", "menu-bold", "More");

/// Red count pill (Messages nav item and pill).
fn count_badge(n: u32, t: &Theme) -> gpui_kit::Div {
    div()
        .absolute()
        .top(px(-6.))
        .right(px(-8.))
        .h(px(18.))
        .min_w(px(18.))
        .px(px(5.))
        .rounded(radius::FULL)
        .bg(t.badge)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(11.))
        .font_weight(FontWeight::BOLD)
        .text_color(t.on_accent)
        .child(n.to_string())
}

/// App-wide navigation for views that don't own the shell: profile links, highlights → stories.
pub struct Navigator {
    app: gpui_kit::WeakEntity<AppView>,
    window: gpui_kit::AnyWindowHandle,
}
impl gpui_kit::Global for Navigator {}

/// Open `user`'s profile (0 = you) from anywhere; closes any open panel or story.
pub fn open_profile(cx: &mut gpui_kit::App, user: u64) {
    let Some((app, window)) = cx.try_global::<Navigator>().map(|n| (n.app.clone(), n.window)) else { return };
    // Deferred: called from a click inside this window, which can't be re-entered until the handler returns.
    cx.defer(move |cx| { let _ = window.update(cx, |_, window, cx| {
        let _ = app.update(cx, |a, cx| a.show_profile(user, window, cx));
    }); });
}

/// Go where a jump list task points (1-based `net::taskbar::JUMPS`): Home, Messages,
/// Notifications, or a new message; 5 is Settings.
pub fn jump(cx: &mut gpui_kit::App, target: usize) {
    let Some((app, window)) = cx.try_global::<Navigator>().map(|n| (n.app.clone(), n.window)) else { return };
    cx.defer(move |cx| { let _ = window.update(cx, |_, window, cx| {
        let _ = app.update(cx, |a, cx| match target {
            1 => a.select(Section::Home, cx),
            2 => a.select(Section::Messages, cx),
            3 => a.set_panel(Some(Panel::Notifications), window, cx),
            4 => {
                a.select(Section::Messages, cx);
                a.messages.update(cx, |m, cx| m.open_new_message(window, cx));
            }
            // Not a jump list task: the profile's gear.
            5 => a.select(Section::Settings, cx),
            _ => {}
        });
    }); });
}

/// Open `@name`'s profile from a mention: a known user at once, else Instagram's search for the exact name.
pub fn open_username(cx: &mut gpui_kit::App, name: &str) {
    let name = name.to_lowercase();
    if let Some(id) = cx.global::<crate::classic::data::Users>().0.iter().find(|u| u.username.to_lowercase() == name).map(|u| u.id) {
        return open_profile(cx, id);
    }
    let data = cx.global::<crate::classic::data::Data>().0.clone();
    cx.spawn(async move |cx| {
        let n = name.clone();
        let hits = cx.background_spawn(async move { data.search_users(&n) }).await;
        let _ = cx.update(|cx| {
            crate::classic::data::refresh_users(cx);
            match hits.into_iter().find(|&id| crate::classic::data::user(cx, id).username.eq_ignore_ascii_case(&name)) {
                Some(id) => open_profile(cx, id),
                None => toast(cx, "Couldn't find that account", format!("@{name}"), 3),
            }
        });
    })
    .detach();
}

/// The full "Suggested" people page (the home rail's "See all").
pub fn open_suggested(cx: &mut gpui_kit::App) {
    let Some((app, window)) = cx.try_global::<Navigator>().map(|n| (n.app.clone(), n.window)) else { return };
    cx.defer(move |cx| { let _ = window.update(cx, |_, window, cx| {
        let _ = app.update(cx, |a, cx| a.show_suggested(window, cx));
    }); });
}

/// Open a hashtag's or place's posts from anywhere (search results).
pub fn open_collection(cx: &mut gpui_kit::App, key: crate::classic::data::CollectionKey) {
    let Some((app, window)) = cx.try_global::<Navigator>().map(|n| (n.app.clone(), n.window)) else { return };
    cx.defer(move |cx| { let _ = window.update(cx, |_, window, cx| {
        let _ = app.update(cx, |a, cx| a.show_collection(key, window, cx));
    }); });
}

/// Open a conversation by thread id from anywhere (profile "Message" button).
pub fn open_thread(cx: &mut gpui_kit::App, thread: u64) {
    let Some((app, window)) = cx.try_global::<Navigator>().map(|n| (n.app.clone(), n.window)) else { return };
    // Deferred: called from a click inside this window, which can't be re-entered until the handler returns.
    cx.defer(move |cx| { let _ = window.update(cx, |_, window, cx| {
        let _ = app.update(cx, |a, cx| {
            a.set_panel(None, window, cx);
            a.open_thread(thread, window, cx);
        });
    }); });
}

/// Restore and focus Lumen's window (from a Windows notification click), out of the tray too.
pub fn bring_to_front(cx: &mut gpui_kit::App) {
    net::tray::show_main_window();
    let Some(window) = cx.try_global::<Navigator>().map(|n| n.window) else { return };
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, _| window.activate_window());
    });
}

/// Show a toast from anywhere. `kind`: 0 success, 1 saved, 2 info, 3 error.
pub fn toast(cx: &mut gpui_kit::App, title: impl Into<SharedString>, body: impl Into<SharedString>, kind: usize) {
    let Some(app) = cx.try_global::<Navigator>().map(|n| n.app.clone()) else { return };
    let (title, body) = (title.into(), body.into());
    cx.defer(move |cx| {
        let _ = app.update(cx, |a, cx| a.toasts.update(cx, |t, cx| t.push(title, body, kind, cx)));
    });
}

/// Move the disk cache: a folder picker (`pick`), else back to the default; the move runs in the
/// background and ends with a toast.
pub fn move_cache(pick: bool, cx: &mut gpui_kit::App) {
    let picked = pick.then(|| cx.prompt_for_paths(gpui_kit::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Keep the cache here".into()) }));
    cx.spawn(async move |cx| {
        let dir = match picked {
            Some(p) => {
                let Ok(Ok(Some(mut paths))) = p.await else { return };
                let Some(dir) = paths.pop() else { return };
                Some(dir)
            }
            None => None,
        };
        let r = cx.background_executor().spawn(async move { crate::classic::settings::move_cache(dir) }).await;
        cx.update(|cx| {
            match r {
                Ok(p) => toast(cx, "Cache moved", p.display().to_string(), 1),
                Err(e) => toast(cx, "Couldn't move the cache", e, 3),
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

/// A toast that runs `f` when clicked (a new message opens its chat).
/// `face`: whose profile picture the toast shows (a new message's sender).
pub fn toast_open(cx: &mut gpui_kit::App, title: impl Into<SharedString>, body: impl Into<SharedString>, kind: usize, face: Option<u64>, f: impl Fn(&mut gpui_kit::App) + 'static) {
    let Some(app) = cx.try_global::<Navigator>().map(|n| n.app.clone()) else { return };
    let (title, body) = (title.into(), body.into());
    let f: std::rc::Rc<dyn Fn(&mut gpui_kit::App)> = std::rc::Rc::new(f);
    cx.defer(move |cx| {
        let _ = app.update(cx, |a, cx| a.toasts.update(cx, |t, cx| t.push_open(title, body, kind, face, f, cx)));
    });
}

/// Pop a right-click menu open at `pos` from anywhere (see `ctxmenu`).
pub fn context_menu(cx: &mut gpui_kit::App, pos: gpui_kit::Point<gpui_kit::Pixels>, items: Vec<crate::classic::ctxmenu::Item>) {
    cx.stop_propagation();
    // Hosted by the new interface: its menu (unfurls from the corner, blinks the pick).
    if ui::ink::theme::hosting() {
        return crate::ink::open_menu(cx, pos, items);
    }
    let Some((app, window)) = cx.try_global::<Navigator>().map(|n| (n.app.clone(), n.window)) else { return };
    // Deferred: the opening click's own outside-click close must run first.
    cx.defer(move |cx| { let _ = window.update(cx, |_, window, cx| {
        let _ = app.update(cx, |a, cx| a.ctx_menu.update(cx, |m, cx| m.show(pos, items, window, cx)));
    }); });
}

/// Open a post on its own (comments dialog) from anywhere.
pub fn open_post(cx: &mut gpui_kit::App, post: mock::Post) {
    open_post_in(cx, std::sync::Arc::new(vec![post]), 0);
}

/// Open `list[index]`; Left / Right in the dialog walk the rest of `list` (a grid, the feed).
pub fn open_post_in(cx: &mut gpui_kit::App, list: std::sync::Arc<Vec<mock::Post>>, index: usize) {
    let Some(post) = list.get(index).cloned() else { return };
    let Some((app, window)) = cx.try_global::<Navigator>().map(|n| (n.app.clone(), n.window)) else { return };
    // Deferred: called from a click inside this window, which can't be re-entered until the handler returns.
    cx.defer(move |cx| { let _ = window.update(cx, |_, window, cx| {
        let _ = app.update(cx, |a, cx| {
            a.post_view = Some(cx.new(|cx| {
                let mut v = crate::classic::post_view::PostView::new(post, window, cx);
                v.set_list(list, index);
                v
            }));
            cx.notify();
        });
    }); });
}

/// Open the story viewer from anywhere (highlights, profile rings).
/// A full-window overlay (story or media viewer) finished closing: the shell drops it on its
/// next render, so notify it (deferred: we're called from inside that overlay's render).
pub fn overlay_done(cx: &mut gpui_kit::App) {
    let Some(app) = cx.try_global::<Navigator>().map(|n| n.app.clone()) else { return };
    cx.defer(move |cx| {
        let _ = app.update(cx, |_, cx| cx.notify());
    });
}

/// The "Switch accounts" dialog.
pub fn open_accounts(cx: &mut gpui_kit::App) {
    let Some(app) = cx.try_global::<Navigator>().map(|n| n.app.clone()) else { return };
    cx.defer(move |cx| {
        let _ = app.update(cx, |a, cx| {
            a.accounts_open = true;
            cx.notify();
        });
    });
}

/// The "Edit profile" dialog.
pub fn open_edit_profile(cx: &mut gpui_kit::App) {
    let Some((app, window)) = cx.try_global::<Navigator>().map(|n| (n.app.clone(), n.window)) else { return };
    cx.defer(move |cx| { let _ = window.update(cx, |_, window, cx| {
        let _ = app.update(cx, |a, cx| {
            a.edit_profile = Some(cx.new(|cx| crate::classic::edit_profile::EditProfile::new(window, cx)));
            cx.notify();
        });
    }); });
}

/// Your stories archive; `pick` opens it straight in "New highlight".
pub fn open_archive(cx: &mut gpui_kit::App, pick: bool) {
    let Some((app, window)) = cx.try_global::<Navigator>().map(|n| (n.app.clone(), n.window)) else { return };
    cx.defer(move |cx| { let _ = window.update(cx, |_, window, cx| {
        let _ = app.update(cx, |a, cx| {
            a.archive = Some(cx.new(|cx| crate::classic::archive::Archive::new(pick, window, cx)));
            cx.notify();
        });
    }); });
}

/// Open a photo or video full size, story-style.
pub fn open_media(cx: &mut gpui_kit::App, open: crate::classic::media_view::MediaOpen) {
    let Some((app, window)) = cx.try_global::<Navigator>().map(|n| (n.app.clone(), n.window)) else { return };
    cx.defer(move |cx| { let _ = window.update(cx, |_, window, cx| {
        let _ = app.update(cx, |a, cx| {
            a.media_view = Some(cx.new(|cx| crate::classic::media_view::MediaViewer::new(open, window, cx)));
            cx.notify();
        });
    }); });
}

pub fn open_story(cx: &mut gpui_kit::App, ev: crate::classic::feed::OpenStory) {
    let Some((app, window)) = cx.try_global::<Navigator>().map(|n| (n.app.clone(), n.window)) else { return };
    // Deferred: called from a click inside this window, which can't be re-entered until the handler returns.
    cx.defer(move |cx| { let _ = window.update(cx, |_, window, cx| {
        let _ = app.update(cx, |a, cx| {
            a.story = Some(cx.new(|cx| StoryViewer::new(ev, window, cx)));
            cx.notify();
        });
    }); });
}

pub struct AppView {
    section: Section,
    /// Whose profile `Section::Profile` shows (0 = you).
    profile_user: u64,
    /// What `Section::Collection` shows; posts `None` while loading.
    collection: Option<(crate::classic::data::CollectionKey, Option<Vec<mock::Post>>)>,
    /// Your comments page: (comment, "17h") per post in `collection`.
    my_comments: Vec<(String, String)>,
    /// A post opened on its own (comments dialog), drawn over everything but the palette.
    post_view: Option<Entity<crate::classic::post_view::PostView>>,
    /// Appearance progress of the current screen (0 → 1) for the switch crossfade.
    appear: Animated<f32>,
    panel: Option<Panel>,
    /// Last opened panel, still drawn while it slides out.
    panel_shown: Panel,
    panel_p: Animated<f32>,
    /// Nav hover-expand progress (0 = 72 px icons, 1 = wide with labels).
    expand: Animated<f32>,
    nav_hover: bool,
    more_open: bool,
    more_p: Animated<f32>,
    search: Entity<SearchPanel>,
    messages: Entity<MessagesView>,
    feed: Entity<FeedView>,
    reels: Entity<crate::classic::reels::ReelsView>,
    explore: Entity<crate::classic::reels::ExploreView>,
    palette: Option<Entity<Palette>>,
    /// The palette is open (false while it animates out).
    palette_open: bool,
    story: Option<Entity<StoryViewer>>,
    /// Full-size photo / video viewer.
    media_view: Option<Entity<crate::classic::media_view::MediaViewer>>,
    edit_profile: Option<Entity<crate::classic::edit_profile::EditProfile>>,
    archive: Option<Entity<crate::classic::archive::Archive>>,
    /// "Switch accounts" dialog.
    accounts_open: bool,
    /// Mouse back / forward stacks; `navigating` while a history move replays a place.
    back: Vec<Place>,
    fwd: Vec<Place>,
    navigating: bool,
    /// First-run walkthrough step on screen (`None`: done).
    pub(crate) onboard: Option<u8>,
    /// Likes / follows / comments: polled in the background, Windows notifications when away.
    _activity: Option<gpui_kit::Task<()>>,
    _activity_clicks: Option<gpui_kit::Task<()>>,
    /// Network / session state as the last requests saw it, polled once a second.
    health: net::health::Health,
    /// Last non-online state: the banner keeps its words while it slides away.
    banner_kind: net::health::Health,
    /// Offline / logged-out banner height 0 → 1.
    banner: Animated<f32>,
    _health: Option<gpui_kit::Task<()>>,
    /// Why the open collection came back empty.
    collection_err: Option<String>,
    /// A downloaded, verified update: its version, installer and what changed. Shown as a title-bar pill.
    pub(crate) update_ready: Option<(String, std::path::PathBuf, Vec<String>)>,
    /// The "update ready" popup is up; Later hides it and leaves the title-bar pill.
    pub(crate) update_prompt: bool,
    /// Settings is waiting for the push-to-talk key.
    pub(crate) ptt_capture: bool,
    _update: Option<gpui_kit::Task<()>>,
    /// The Suggested page's people; `None` while loading.
    suggested: Option<Vec<crate::classic::data::Suggestion>>,
    pub(crate) toasts: Entity<Toasts>,
    ctx_menu: Entity<crate::classic::ctxmenu::CtxMenu>,
    focus: FocusHandle,
    /// Topmost overlay last frame, and what had keyboard focus before any opened (restored on close).
    layer: Option<&'static str>,
    opener: Option<FocusHandle>,
    slow_motion: bool,
    /// The Notifications panel was opened this run (its dot clears).
    notif_seen: bool,
    /// Collapsed-nav tooltip: hovered item, item whose tooltip shows, its fade, and the 500 ms delay.
    tip_hover: Option<usize>,
    tip_shown: Option<usize>,
    tip_p: Animated<f32>,
    _tip_task: Option<gpui_kit::Task<()>>,
    /// Keyboard shortcuts dialog (Shift+? / F1).
    shortcuts: bool,
    shortcuts_p: Animated<f32>,
    /// Inside the new interface's shell (phase 2): its title bar, rail and Ctrl K replace ours.
    embedded: bool,
}

impl AppView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Windows resets the frame to the system's light/dark when that changes; put the app's back.
        cx.observe_window_appearance(window, |_, _, cx| sync_frame(cx)).detach();
        window.defer(cx, |_, cx| sync_frame(cx));
        let messages = cx.new(|cx| MessagesView::new(window, cx));
        let feed = cx.new(|cx| FeedView::new(window, cx));
        let toasts = cx.new(|_| Toasts::default());
        let ctx_menu = cx.new(crate::classic::ctxmenu::CtxMenu::new);
        let search = cx.new(|cx| SearchPanel::new(window, cx));
        cx.subscribe_in(&feed, window, |this, _, ev: &crate::classic::feed::OpenStory, window, cx| {
            this.story = Some(cx.new(|cx| StoryViewer::new(ev.clone(), window, cx)));
            cx.notify();
        })
        .detach();
        cx.subscribe_in(&search, window, |this, _, ev: &SearchEvent, window, cx| {
            this.set_panel(None, window, cx);
            match ev {
                SearchEvent::OpenProfile(user) => this.show_profile(*user, window, cx),
                SearchEvent::Close => {}
            }
        })
        .detach();
        // Windows' "Animation effects" is read once at init; re-read whenever the window regains focus.
        cx.observe_window_activation(window, |this, window, cx| {
            let active = window.is_window_active();
            if active {
                gpui_kit::base::apply_system_reduce_motion(cx);
                motion::set_reduced_motion(cx.reduce_motion());
            }
            // Live DMs: full-speed polling while focused; otherwise new messages go to Windows notifications.
            this.messages.update(cx, |m, _| m.set_focused(active));
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let app = cx.entity().downgrade();
        cx.set_global(Navigator { app, window: window.window_handle() });
        // Shared code (data, calls, media, tray) reaches this interface through `nav`.
        crate::nav::register(cx, |req, cx| match req {
            crate::nav::Req::Toast { title, body, kind, action } => {
                let Some(app) = cx.try_global::<Navigator>().map(|n| n.app.clone()) else { return };
                cx.defer(move |cx| {
                    let _ = app.update(cx, |a, cx| a.toasts.update(cx, |t, cx| t.push_with(title, body, kind, action, cx)));
                });
            }
            crate::nav::Req::OpenThread(id) => open_thread(cx, id),
            crate::nav::Req::Front => bring_to_front(cx),
            crate::nav::Req::ReloadProfile => crate::classic::profile::reload(cx),
            crate::nav::Req::Jump(target) => jump(cx, target),
        });
        // Started from the jump list: go there once this view exists (`jump` defers).
        match net::taskbar::go_arg() {
            0 => {}
            go => jump(cx, go),
        }
        Self {
            section: Section::Home,
            media_view: None,
            edit_profile: None,
            archive: None,
            accounts_open: false,
            onboard: crate::classic::settings::onboard_step(),
            back: Vec::new(),
            fwd: Vec::new(),
            navigating: false,
            _activity: None,
            _activity_clicks: None,
            health: net::health::Health::Online,
            banner_kind: net::health::Health::Offline,
            banner: Animated::fade(0.0, Spring::SMOOTH),
            _health: None,
            collection_err: None,
            suggested: None,
            update_ready: None,
            update_prompt: false,
            ptt_capture: false,
            _update: None,
            profile_user: 0,
            collection: None,
            my_comments: Vec::new(),
            post_view: None,
            appear: Animated::fade(1.0, Spring::QUICK),
            panel: None,
            panel_shown: Panel::Search,
            panel_p: Animated::new(0.0, Spring::SNAPPY),
            expand: Animated::new(0.0, Spring::SNAPPY),
            nav_hover: false,
            more_open: false,
            more_p: Animated::fade(0.0, Spring::SNAPPY),
            search,
            messages,
            feed,
            reels: cx.new(crate::classic::reels::ReelsView::new),
            explore: cx.new(|_| crate::classic::reels::ExploreView::new()),
            palette: None,
            palette_open: false,
            story: None,
            toasts,
            ctx_menu,
            focus,
            layer: None,
            opener: None,
            slow_motion: false,
            notif_seen: false,
            tip_hover: None,
            tip_shown: None,
            tip_p: Animated::fade(0.0, Spring::SNAPPY),
            _tip_task: None,
            shortcuts: false,
            shortcuts_p: Animated::fade(0.0, Spring::SNAPPY),
            embedded: false,
        }
    }

    /// Classic's screens without its chrome, for the new shell to host until each is rebuilt.
    pub fn embedded(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self { embedded: true, ..Self::new(window, cx) }
    }

    pub fn section(&self) -> Section {
        self.section
    }


    /// Messages, for the new shell's chat dock.
    pub fn messages(&self) -> Entity<MessagesView> {
        self.messages.clone()
    }

    /// Chats with unread messages (the new shell's rail badge).
    pub fn unread_threads(&self, cx: &gpui_kit::App) -> u32 {
        self.messages.read(cx).unread_threads()
    }

    /// (can go back, can go forward) through screens.
    pub fn can_go(&self) -> (bool, bool) {
        (!self.back.is_empty(), !self.fwd.is_empty())
    }

    pub fn go_history(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.history(forward, window, cx);
    }

    /// The downloaded update's version, when one is ready to install.
    pub fn update_version(&self) -> Option<String> {
        self.update_ready.as_ref().map(|u| u.0.clone())
    }

    /// Show the "update ready" popup again (what changed, Restart or Later).
    pub fn show_update(&mut self, cx: &mut Context<Self>) {
        self.update_prompt = true;
        cx.notify();
    }

    /// F11 debug slow motion is on.
    pub fn slow_motion(&self) -> bool {
        self.slow_motion
    }

    pub fn replay_onboarding(&mut self, cx: &mut Context<Self>) {
        crate::classic::settings::set_onboard_step(Some(0));
        self.onboard = Some(0);
        cx.notify();
    }


    /// The root's focus: keys reach every page handler from here.
    pub fn page_focus(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// Focus is on nothing on screen (what had it was drawn away), so no key reaches a handler.
    pub fn focus_lost(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        !self.focus.contains_focused(window, cx)
    }

    pub fn select(&mut self, section: Section, cx: &mut Context<Self>) {
        if section == self.section {
            return;
        }
        let before = self.place();
        self.section = section;
        self.record(before);
        // Leaving a page stops what it was playing.
        crate::classic::media::stop(cx);
        self.messages.update(cx, |m, cx| m.set_visible(section == Section::Messages, cx));
        self.appear.snap(0.6);
        self.appear.animate_to(1.0);
        cx.notify();
    }

    pub fn show_collection(&mut self, key: crate::classic::data::CollectionKey, window: &mut Window, cx: &mut Context<Self>) {
        self.set_panel(None, window, cx);
        self.collection = Some((key.clone(), None));
        self.appear.snap(0.6);
        self.appear.animate_to(1.0);
        self.select(Section::Collection, cx);
        self.load_collection(key, cx);
    }

    fn load_collection(&mut self, key: crate::classic::data::CollectionKey, cx: &mut Context<Self>) {
        self.collection_err = None;
        let data = cx.global::<crate::classic::data::Data>().0.clone();
        cx.spawn(async move |this, cx| {
            let k = key.clone();
            // Comments carry their text; every other page is just posts.
            let ((posts, texts), err) = cx
                .background_spawn(async move {
                    net::health::track(|| match k {
                        crate::classic::data::CollectionKey::Commented => data.my_comments().into_iter().map(|(p, text, ago)| (p, (text, ago))).unzip(),
                        _ => (data.collection(&k), Vec::new()),
                    })
                })
                .await;
            this.update(cx, |a, cx| {
                crate::classic::data::refresh_users(cx);
                if let Some((shown, slot)) = a.collection.as_mut().filter(|(shown, _)| *shown == key) {
                    let _ = shown;
                    a.collection_err = err.filter(|_| posts.is_empty());
                    *slot = Some(posts);
                    a.my_comments = texts;
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub fn show_suggested(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_panel(None, window, cx);
        self.select(Section::Suggested, cx);
        if self.suggested.as_ref().is_some_and(|s| !s.is_empty()) {
            return;
        }
        self.suggested = None;
        let data = cx.global::<crate::classic::data::Data>().0.clone();
        cx.spawn(async move |this, cx| {
            let people = cx.background_spawn(async move { data.suggested(30) }).await;
            this.update(cx, |v, cx| {
                crate::classic::data::refresh_users(cx);
                v.suggested = Some(people);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Like instagram.com/explore/people: avatar, username, name, who you know that follows them, Follow.
    fn suggested_screen(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx).clone();
        const W: f32 = 600.;
        let body = match &self.suggested {
            None => div().h(px(200.)).into_any_element(),
            Some(p) if p.is_empty() => ui::empty_state("user", "No suggestions right now", "Check back in a bit.", None, cx),
            Some(people) => {
                let mut col = div().w(px(W)).flex().flex_col();
                for (i, s) in people.iter().enumerate() {
                    let u = crate::classic::data::user(cx, s.user).clone();
                    let p = crate::classic::widgets::spring_to(gpui_kit::ElementId::NamedInteger("sugg-in".into(), i as u64), 0., 1., motion::Spring::SNAPPY, true, window, cx);
                    col = col.child(
                        div()
                            .relative()
                            .top(px((1. - p) * 8.))
                            .opacity(p.clamp(0., 1.))
                            .py(px(8.))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.))
                            .child(crate::classic::widgets::profile_link(gpui_kit::ElementId::NamedInteger("sugg-av".into(), u.id), u.id, user_avatar(&u, 48., window, cx)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(crate::classic::widgets::profile_link(gpui_kit::ElementId::NamedInteger("sugg-name".into(), u.id), u.id, div().type_style(Type::BodyStrong).text_color(t.text).truncate().child(u.username.clone())))
                                    .when(!u.name.is_empty(), |d| d.child(div().type_style(Type::Body).text_color(t.text_secondary).truncate().child(u.name.clone())))
                                    .child(div().type_style(Type::Caption).text_color(t.text_secondary).truncate().child(if s.context.is_empty() { "Suggested for you".to_owned() } else { s.context.clone() })),
                            )
                            .child(crate::classic::widgets::follow_toggle(gpui_kit::ElementId::NamedInteger("sugg-follow".into(), u.id), u.id, false, false, true, cx)),
                    );
                }
                col.into_any_element()
            }
        };
        div()
            .id("suggested")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .child(div().w(px(W)).pt(px(36.)).pb(px(16.)).type_style(Type::Headline).text_color(t.text).child("Suggested"))
            .child(body)
            .child(div().h(px(48.)))
            .into_any_element()
    }

    fn collection_screen(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx).clone();
        let Some((key, posts)) = self.collection.clone() else { return div().into_any_element() };
        let (cols, tile_w, tile_h, grid_w) = crate::classic::profile::grid_dims(content_w(window) - 40., 3, 935.);
        let body = match &posts {
            None => crate::classic::widgets::slow_skeleton("collection-skel", window, cx, |cx| crate::classic::profile::grid_skeleton(cols, tile_w, tile_h, cx)),
            Some(p) if p.is_empty() => match self.collection_err.clone() {
                Some(why) => {
                    let key = key.clone();
                    ui::error_state(
                    why,
                    crate::classic::widgets::retry(cx, move |this, cx| {
                        if let Some((_, slot)) = this.collection.as_mut() {
                            *slot = None;
                        }
                        this.load_collection(key.clone(), cx);
                        cx.notify();
                    }),
                    cx,
                )
                }
                None => ui::empty_state("bookmark", "No posts here", "", None, cx),
            },
            // Your comments: the post's thumbnail, what you wrote, whose post and when.
            Some(p) if key == crate::classic::data::CollectionKey::Commented => {
                let list = std::sync::Arc::new(p.clone());
                let rows = p.iter().zip(&self.my_comments).enumerate().map(|(i, (post, (text, ago)))| {
                    let (list, author) = (list.clone(), crate::classic::data::user(cx, post.user).username.to_string());
                    let on = if author.is_empty() { format!("on a post · {ago}") } else { format!("on {author}'s post · {ago}") };
                    Pressable::new(gpui_kit::ElementId::NamedInteger("my-comment".into(), i as u64))
                        .radius(radius::MD)
                        .px(px(12.))
                        .py(px(10.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.))
                        .on_click(move |_, _, cx| crate::classic::shell::open_post_in(cx, list.clone(), i))
                        .child(crate::classic::widgets::photo(gpui_kit::ElementId::NamedInteger("my-comment-img".into(), i as u64), post.image_seed, 48., 48.).radius(radius::MD))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(div().type_style(Type::Body).text_color(t.text).child(ui::emoji_text(text.clone())))
                                .child(div().type_style(Type::Callout).text_color(t.text_secondary).truncate().child(on)),
                        )
                });
                crate::classic::widgets::fade_in("collection-comments", div().flex().justify_center().child(div().w(px(grid_w)).flex().flex_col().children(rows.collect::<Vec<_>>())), window, cx)
            }
            Some(p) => {
                let grid = crate::classic::profile::post_grid_cols("collection", p, cols, tile_w, tile_h, window, cx);
                crate::classic::widgets::fade_in("collection-grid", div().flex().justify_center().child(grid), window, cx)
            }
        };
        // Your activity: Likes and Comments, like Instagram's own page.
        let activity = matches!(key, crate::classic::data::CollectionKey::Liked | crate::classic::data::CollectionKey::Commented);
        let tab = |label: &'static str, k: crate::classic::data::CollectionKey| {
            let on = key == k;
            Pressable::new(SharedString::from(format!("activity-{label}")))
                .radius(radius::FULL)
                .fill(if on { t.text } else { t.surface3 })
                .h(px(32.))
                .px(px(14.))
                .flex()
                .items_center()
                .when(!on, |d| d.on_click(move |_, _, cx| open_collection(cx, k.clone())))
                .child(div().type_style(Type::BodyStrong).text_color(if on { t.surface1 } else { t.text }).child(label))
        };
        let count = posts.as_ref().filter(|p| !p.is_empty()).map(|p| match key {
            crate::classic::data::CollectionKey::Liked => format!("{} posts you liked", p.len()),
            crate::classic::data::CollectionKey::Commented => format!("{} of your comments", p.len()),
            _ => format!("Top {} posts", p.len()),
        });
        div()
            .id("collection")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .w(px(grid_w))
                    .pt(px(36.))
                    .pb(px(24.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().type_style(Type::Title1).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(key.title()))
                    .when(activity && !ui::ink::theme::hosting(), |d| d.child(div().mt_3().mb_2().flex().flex_row().gap_2().child(tab("Likes", crate::classic::data::CollectionKey::Liked)).child(tab("Comments", crate::classic::data::CollectionKey::Commented))))
                    // The new interface: its segmented control (the same one Profile's tabs use).
                    .when(activity && ui::ink::theme::hosting(), |d| {
                        let at = (key == crate::classic::data::CollectionKey::Commented) as usize;
                        d.child(div().mt_3().mb_2().child(ui::ink::segmented("activity-tabs", &["Likes", "Comments"], at, |ix, _, cx| {
                            open_collection(cx, if ix == 0 { crate::classic::data::CollectionKey::Liked } else { crate::classic::data::CollectionKey::Commented })
                        }, window, cx)))
                    })
                    .when_some(count, |d, c| d.child(div().type_style(Type::Callout).text_color(t.text_secondary).child(c))),
            )
            .child(body)
            .into_any_element()
    }

    /// Check activity every minute; anything new while Lumen isn't in front becomes a Windows
    /// notification.
    fn start_activity_watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        // Clicks arrive on a Windows thread as the toast's tag; hand them to the app here.
        let clicked: std::sync::Arc<std::sync::Mutex<(Vec<String>, Option<std::task::Waker>)>> = Default::default();
        let inbox = clicked.clone();
        let toasts = net::toast::Toasts::start(move |a| {
            if let net::toast::Action::Open { tag } = a {
                let mut c = inbox.lock().unwrap();
                c.0.push(tag);
                if let Some(w) = c.1.take() {
                    w.wake();
                }
            }
        });
        // Tag → what that notification opens (its person and post).
        let targets: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<String, (u64, Option<String>, Option<(String, String)>)>>> = Default::default();
        let open_targets = targets.clone();
        self._activity_clicks = Some(cx.spawn(async move |_, cx| {
            loop {
                let tags = std::future::poll_fn(|w| {
                    let mut c = clicked.lock().unwrap();
                    if c.0.is_empty() {
                        c.1 = Some(w.waker().clone());
                        std::task::Poll::Pending
                    } else {
                        std::task::Poll::Ready(std::mem::take(&mut c.0))
                    }
                })
                .await;
                cx.update(|cx| {
                    for tag in tags {
                        let Some((user, post, story)) = open_targets.borrow().get(&tag).cloned() else { continue };
                        bring_to_front(cx);
                        crate::classic::panels::open_activity(user, post, story, cx);
                    }
                });
            }
        }));
        let data = cx.global::<crate::classic::data::Data>().0.clone();
        self._activity = Some(cx.spawn(async move |this, cx| {
            let mut seen: Option<std::collections::HashSet<(u64, String, i64)>> = None;
            loop {
                let d = data.clone();
                let items = cx.background_spawn(async move { d.activity() }).await;
                let keys: std::collections::HashSet<(u64, String, i64)> = items.iter().map(|a| (a.user, a.text.clone(), a.at)).collect();
                // The first check only learns what's already there.
                if let Some(old) = &seen {
                    let fresh: Vec<_> = items.iter().filter(|a| !old.contains(&(a.user, a.text.clone(), a.at))).cloned().collect();
                    let away = handle.update(cx, |_, window, _| !window.is_window_active()).unwrap_or(true);
                    if !fresh.is_empty() {
                        cx.update(|cx| {
                            crate::classic::data::refresh_users(cx);
                            if away && !net::taskbar::game_running() {
                                for a in fresh.iter().take(3) {
                                    let name = crate::classic::data::user(cx, a.user).username.to_string();
                                    let line = if a.text.starts_with(&name) { a.text.clone() } else { format!("{name} {}", a.text) };
                                    let tag = format!("activity-{}-{}", a.user, a.at);
                                    targets.borrow_mut().insert(tag.clone(), (a.user, a.post.clone(), a.story.clone()));
                                    // With their picture: made off the UI thread (it may download).
                                    let (toasts, seed) = (toasts.clone(), crate::classic::data::user(cx, a.user).avatar_seed);
                                    cx.background_executor().spawn(async move { toasts.show_plain(&tag, "Instagram", &line, crate::images::avatar_file(seed).as_deref()) }).detach();
                                }
                            }
                        });
                        let _ = this.update(cx, |_, cx| cx.notify());
                    }
                }
                seen = Some(keys);
                cx.background_executor().timer(std::time::Duration::from_secs(60)).await;
            }
        }));
    }

    /// Poll the shared network state once a second; the banner follows it.
    /// 30 s after start, then every 6 h: a newer release is downloaded and verified in the
    /// background, then offered in the title bar. Installed copies only, never dev builds.
    fn start_update_watch(&mut self, cx: &mut Context<Self>) {
        let installed = std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.eq_ignore_ascii_case("taqueria.exe"))).unwrap_or(false);
        self._update = Some(cx.spawn(async move |this, cx| {
            if !installed {
                return;
            }
            cx.background_executor().timer(std::time::Duration::from_secs(30)).await;
            loop {
                let got = cx
                    .background_spawn(async { net::update::check().and_then(|r| r.map(|r| net::update::download(&r).map(|p| (r.version.clone(), p, r.notes.clone()))).transpose()) })
                    .await;
                match got {
                    Ok(Some(ready)) => {
                        let _ = this.update(cx, |v, cx| {
                            v.update_ready = Some(ready);
                            v.update_prompt = true;
                            cx.notify();
                        });
                        return;
                    }
                    Ok(None) => {}
                    Err(e) => eprintln!("[update] {e}"),
                }
                cx.background_executor().timer(std::time::Duration::from_secs(6 * 3600)).await;
            }
        }));
    }

    fn start_health_watch(&mut self, cx: &mut Context<Self>) {
        self._health = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                let ok = this.update(cx, |v, cx| {
                    // Taskbar badge: only a change does any work.
                    net::taskbar::set_badge(v.messages.read(cx).unread_threads());
                    let h = net::health::state();
                    // Back online: send what waited (messages, likes, follows).
                    if h == net::health::Health::Online && v.health == net::health::Health::Offline {
                        v.messages.update(cx, |m, cx| m.flush_offline(cx));
                        crate::classic::data::flush_offline(cx);
                    }
                    // The sign-in step moves on by itself once Instagram's login lands.
                    if h != v.health || v.onboard == Some(1) {
                        v.health = h;
                        cx.notify();
                    }
                });
                if ok.is_err() {
                    return;
                }
            }
        }));
    }

    /// Slim bar under the title bar: "You're offline" + Reconnect, or "You've been logged out" + Log in.
    fn status_banner(&self, h: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        if h <= 0.001 {
            return None;
        }
        let t = theme(cx).clone();
        let out = self.banner_kind == net::health::Health::LoggedOut;
        let (text, action) = if out { ("You've been logged out", "Log in") } else { ("You're offline", "Reconnect") };
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(h * BANNER_H))
                .overflow_hidden()
                .bg(t.surface3)
                .border_b_1()
                .border_color(t.border_subtle)
                .child(
                    div()
                        .h(px(BANNER_H))
                        .px_4()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .child(div().type_style(Type::CalloutStrong).text_color(t.text).child(text))
                        .child(
                            Pressable::new("status-banner-action")
                                .radius(radius::SM)
                                .fill(t.accent_fill)
                                .px_3()
                                .py(px(3.))
                                .on_click(move |_, _, cx| {
                                    let data = cx.global::<crate::classic::data::Data>().0.clone();
                                    cx.background_spawn(async move { if out { data.log_in() } else { data.reconnect() } }).detach();
                                })
                                .child(div().type_style(Type::CalloutStrong).text_color(t.on_accent_fill).child(action)),
                        ),
                )
                .into_any_element(),
        )
    }

    /// Your accounts; picking one (or "Add account") restarts Lumen signed in as it.
    fn accounts_dialog(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.accounts_open {
            return None;
        }
        let t = theme(cx).clone();
        let a = crate::classic::widgets::enter("accounts-in", Spring::SMOOTH, window, cx);
        let current = crate::classic::settings::account();
        let me = crate::classic::data::user(cx, 0).clone();
        let switch = |id: String| {
            move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut gpui_kit::App| match crate::classic::settings::switch_to(&id) {
                Ok(()) => cx.quit(),
                Err(e) => toast(cx, "Couldn't switch accounts", e.to_string(), 3),
            }
        };
        let rows: Vec<AnyElement> = crate::classic::settings::accounts()
            .into_iter()
            .map(|(id, username)| {
                let here = id == current;
                let name = if here { me.username.to_string() } else if username.is_empty() { "Account".to_owned() } else { username.clone() };
                let row = ui::Pressable::new(gpui_kit::ElementId::Name(format!("acct-{id}").into()))
                    .radius(radius::LG)
                    .h(px(56.))
                    .px_3()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(if here { user_avatar(&me, 40., window, cx).into_any_element() } else { div().size(px(40.)).rounded(radius::FULL).bg(t.surface3).flex().items_center().justify_center().type_style(Type::BodyStrong).text_color(t.text).child(name.chars().next().unwrap_or('?').to_uppercase().to_string()).into_any_element() })
                    .child(div().flex_1().type_style(Type::BodyStrong).text_color(t.text).child(name))
                    .when(here, |d| d.child(icon("circle-check", 20., t.accent)));
                if here { row.into_any_element() } else { row.on_click(switch(id)).into_any_element() }
            })
            .collect();
        let new_id = format!("a{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0));
        Some(
            div()
                .id("accounts")
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui_kit::hsla(0., 0., 0., 0.6 * a))
                .flex()
                .items_center()
                .justify_center()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.accounts_open = false;
                    cx.notify();
                }))
                .child(
                    div()
                        .id("accounts-card")
                        .relative()
                        .top(px((1. - a) * 16.))
                        .opacity(a)
                        .w(px(400.))
                        .p_4()
                        .map(|d| crate::classic::widgets::dialog_card(d, radius::XL, t.surface2, &t))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(div().pb_2().flex().justify_center().type_style(Type::Headline).text_color(t.text).child("Switch accounts"))
                        .children(rows)
                        .child(div().my_2().h(px(1.)).bg(t.border_subtle))
                        .child(
                            ui::Pressable::new("acct-add")
                                .radius(radius::LG)
                                .h(px(48.))
                                .px_3()
                                .flex()
                                .items_center()
                                .on_click(switch(new_id))
                                .child(div().type_style(Type::BodyStrong).text_color(t.accent).child("Add account")),
                        ),
                )
                .into_any_element(),
        )
    }

    pub fn show_profile(&mut self, user: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.set_panel(None, window, cx);
        if let Some(story) = &self.story {
            story.update(cx, |s, cx| s.close(cx));
        }
        if self.section == Section::Profile && self.profile_user != user {
            // Same screen, different person: replay the entrance.
            self.appear.snap(0.6);
            self.appear.animate_to(1.0);
        }
        let (before, was) = (self.place(), std::mem::replace(&mut self.navigating, true));
        self.profile_user = user;
        self.select(Section::Profile, cx);
        self.navigating = was;
        self.record(before);
        cx.notify();
    }

    fn place(&self) -> Place {
        Place { section: self.section, profile_user: self.profile_user }
    }

    /// A move to a new place: `before` goes on the back stack and forward is forgotten.
    fn record(&mut self, before: Place) {
        if self.navigating || before == self.place() {
            return;
        }
        self.back.push(before);
        if self.back.len() > HISTORY_MAX {
            self.back.remove(0);
        }
        self.fwd.clear();
    }

    /// An overlay Esc would close (same checks as `dismiss`).
    fn overlay_open(&self, cx: &gpui_kit::App) -> bool {
        self.shortcuts
            || self.palette.is_some()
            || self.media_view.as_ref().is_some_and(|m| !m.read(cx).is_closed())
            || self.post_view.as_ref().is_some_and(|p| !p.read(cx).is_closed())
            || self.story.is_some()
            || self.edit_profile.as_ref().is_some_and(|e| !e.read(cx).is_closed())
            || self.archive.as_ref().is_some_and(|e| !e.read(cx).is_closed())
            || self.accounts_open
            || self.more_open
            || self.panel.is_some()
    }

    /// Mouse 4 / 5. Back closes whatever is on top first, like a browser's back on a modal.
    fn history(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.onboard.is_some() {
            return;
        }
        if !forward && self.overlay_open(cx) {
            return self.dismiss(window, cx);
        }
        let (from, to) = if forward { (&mut self.fwd, &mut self.back) } else { (&mut self.back, &mut self.fwd) };
        let Some(place) = from.pop() else { return };
        to.push(Place { section: self.section, profile_user: self.profile_user });
        self.navigating = true;
        if place.section == Section::Profile {
            self.show_profile(place.profile_user, window, cx);
        } else {
            self.set_panel(None, window, cx);
            self.select(place.section, cx);
        }
        self.navigating = false;
        cx.notify();
    }

    /// Ctrl + / Ctrl - / Ctrl 0: every `ui::px` size and the rem size scale; lists that cached
    /// row heights measure again.
    fn set_zoom(&mut self, z: f32, window: &mut Window, cx: &mut Context<Self>) {
        if (z - ui::zoom::zoom()).abs() < 0.001 {
            return;
        }
        ui::zoom::set_zoom(z);
        crate::classic::settings::save_zoom(ui::zoom::zoom());
        window.set_rem_size(gpui_kit::px(16. * ui::zoom::zoom()));
        self.feed.update(cx, |f, _| f.on_zoom());
        self.messages.update(cx, |m, _| m.on_zoom());
        toast(cx, format!("Zoom {:.0}%", ui::zoom::zoom() * 100.), "Ctrl + / Ctrl - · Ctrl 0 resets", 2);
        window.refresh();
        cx.notify();
    }

    pub fn open_thread(&mut self, thread: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.select(Section::Messages, cx);
        self.messages.update(cx, |m, cx| m.open_thread(thread, window, cx));
    }

    /// Start the palette's exit animation; `render` drops it once `is_closed`. False if none was open.
    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.palette_open {
            return false;
        }
        self.palette_open = false;
        if let Some(p) = &self.palette {
            p.update(cx, |p, cx| p.close(cx));
        }
        window.focus(&self.focus, cx);
        true
    }

    /// A Ctrl K action (`overlays::COMMANDS`, same order).
    fn run_command(&mut self, c: usize, window: &mut Window, cx: &mut Context<Self>) {
        match c {
            0 => self.select(Section::Home, cx),
            1 => self.select(Section::Explore, cx),
            2 => self.select(Section::Reels, cx),
            3 => self.select(Section::Messages, cx),
            4 => self.set_panel(Some(Panel::Notifications), window, cx),
            5 => self.show_profile(0, window, cx),
            6 => self.select(Section::Settings, cx),
            7 => {
                self.select(Section::Messages, cx);
                self.messages.update(cx, |m, cx| m.open_new_message(window, cx));
            }
            8 => window.dispatch_action(Box::new(RefreshFeed), cx),
            9 => window.dispatch_action(Box::new(ToggleTheme), cx),
            10 => window.dispatch_action(Box::new(ShowShortcuts), cx),
            12 => {
                let on = !crate::classic::settings::calm_feed();
                crate::classic::settings::set("calm_feed", on);
                window.dispatch_action(Box::new(RefreshFeed), cx);
                toast(cx, if on { "Calm feed on" } else { "Calm feed off" }, if on { "Photos from people you follow, nothing else" } else { "Reels and suggestions are back" }, 2);
            }
            11 => {
                let on = !crate::classic::settings::game_mode();
                crate::classic::settings::set("game_mode", on);
                net::taskbar::GAME_MODE.store(on, std::sync::atomic::Ordering::Relaxed);
                toast(cx, if on { "Game mode on" } else { "Game mode off" }, if on { "Quiet while a fullscreen game runs" } else { "Pop-ups show during games too" }, 2);
            }
            13 => crate::switch_interface(crate::settings::Interface::New, cx),
            _ => {}
        }
    }

    fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.close_palette(window, cx) {
            let palette = cx.new(|cx| Palette::new(window, cx));
            cx.subscribe_in(&palette, window, |this, _, ev: &PaletteEvent, window, cx| {
                this.close_palette(window, cx);
                match ev {
                    PaletteEvent::OpenThread(id) => this.open_thread(*id, window, cx),
                    PaletteEvent::Run(c) => this.run_command(*c, window, cx),
                    PaletteEvent::Dismiss => {}
                }
                cx.notify();
            })
            .detach();
            self.palette = Some(palette);
            self.palette_open = true;
        }
        cx.notify();
    }

    /// Focus scope for an overlay: one handle per layer, kept across frames.
    fn layer_fh(window: &mut Window, cx: &mut gpui_kit::App, key: &'static str) -> FocusHandle {
        window.use_keyed_state(gpui_kit::ElementId::from(key), cx, |_, cx| cx.focus_handle()).read(cx).clone()
    }

    /// Keyboard focus follows the topmost overlay: into it when it opens (dialogs, menu, notifications),
    /// back to whatever had it before when the last one closes.
    fn sync_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let layer = if self.onboard.is_some() {
            Some("onboard")
        } else if self.shortcuts {
            Some("shortcuts")
        } else if self.palette.is_some() {
            Some("palette")
        } else if self.media_view.is_some() {
            Some("media")
        } else if self.post_view.is_some() {
            Some("post")
        } else if self.story.is_some() {
            Some("story")
        } else if self.edit_profile.is_some() {
            Some("edit")
        } else if self.archive.is_some() {
            Some("archive")
        } else if self.accounts_open {
            Some("accounts")
        } else if self.more_open {
            Some("more")
        } else {
            match self.panel {
                Some(Panel::Notifications) => Some("notifs"),
                Some(Panel::Search) => Some("search"),
                None => None,
            }
        };
        if layer.is_none() && layer == self.layer {
            self.opener = window.focused(cx);
        }
        if layer == self.layer {
            return;
        }
        self.layer = layer;
        match layer {
            None => {
                let (root, opener) = (self.focus.clone(), self.opener.take());
                window.on_next_frame(move |w, cx| match opener {
                    Some(o) if root.contains(&o, w) => o.focus(w, cx),
                    _ => root.focus(w, cx),
                });
            }
            // The rest focus themselves (search input, palette, story/post/media viewers).
            Some("shortcuts" | "accounts" | "edit" | "notifs" | "more") => {
                let fh = Self::layer_fh(window, cx, layer.unwrap());
                window.on_next_frame(move |w, cx| {
                    fh.focus(w, cx);
                    w.focus_next(cx);
                });
            }
            Some(_) => {}
        }
    }

    /// A navigation key: the open post dialog takes it, else the feed / profile grid under it;
    /// anything unhandled (or any overlay open) falls through to the normal key handling.
    fn nav(&mut self, k: NavKey, cx: &mut Context<Self>) {
        let free = self.onboard.is_none() && !self.shortcuts && self.palette.is_none() && self.media_view.is_none() && self.story.is_none() && self.edit_profile.is_none() && self.archive.is_none() && !self.accounts_open && !self.more_open && self.panel.is_none() && !self.ctx_menu.read(cx).is_open();
        let done = free
            && match self.post_view.clone().filter(|p| !p.read(cx).is_closed()) {
                Some(pv) => pv.update(cx, |p, cx| p.nav(k, cx)),
                None => match self.section {
                    Section::Home => self.feed.update(cx, |f, cx| f.nav(k, cx)),
                    Section::Profile => crate::classic::profile::nav(k, cx),
                    _ => false,
                },
            };
        if !done {
            cx.propagate();
        }
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if crate::classic::smooth_scroll::stop_autoscroll(window) {
        } else if self.shortcuts {
            self.shortcuts = false;
        } else if self.close_palette(window, cx) {
        } else if let Some(m) = self.media_view.as_ref().filter(|m| !m.read(cx).is_closed()) {
            m.update(cx, |m, cx| m.close(cx));
            window.focus(&self.focus, cx);
        } else if let Some(post) = self.post_view.as_ref().filter(|p| !p.read(cx).is_closed()) {
            post.update(cx, |p, cx| p.close(cx));
            window.focus(&self.focus, cx);
        } else if let Some(story) = &self.story {
            story.update(cx, |s, cx| s.close(cx));
        } else if let Some(e) = self.edit_profile.as_ref().filter(|e| !e.read(cx).is_closed()) {
            e.update(cx, |e, cx| e.close(cx));
        } else if let Some(e) = self.archive.as_ref().filter(|e| !e.read(cx).is_closed()) {
            e.update(cx, |e, cx| e.close(cx));
        } else if self.accounts_open {
            self.accounts_open = false;
        } else if self.more_open {
            self.more_open = false;
        } else if self.section == Section::Messages && self.messages.update(cx, |m, cx| m.drop_attachment(cx)) {
        } else if self.panel.is_some() {
            self.set_panel(None, window, cx);
        }
        cx.notify();
    }

    /// Open/close a side panel; Search takes keyboard focus, everything else returns it to the root.
    fn set_panel(&mut self, panel: Option<Panel>, window: &mut Window, cx: &mut Context<Self>) {
        self.panel = panel;
        self.more_open = false;
        if let Some(p) = panel {
            self.panel_shown = p;
        }
        if panel == Some(Panel::Notifications) {
            self.notif_seen = true;
        }
        if panel == Some(Panel::Search) {
            self.search.update(cx, |s, cx| s.focus(window, cx));
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn nav_click(&mut self, nav: Nav, window: &mut Window, cx: &mut Context<Self>) {
        match nav {
            Nav::Go(Section::Profile) => self.show_profile(0, window, cx),
            // Home again: back to the top and fetch fresh posts.
            Nav::Go(Section::Home) if self.section == Section::Home && self.panel.is_none() => self.feed.update(cx, |f, cx| f.refresh(cx)),
            Nav::Go(s) => {
                self.set_panel(None, window, cx);
                self.select(s, cx);
            }
            Nav::Panel(p) => self.set_panel((self.panel != Some(p)).then_some(p), window, cx),
            Nav::More => {
                self.more_open = !self.more_open;
                cx.notify();
            }
        }
    }

    /// Collapsed-nav tooltip: appears 500 ms into a hover (moves at once between items once shown).
    fn nav_tip(&mut self, ix: usize, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            self.tip_hover = Some(ix);
            if self.tip_shown.is_some() && self.tip_p.target() > 0.0 {
                self.tip_shown = Some(ix);
                return cx.notify();
            }
            self._tip_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                let _ = this.update(cx, |this, cx| {
                    if this.tip_hover == Some(ix) {
                        this.tip_shown = Some(ix);
                        this.tip_p.animate_to(1.0);
                        cx.notify();
                    }
                });
            }));
        } else if self.tip_hover == Some(ix) {
            self.tip_hover = None;
            self._tip_task = None;
            self.tip_p.animate_to(0.0);
            cx.notify();
        }
    }

    fn nav_tooltip(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ix = self.tip_shown?;
        let p = self.tip_p.value();
        if p < 0.01 || self.expand.value() > 0.01 {
            return None;
        }
        let t = theme(cx).clone();
        let vh = ui::zoom::viewport(window).height;
        // Mirrors `sidebar`'s layout: padding 24, then items with a 2×margin gap.
        let gap = 2. * if vh >= 900. { 8. } else if vh >= 600. { 4. } else { 2. };
        let top = if ix >= NAV.len() { vh - TITLE_H - 24. - NAV_ITEM } else { 24. + ix as f32 * (NAV_ITEM + gap) };
        let label = NAV.get(ix).unwrap_or(&MORE).3;
        Some(
            div()
                .absolute()
                .top(px(TITLE_H + top + 10.))
                .left(px(SIDEBAR_W + 2. + 6. * p))
                .h(px(28.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(radius::MD)
                .bg(t.surface3)
                .shadow(t.e2())
                .opacity(p)
                .type_style(Type::Callout)
                .text_color(t.text)
                .child(label)
                .into_any_element(),
        )
    }

    /// Keyboard shortcuts dialog: the bindings registered in main.rs.
    /// "Update ready" popup: shown once the new version is downloaded and verified.
    fn update_dialog(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (version, setup, notes) = self.update_ready.clone().filter(|_| self.update_prompt)?;
        if ui::ink::theme::hosting() {
            return Some(crate::ink::settings::update_popup(version, setup, notes, window, cx));
        }
        let t = theme(cx).clone();
        let p = crate::classic::widgets::enter("update-dialog", Spring::SMOOTH, window, cx);
        let button = |id: &'static str, label: &'static str, fill: gpui_kit::Hsla, text: gpui_kit::Hsla| {
            Pressable::new(id).radius(radius::MD).fill(fill).h(px(36.)).px(px(16.)).flex().items_center().justify_center().child(div().type_style(Type::BodyStrong).text_color(text).child(label))
        };
        Some(
            div()
                .id("update-layer")
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                    this.update_prompt = false;
                    cx.notify();
                }))
                .child(div().absolute().inset_0().bg(t.scrim).opacity(0.5 * p.clamp(0., 1.)))
                .child(
                    div()
                        .id("update-card")
                        .absolute()
                        .top(px(140. - 12. * (1. - p)))
                        .left(gpui_kit::relative(0.5))
                        .ml(px(-200.))
                        .w(px(400.))
                        .opacity(p.clamp(0., 1.))
                        .p(px(24.))
                        .map(|d| crate::classic::widgets::dialog_card(d, radius::XL, t.surface3, &t))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(div().type_style(Type::Headline).text_color(t.text).child(format!("taqueria {version} is ready")))
                        .when(!notes.is_empty(), |d| {
                            d.child(div().mt(px(4.)).type_style(Type::CalloutStrong).text_color(t.text).child("What's new")).child(
                                div()
                                    .id("update-notes")
                                    .max_h(px(220.))
                                    .overflow_y_scroll()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .children(notes.iter().map(|line| {
                                        div()
                                            .flex()
                                            .flex_row()
                                            .gap(px(8.))
                                            .type_style(Type::Body)
                                            .text_color(t.text)
                                            .child(div().text_color(t.accent).child("•"))
                                            .child(div().flex_1().min_w_0().child(line.clone()))
                                    })),
                            )
                        })
                        .child(div().mt(px(4.)).type_style(Type::Body).text_color(t.text_secondary).child("It's downloaded and verified. Restart to install it; your sign-ins and settings stay."))
                        .child(
                            div()
                                .mt(px(12.))
                                .flex()
                                .flex_row()
                                .justify_end()
                                .gap(px(8.))
                                .child(button("update-later", "Later", t.surface2, t.text).on_click(cx.listener(|this, _, _, cx| {
                                    this.update_prompt = false;
                                    cx.notify();
                                })))
                                .child(button("update-now", "Restart now", t.accent_fill, t.on_accent_fill).on_click(move |_, _, cx| restart_to_update(&setup, cx))),
                        ),
                )
                .into_any_element(),
        )
    }

    fn shortcuts_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.shortcuts_p.value();
        if p < 0.01 {
            return None;
        }
        let t = theme(cx).clone();
        type Rows = &'static [(&'static str, &'static str)];
        const GENERAL: Rows = &[
            ("Ctrl+K", "Search people and conversations"),
            ("/", "Search"),
            ("N", "Notifications"),
            ("Shift+? or F1", "Keyboard shortcuts"),
            ("Esc", "Close"),
            ("Enter", "Send message"),
            ("Shift+Enter", "New line in a message"),
            ("Ctrl+Shift+L", "Switch appearance"),
            ("F11", "Slow motion"),
            ("F12", "Frame-time overlay"),
        ];
        const FEED: Rows = &[
            ("J / K", "Next / previous post"),
            ("L", "Like or unlike"),
            ("S", "Save or unsave"),
            ("C or Enter", "Open post"),
            ("M", "Mute or unmute video"),
            ("Space", "Play or pause video"),
        ];
        const PROFILE: Rows = &[("Arrow keys", "Move across posts"), ("Enter", "Open post")];
        const CHATS: Rows = &[
            ("Alt+Up / Down", "Previous / next chat"),
            ("Alt+R", "Reply to the last message"),
            ("Alt+L", "Heart the last message"),
            ("Alt+F", "Forward the last message"),
            ("Alt+E", "Edit your last message"),
            ("Ctrl+N", "New message"),
            ("Ctrl+F", "Search in the chat"),
            ("Ctrl+Shift+P", "Pin or unpin the chat"),
            ("Ctrl+Shift+M", "Mute or unmute the chat"),
        ];
        const POST: Rows = &[
            ("Left / Right", "Previous / next post or photo"),
            ("L", "Like or unlike"),
            ("S", "Save or unsave"),
            ("Esc", "Close"),
        ];
        let group = |title: &'static str, rows: Rows| {
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(div().type_style(Type::CalloutStrong).text_color(t.text_secondary).child(title))
                .children(rows.iter().map(|(k, what)| {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.))
                        .child(div().flex_1().type_style(Type::Body).text_color(t.text).child(*what))
                        .child(div().px(px(8.)).py(px(2.)).rounded(radius::SM).bg(t.surface2).type_style(Type::CalloutStrong).text_color(t.text_secondary).child(*k))
                }))
        };
        Some(
            div()
                .id("shortcuts-layer")
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                    this.shortcuts = false;
                    cx.notify();
                }))
                .child(div().absolute().inset_0().bg(t.scrim).opacity(0.5 * p))
                .child(
                    div()
                        .id("shortcuts")
                        .absolute()
                        .top(px(96. - 8. * (1. - p)))
                        .left(gpui_kit::relative(0.5))
                        .ml(px(-440.))
                        .w(px(880.))
                        .opacity(p)
                        .p(px(24.))
                        .map(|d| crate::classic::widgets::dialog_card(d, radius::XL, t.surface3, &t))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(div().mb(px(6.)).type_style(Type::Title2).text_color(t.text).child("Keyboard shortcuts"))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_start()
                                .gap(px(32.))
                                .child(div().flex_1().child(group("General", GENERAL)))
                                .child(div().flex_1().flex().flex_col().gap(px(20.)).child(group("Feed", FEED)).child(group("Chats", CHATS)))
                                .child(div().flex_1().flex().flex_col().gap(px(20.)).child(group("Profile", PROFILE)).child(group("Post", POST))),
                        ),
                )
                .into_any_element(),
        )
    }

    /// One 48 px nav row: hover tint, icon scale 1.05 on hover / 0.97 on press, label fading in from −16 px.
    fn nav_item(&self, ix: usize, (nav, glyph, active_glyph, label): NavItem, active: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx).clone();
        // Labels show in the wide sidebar and fade out as a panel collapses it to the rail.
        let e = self.expand.value();
        let id = SharedString::from(format!("nav-{label}"));
        let state = window.use_keyed_state(id.clone(), cx, |_, _| Animated::new(1.0f32, Spring::PRESS));
        let (moving, scale) = state.update(cx, |a, _| (a.tick(), a.value()));
        motion::drive(window, moving);
        let glyph_el: AnyElement = if glyph.is_empty() {
            let me = crate::classic::data::user(cx, 0).clone();
            div()
                .size(px(24.))
                .rounded(radius::FULL)
                .flex()
                .items_center()
                .justify_center()
                .when(active, |d| d.border_2().border_color(t.text))
                .child(user_avatar(&me, if active { 18. } else { 24. }, window, cx))
                .into_any_element()
        } else {
            icon(if active { active_glyph } else { glyph }, 24., t.text).with_transformation(Transformation::scale(size(scale, scale))).into_any_element()
        };
        let badge = match nav {
            Nav::Go(Section::Messages) => {
                let n = self.messages.read(cx).unread_threads();
                (n > 0).then(|| count_badge(n, &t))
            }
            // 8 px dot with a 2 px ring in the nav colour.
            // Unseen activity until the panel is first opened this run.
            Nav::Panel(Panel::Notifications) if !self.notif_seen => Some(
                div().absolute().top(px(-2.)).right(px(-5.)).size(px(12.)).rounded(radius::FULL).bg(t.heart).border_2().border_color(t.bg_window),
            ),
            _ => None,
        };
        let (hover, down, up) = (state.clone(), state.clone(), state);
        let el = div()
            .id(id.clone())
            .role(gpui_kit::Role::Button)
            .aria_label(label)
            .h(px(NAV_ITEM))
            .w_full()
            .flex_shrink_0()
            .px(px(12.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(16.))
            .rounded(radius::MD)
            .overflow_hidden()
            .cursor_pointer()
            .hover(|s| s.bg(t.overlay_hover))
            .active(|s| s.bg(t.overlay_press))
            .on_hover(cx.listener(move |this, h: &bool, _, cx| {
                hover.update(cx, |a, cx| {
                    a.animate_to(if *h { 1.05 } else { 1.0 });
                    cx.notify();
                });
                this.nav_tip(ix, *h, cx);
            }))
            .on_mouse_down(MouseButton::Left, move |_, _, cx| down.update(cx, |a, cx| {
                a.animate_to(0.97);
                cx.notify();
            }))
            .on_mouse_up(MouseButton::Left, move |_, _, cx| up.update(cx, |a, cx| {
                a.animate_to(1.05);
                cx.notify();
            }))
            .on_click(cx.listener(move |this, _, window, cx| this.nav_click(nav, window, cx)))
            .child(div().relative().size(px(24.)).flex_shrink_0().flex().items_center().justify_center().child(glyph_el).children(badge))
            .child(
                div()
                    .ml(px(-16. * (1. - e)))
                    .opacity(e)
                    .whitespace_nowrap()
                    .text_size(px(16.))
                    .font_weight(if active { FontWeight::BOLD } else { FontWeight::NORMAL })
                    .text_color(t.text)
                    .child(label),
            );
        ui::focusable(el, &gpui_kit::ElementId::Name(id), window, cx).into_any_element()
    }

    /// The "More" popover: settings, theme switch, and placeholders.
    fn more_menu(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let more_fh = Self::layer_fh(window, cx, "more");
        let t = theme(cx).clone();
        let p = self.more_p.value();
        let h = ui::zoom::viewport(window).height;
        let row = |label: &'static str, glyph: &'static str| {
            Pressable::new(SharedString::from(format!("more-{label}")))
                .radius(radius::MD)
                .h(px(48.))
                .px(px(16.))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.))
                .when(!glyph.is_empty(), |d| d.child(icon(glyph, 18., t.text)))
                .child(div().type_style(Type::Body).text_color(t.text).child(label))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.more_open = false;
                    match label {
                        "Settings" => this.select(Section::Settings, cx),
                        "Switch appearance" => window.dispatch_action(Box::new(ToggleTheme), cx),
                        "Switch accounts" => this.accounts_open = true,
                        "Saved" => {
                            crate::classic::profile::show_saved_tab(cx);
                            this.show_profile(0, window, cx);
                        }
                        "Your activity" => open_collection(cx, crate::classic::data::CollectionKey::Liked),
                        "Support taqueria" => cx.open_url("https://ko-fi.com/3otxe"),
                        "Try the new taqueria" => crate::switch_interface(crate::settings::Interface::New, cx),
                        "Replay onboarding" => {
                            crate::classic::settings::set_onboard_step(Some(0));
                            this.onboard = Some(0);
                        }
                        // A fresh account id opens Instagram's sign-in, same as "Add account".
                        "Log out" => match crate::classic::settings::switch_to(&format!("a{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0))) {
                            Ok(()) => {
                                crate::classic::settings::forget_account(&crate::classic::settings::account());
                                cx.quit()
                            }
                            Err(e) => toast(cx, "Couldn't log out", e.to_string(), 3),
                        },
                        _ => {}
                    }
                    cx.notify();
                }))
        };
        div()
            .id("more-menu")
            .track_focus(&more_fh)
            .absolute()
            .left(px(12.))
            .bottom(px(24. + NAV_ITEM + 8. - 8. * (1. - p)))
            .max_h(px(h - TITLE_H - 32.))
            .w(px(266.))
            .opacity(p)
            .p(px(8.))
            .rounded(px(20.))
            .bg(t.surface3)
            .shadow(t.e2())
            .occlude()
            .flex()
            .flex_col()
            .child(row("Settings", "settings"))
            .child(row("Your activity", "activity"))
            .child(row("Saved", "bookmark"))
            .child(row("Switch appearance", "moon"))
            .child(row("Replay onboarding", "play"))
            .child(row("Support taqueria", "heart"))
            .child(row("Try the new taqueria", "square"))
            .child(div().my(px(8.)).mx(px(-8.)).h(px(6.)).bg(t.border_subtle))
            .child(row("Switch accounts", ""))
            .child(div().my(px(4.)).h(px(1.)).bg(t.border_subtle))
            .child(row("Log out", ""))
    }

    fn title_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx).clone();
        let maximized = window.is_maximized();
        // Windows' own caption glyphs; MDL2 Assets ships on both Windows 10 and 11.
        let glyph_font = "Segoe MDL2 Assets";
        let caption = |id: &'static str, glyph: &'static str, label: &'static str, area: WindowControlArea, close: bool| {
            let hover = if close { gpui_kit::rgb(0xc42b1c).into() } else { t.overlay_hover };
            let press = if close { gpui_kit::Hsla::from(gpui_kit::rgb(0xc42b1c)).opacity(0.85) } else { t.overlay_press };
            let mark = |color: gpui_kit::Hsla| div().font_family(glyph_font).text_size(px(10.)).text_color(color).child(glyph);
            div()
                .id(id)
                .role(gpui_kit::Role::Button)
                .aria_label(label)
                .group(id)
                .relative()
                .w(px(46.))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .hover(move |s| s.bg(hover))
                .active(move |s| s.bg(press))
                .window_control_area(area)
                .child(div().group_hover(id, move |s| if close { s.opacity(0.) } else { s }).child(mark(t.text)))
                // The glyph's colour is fixed, so the close X gets a white twin that fades in on the red.
                .when(close, |d| d.child(div().absolute().inset_0().flex().items_center().justify_center().opacity(0.).group_hover(id, |s| s.opacity(1.)).child(mark(gpui_kit::white()))))
        };
        div()
            .id("title-bar")
            .h(px(TITLE_H))
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .child(
                div()
                    .id("drag-name")
                    .h_full()
                    .flex()
                    .items_center()
                    // Left edge of the nav icons: 12 px nav padding + 12 px item padding.
                    .pl(px(24.))
                    .pr(px(8.))
                    .window_control_area(WindowControlArea::Drag)
                    .child(div().type_style(Type::Caption).text_color(t.text_secondary).child(net::APP_NAME)),
            )
            // Back / forward through screens (also mouse 4 / 5); outside the drag area so they click.
            .child({
                let (back, fwd) = (!self.back.is_empty(), !self.fwd.is_empty());
                let dim = |on: bool| if on { t.text_secondary } else { t.text_secondary.opacity(0.35) };
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(2.))
                    .child(IconButton::new("nav-back", "chevron-left").side(16.).color(dim(back)).tooltip("Back").on_click(cx.listener(|this, _, w, cx| this.history(false, w, cx))))
                    .child(IconButton::new("nav-fwd", "chevron-right").side(16.).color(dim(fwd)).tooltip("Forward").on_click(cx.listener(|this, _, w, cx| this.history(true, w, cx))))
            })
            .child(
                div()
                    .id("drag")
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .window_control_area(WindowControlArea::Drag)
                    .when(self.slow_motion, |d| {
                        d.child(div().ml_3().type_style(Type::Caption).text_color(t.warning).child("0.2× motion"))
                    }),
            )
            .when_some(self.update_ready.clone(), |d, (version, _, _)| {
                let p = crate::classic::widgets::enter("update-pill", Spring::SMOOTH, window, cx);
                d.child(
                    Pressable::new("update-pill")
                        .radius(radius::FULL)
                        .fill(t.accent_fill)
                        .mr(px(8.))
                        .px(px(12.))
                        .h(px(26.))
                        .opacity(p.clamp(0., 1.))
                        .flex()
                        .items_center()
                        .child(div().type_style(Type::Caption).font_weight(FontWeight::SEMIBOLD).text_color(t.on_accent_fill).child(format!("Update to {version}")))
                        // Back to the popup: what changed, then Restart or Later again.
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.update_prompt = true;
                            cx.notify();
                        })),
                )
            })
            .child(caption("min", "\u{E921}", "Minimize", WindowControlArea::Min, false))
            .child(caption("max", if maximized { "\u{E923}" } else { "\u{E922}" }, if maximized { "Restore" } else { "Maximize" }, WindowControlArea::Max, false))
            .child(caption("close", "\u{E8BB}", "Close", WindowControlArea::Close, true))
    }

    /// Instagram's nav: items stacked from the top, More pinned to the bottom. Wide with labels from
    /// 1264 px, else the icon rail; a side panel collapses it to the rail over the reserved slot.
    fn sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx).clone();
        let e = self.expand.value();
        let vh = ui::zoom::viewport(window).height;
        let margin = if vh >= 900. { 8. } else if vh >= 600. { 4. } else { 2. };
        let items: Vec<AnyElement> = NAV
            .into_iter()
            .map(|item| {
                let active = match (item.0, self.panel) {
                    (Nav::Panel(p), open) => open == Some(p),
                    (_, Some(_)) => false,
                    (Nav::Go(s), None) => s == self.section,
                    (Nav::More, None) => false,
                };
                (item, active)
            })
            .collect::<Vec<_>>()
            .into_iter()
            .enumerate()
            .map(|(i, (item, active))| self.nav_item(i, item, active, window, cx))
            .collect();
        let more = self.nav_item(NAV.len(), MORE, self.more_open, window, cx);
        div()
            .id("nav")
            .absolute()
            .top(px(TITLE_H))
            .bottom_0()
            .left_0()
            .w(px(SIDEBAR_W + (SIDEBAR_WIDE - SIDEBAR_W) * e))
            .bg(t.bg_window)
            .when(e > 0.01, |d| d.border_r_1().border_color(t.border_subtle))
            .pt(px(24.))
            .pb(px(24.))
            .px(px(12.))
            .flex()
            .flex_col()
            .gap(px(2. * margin))
            .overflow_hidden()
            .on_hover(cx.listener(|this, h: &bool, _, cx| {
                this.nav_hover = *h;
                cx.notify();
            }))
            // Items centered in the column, More pinned to the bottom.
            .child(div().flex_1())
            .children(items)
            .child(div().flex_1())
            .child(more)
    }

    /// Instagram's floating "Messages" pill with recent faces; opens the inbox.
    fn messages_pill(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx).clone();
        let compact = ui::zoom::viewport(window).width < PILL_MIN_W;
        // One face per recent conversation, like Instagram.
        let people = self.messages.read(cx).recent_people(3);
        let unread = self.messages.read(cx).unread_threads();
        let faces: Vec<AnyElement> = people
            .iter()
            .enumerate()
            .map(|(i, &id)| {
                let u = crate::classic::data::user(cx, id).clone();
                div()
                    .ml(px(if i == 0 { 0. } else { -6. }))
                    .rounded(radius::FULL)
                    .border_2()
                    .border_color(t.surface3)
                    .child(user_avatar(&u, 24., window, cx))
                    .into_any_element()
            })
            .collect();
        // Narrow windows: a round icon button, so it never covers the column.
        div().absolute().right(px(if compact { 24. } else { 32. })).bottom(px(if compact { 24. } else { 32. })).child(
            Pressable::new("messages-pill")
                .radius(px(44.))
                .fill(t.surface3)
                .rounded(px(44.))
                .shadow(t.e2())
                .w(px(if compact { 56. } else { 251. }))
                .h(px(56.))
                .when(!compact, |d| d.px(px(16.)))
                .flex()
                .flex_row()
                .items_center()
                .when(compact, |d| d.justify_center())
                .gap(px(12.))
                .on_click(cx.listener(|this, _, _, cx| this.select(Section::Messages, cx)))
                .child(div().relative().child(icon("send", 24., t.text)).when(unread > 0, |d| d.child(count_badge(unread, &t))))
                .when(!compact, |d| d.child(div().flex_1().text_size(px(16.)).font_weight(FontWeight::BOLD).text_color(t.text).child("Messages")).child(div().flex().flex_row().children(faces))),
        )
    }

    fn screen(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // The screens are their own entities: cached, so the sidebar, tooltips and toasts animating
        // don't re-render the whole open screen every frame. They still redraw when they notify,
        // when an entity they read changes (images), or on `refresh_windows` (likes, follows, theme).
        let full = || gpui_kit::StyleRefinement::default().size_full();
        match self.section {
            Section::Home => self.feed.clone().cached(full()).into_any_element(),
            Section::Messages => self.messages.clone().cached(full()).into_any_element(),
            Section::Profile => crate::classic::profile::profile(self.profile_user, window, cx).into_any_element(),
            Section::Settings => self.settings(window, cx).into_any_element(),
            Section::Reels => self.reels.clone().cached(full()).into_any_element(),
            Section::Explore => self.explore.clone().cached(full()).into_any_element(),
            Section::Collection => self.collection_screen(window, cx),
            Section::Suggested => self.suggested_screen(window, cx),
        }
    }

    fn settings(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use gpui_kit::StatefulInteractiveElement as _;
        let t = theme(cx).clone();
        // Hosted by the new interface: its own settings page.
        if ui::ink::theme::hosting() {
            return crate::ink::settings::page(self, window, cx);
        }
        let row_w = 420.;
        let look = *cx.global::<ui::Appearance>();
        let mode = t.mode;
        let row = |id: &'static str, label: &'static str, hint: &str| {
            ui::Pressable::new(id)
                .radius(radius::LG)
                .fill(t.surface2)
                .w(px(row_w))
                .px_4()
                .py_3()
                .flex()
                .flex_col()
                .child(div().type_style(Type::BodyStrong).text_color(t.text).child(label))
                .child(div().type_style(Type::Callout).text_color(t.text_secondary).child(hint.to_owned()))
        };
        div()
            .id("settings-page")
            .size_full()
            .overflow_y_scroll()
            .p(px(32.))
            .flex()
            .flex_col()
            .gap_3()
            .child(div().type_style(Type::Title1).text_color(t.text).mb_2().child("Settings"))
            .child(div().type_style(Type::Micro).text_color(t.text_tertiary).child("APPEARANCE"))
            .map(|d| d
            .child(
                div().w(px(420.)).p(px(3.)).rounded(radius::LG).bg(t.surface2).flex().gap(px(2.)).children(ui::Pref::ALL.map(|p| {
                    ui::Pressable::new(p.key())
                        .radius(radius::MD)
                        .when(look.pref == p, |d| d.fill(t.surface4))
                        .flex_1()
                        .h(px(32.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().type_style(Type::Callout).text_color(if look.pref == p { t.text } else { t.text_secondary }).child(p.label()))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            crate::classic::settings::set_str("theme", p.key());
                            crate::classic::set_appearance(ui::Appearance { pref: p, ..look }, cx);
                            cx.notify();
                        }))
                })),
            )
            .child(
                div().w(px(420.)).px_4().py_3().rounded(radius::LG).bg(t.surface2).flex().flex_col().gap_2().child(div().type_style(Type::BodyStrong).text_color(t.text).child("Accent color")).child(
                    div().flex().gap_2().children(ui::Accent::ALL.map(|a| {
                        let base = a.base(mode, look.windows_accent);
                        let on_swatch = if ui::theme::contrast(base, 0xffffff) >= ui::theme::contrast(base, 0x000000) { gpui_kit::rgb(0xffffff) } else { gpui_kit::rgb(0x000000) };
                        let sel = look.accent == a;
                        div().size(px(40.)).rounded(radius::FULL).border_2().border_color(if sel { t.text } else { gpui_kit::transparent_black() }).flex().items_center().justify_center().child(
                            ui::Pressable::new(a.key())
                                .radius(radius::FULL)
                                .fill(gpui_kit::rgb(base).into())
                                .size(px(30.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .tooltip(if a == ui::Accent::Windows { "Windows accent color".to_owned() } else { a.label().to_owned() })
                                .when(a == ui::Accent::Windows, |d| {
                                    // The Windows logo: four panes.
                                    d.child(div().flex().flex_col().gap(px(1.)).children((0..2).map(|_| div().flex().gap(px(1.)).children((0..2).map(|_| div().size(px(6.)).bg(on_swatch))))))
                                })
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    crate::classic::settings::set_str("accent", a.key());
                                    crate::classic::set_appearance(ui::Appearance { accent: a, ..look }, cx);
                                    cx.notify();
                                })),
                        )
                    })),
                ).child(div().type_style(Type::Callout).text_color(t.text_secondary).child(if look.accent == ui::Accent::Windows { "Windows: follows your system accent".to_owned() } else { look.accent.label().to_owned() })),
            )
            .child(row("set-interface", "Interface: classic", "Switch to the new taqueria. You can come back any time").on_click(cx.listener(|_, _, _, cx| crate::switch_interface(crate::settings::Interface::New, cx))))
            )
            .child(div().type_style(Type::Micro).text_color(t.text_tertiary).mt_4().child("APP"))
            .child({
                let on = crate::classic::settings::tray();
                row("set-tray", "Keep running in the tray when closed", if on { "On: closing hides taqueria; notifications keep coming" } else { "Off: closing quits taqueria" }).on_click(cx.listener(move |_, _, _, cx| {
                    crate::classic::settings::set("tray", !on);
                    cx.notify();
                }))
            })
            .child({
                let on = crate::classic::settings::calm_feed();
                row("set-calm", "Calm feed", if on { "On: photos from people you follow. No reels, videos or suggestions." } else { "Off: everything Instagram shows" }).on_click(cx.listener(move |_, _, w, cx| {
                    crate::classic::settings::set("calm_feed", !on);
                    w.dispatch_action(Box::new(RefreshFeed), cx);
                    cx.notify();
                }))
            })
            .child({
                let on = crate::classic::settings::game_mode();
                row("set-game", "Game mode", if on { "On: while a fullscreen game runs, no pop-ups and lighter background checks. Calls still ring." } else { "Off" }).on_click(cx.listener(move |_, _, _, cx| {
                    crate::classic::settings::set("game_mode", !on);
                    net::taskbar::GAME_MODE.store(!on, std::sync::atomic::Ordering::Relaxed);
                    cx.notify();
                }))
            })
            .child({
                let on = crate::classic::settings::start_with_windows();
                row("set-autostart", "Start taqueria with Windows", if on { "On: starts hidden in the tray" } else { "Off" }).on_click(cx.listener(move |_, _, _, cx| {
                    match net::tray::set_start_with_windows(!on) {
                        Ok(()) => crate::classic::settings::set("start_with_windows", !on),
                        Err(e) => toast(cx, "Couldn't change that", e, 3),
                    }
                    cx.notify();
                }))
            })
            .child(div().type_style(Type::Micro).text_color(t.text_tertiary).mt_4().child("VOICE"))
            .child({
                let key = crate::classic::settings::ptt_key();
                let hint = if self.ptt_capture {
                    "Press any key or mouse button… (Esc cancels)".to_owned()
                } else if key == 0 {
                    "Off: your mic follows the mute button. Click to pick a key.".to_owned()
                } else {
                    format!("Hold {} to talk; you're muted otherwise. Click to change.", net::hotkey::key_name(key))
                };
                let ptt_row = row("set-ptt", "Push to talk", &hint).on_click(cx.listener(|this, _, _, cx| {
                    if this.ptt_capture {
                        return;
                    }
                    this.ptt_capture = true;
                    cx.notify();
                    cx.spawn(async move |this, cx| {
                        let key = cx.background_spawn(async { net::hotkey::capture() }).await;
                        this.update(cx, |this, cx| {
                            this.ptt_capture = false;
                            if let Some(k) = key {
                                crate::classic::settings::set_ptt_key(k);
                            }
                            cx.notify();
                        })
                        .ok();
                    })
                    .detach();
                }));
                div().w(px(420.)).flex().flex_col().gap_1().child(ptt_row).when(key != 0 && !self.ptt_capture, |d| {
                    d.child(
                        div().px_4().flex().justify_end().child(
                            ui::Pressable::new("set-ptt-off")
                                .radius(radius::FULL)
                                .px(px(10.))
                                .h(px(24.))
                                .flex()
                                .items_center()
                                .child(div().type_style(Type::Caption).text_color(t.text_secondary).child("Turn off push to talk"))
                                .on_click(cx.listener(|_, _, _, cx| {
                                    crate::classic::settings::set_ptt_key(0);
                                    cx.notify();
                                })),
                        ),
                    )
                })
            })
            .child(
                div()
                    .w(px(420.))
                    .px_4()
                    .py_3()
                    .rounded(radius::LG)
                    .bg(t.surface2)
                    .flex()
                    .flex_col()
                    .child(div().type_style(Type::BodyStrong).text_color(t.text).child("In-game shortcuts"))
                    .child(div().type_style(Type::Callout).text_color(t.text_secondary).child("During a call, Ctrl+Shift+M mutes, even while a game has focus.")),
            )
            .child({
                let dir = crate::classic::settings::cache_dir();
                let custom = dir != crate::classic::settings::default_cache_dir();
                div()
                    .w(px(420.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(row("set-cache", "Cache location", "Images and your inbox, so taqueria opens instantly. Click to move it.").on_click(|_, _, cx| move_cache(true, cx)))
                    .child(
                        div()
                            .px_4()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().min_w_0().truncate().type_style(Type::Caption).text_color(t.text_tertiary).child(dir.display().to_string()))
                            .when(custom, |d| {
                                d.child(
                                    ui::Pressable::new("set-cache-reset")
                                        .radius(radius::FULL)
                                        .px(px(10.))
                                        .h(px(24.))
                                        .flex()
                                        .items_center()
                                        .child(div().type_style(Type::Caption).text_color(t.text_secondary).child("Use default"))
                                        .on_click(|_, _, cx| move_cache(false, cx)),
                                )
                            }),
                    )
            })
            .child(div().type_style(Type::Micro).text_color(t.text_tertiary).mt_4().child("DEBUG"))
            .child(row("set-toast", "Show a toast", "Stacks; × or swipe right to dismiss").on_click(cx.listener(|this, _, _, cx| {
                this.toasts.update(cx, |t, cx| t.push_random(cx));
            })))
            .child(row("set-toast-3", "Show three toasts", "Tests stacking").on_click(cx.listener(|this, _, _, cx| {
                this.toasts.update(cx, |t, cx| {
                    for _ in 0..3 {
                        t.push_random(cx)
                    }
                });
            })))
            .child(row("set-update", "Preview the update popup", "What shows when a new version is ready").on_click(cx.listener(|this, _, _, cx| {
                // A dummy setup path: "Restart now" just fails with a toast here.
                this.update_ready.get_or_insert_with(|| ("0.0.0".into(), std::path::PathBuf::from("preview"), vec!["clicking a notification opens the chat or post it's about".into(), "this list is what the release notes say".into()]));
                this.update_prompt = true;
                cx.notify();
            })))
            .child(row("set-slow", "Slow motion (0.2×)", "F11").on_click(cx.listener(|_, _, w, cx| w.dispatch_action(Box::new(ToggleSlowMotion), cx))))
            .child(row("set-fps", "Frame-time overlay", "F12").on_click(cx.listener(|_, _, w, cx| w.dispatch_action(Box::new(ToggleFrameOverlay), cx))))
            .child(row("set-reduce", "Toggle reduced motion", "Simulates Windows animation effects off").on_click(cx.listener(|_, _, _, cx| {
                let reduced = !motion::reduced_motion();
                motion::set_reduced_motion(reduced);
                cx.set_reduce_motion(reduced);
                cx.notify();
            })))
            .into_any_element()
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // gpui-kit's inputs take caret / selection colors from its own theme: keep it on Lumen's
        // (white caret in dark mode). Only written on change; carets observe this global.
        let (text, accent) = (theme(cx).text, theme(cx).accent);
        if gpui_kit::base::Theme::global(cx).tokens.colors.foreground != text {
            let base = gpui_kit::base::Theme::global_mut(cx);
            base.tokens.colors.foreground = text;
            base.tokens.colors.selection = accent.opacity(0.35);
        }
        let me = crate::classic::data::user(cx, 0).username.to_string();
        if me != "you" && !me.is_empty() {
            crate::classic::settings::remember_account(&crate::classic::settings::account(), &me);
        }
        if self._activity.is_none() {
            self.start_activity_watch(window, cx);
        }
        if self._health.is_none() {
            self.start_health_watch(cx);
        }
        if self._update.is_none() {
            self.start_update_watch(cx);
        }
        if self.health != net::health::Health::Online {
            self.banner_kind = self.health;
        }
        self.banner.animate_to(if self.health != net::health::Health::Online { 1.0 } else { 0.0 });
        self.panel_p.animate_to(if self.panel.is_some() { 1.0 } else { 0.0 });
        self.expand.animate_to(if self.nav_hover && self.panel.is_none() { 1.0 } else { 0.0 });
        self.more_p.animate_to(if self.more_open { 1.0 } else { 0.0 });
        self.shortcuts_p.animate_to(if self.shortcuts { 1.0 } else { 0.0 });
        let moving = self.appear.tick() | self.banner.tick() | self.expand.tick() | self.panel_p.tick() | self.more_p.tick() | self.tip_p.tick() | self.shortcuts_p.tick();
        if self.tip_p.is_settled() && self.tip_p.value() == 0.0 {
            self.tip_shown = None;
        }
        motion::drive(window, moving);
        let panel_p = self.panel_p.value();
        let t = theme(cx).clone();
        let appear = self.appear.value();
        let banner_h = self.banner.value().clamp(0., 1.);
        let banner = self.status_banner(banner_h, cx);
        let screen = self.screen(window, cx);
        if self.palette.as_ref().is_some_and(|p| p.read(cx).is_closed()) {
            self.palette = None;
        }
        if self.post_view.as_ref().is_some_and(|p| p.read(cx).is_closed()) {
            self.post_view = None;
        }
        if self.edit_profile.as_ref().is_some_and(|m| m.read(cx).is_closed()) {
            self.edit_profile = None;
        }
        if self.archive.as_ref().is_some_and(|m| m.read(cx).is_closed()) {
            self.archive = None;
        }
        if self.media_view.as_ref().is_some_and(|m| m.read(cx).is_closed()) {
            self.media_view = None;
            window.focus(&self.focus, cx);
        }
        let story_done = self.story.as_ref().is_some_and(|s| s.read(cx).is_closed());
        if story_done {
            self.story = None;
            window.focus(&self.focus, cx);
        }
        self.sync_layer(window, cx);
        div()
            .id("root")
            .key_context("Lumen")
            // Window-wide text selection (messages, comments); must be the root's first child.
            .child(gpui_kit::base::TextSelectionLayer)
            .child(crate::classic::smooth_scroll::hook())
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .font_family(ui::font())
            .text_color(t.text)
            .bg(t.bg_window)
            .on_action(cx.listener(|this, _: &TogglePalette, w, cx| this.toggle_palette(w, cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, w, cx| this.set_zoom(ui::zoom::step(1), w, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, w, cx| this.set_zoom(ui::zoom::step(-1), w, cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, w, cx| this.set_zoom(1.0, w, cx)))
            .on_action(cx.listener(|this, _: &RefreshFeed, _, cx| {
                if this.section == Section::Home {
                    this.feed.update(cx, |f, cx| f.refresh(cx));
                }
            }))
            .on_action(cx.listener(|this, _: &Dismiss, w, cx| this.dismiss(w, cx)))
            .on_mouse_down(MouseButton::Navigate(gpui_kit::NavigationDirection::Back), cx.listener(|this, _, w, cx| this.history(false, w, cx)))
            .on_mouse_down(MouseButton::Navigate(gpui_kit::NavigationDirection::Forward), cx.listener(|this, _, w, cx| this.history(true, w, cx)))
            .on_action(cx.listener(|this, _: &NavNext, _, cx| this.nav(NavKey::Next, cx)))
            .on_action(cx.listener(|this, _: &NavPrev, _, cx| this.nav(NavKey::Prev, cx)))
            .on_action(cx.listener(|this, _: &NavUp, _, cx| this.nav(NavKey::Up, cx)))
            .on_action(cx.listener(|this, _: &NavDown, _, cx| this.nav(NavKey::Down, cx)))
            .on_action(cx.listener(|this, _: &NavLeft, _, cx| this.nav(NavKey::Left, cx)))
            .on_action(cx.listener(|this, _: &NavRight, _, cx| this.nav(NavKey::Right, cx)))
            .on_action(cx.listener(|this, _: &NavLike, _, cx| this.nav(NavKey::Like, cx)))
            .on_action(cx.listener(|this, _: &NavSave, _, cx| this.nav(NavKey::Save, cx)))
            .on_action(cx.listener(|this, _: &NavOpen, _, cx| this.nav(NavKey::Open, cx)))
            .on_action(cx.listener(|this, _: &NavMute, _, cx| this.nav(NavKey::Mute, cx)))
            .on_action(cx.listener(|this, _: &NavPlay, _, cx| this.nav(NavKey::Play, cx)))
            .on_action(cx.listener(|this, _: &OpenSearch, w, cx| this.set_panel(Some(Panel::Search), w, cx)))
            .on_action(cx.listener(|this, _: &OpenNotifications, w, cx| this.set_panel(Some(Panel::Notifications), w, cx)))
            .on_action(cx.listener(|this, _: &ShowShortcuts, _, cx| {
                this.shortcuts = !this.shortcuts;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleSlowMotion, _, cx| {
                this.slow_motion = !this.slow_motion;
                motion::set_time_scale(if this.slow_motion { 0.2 } else { 1.0 });
                cx.notify();
            }))
            .on_action(|_: &ToggleFrameOverlay, w, _| {
                let next = if w.debug_frame_overlay_mode() == DebugFrameOverlayMode::Hidden {
                    DebugFrameOverlayMode::Full
                } else {
                    DebugFrameOverlayMode::Hidden
                };
                w.set_debug_frame_overlay_mode(next);
                w.refresh();
            })
            .on_action(cx.listener(|_, _: &ToggleTheme, w, cx| {
                // Flipping saves an explicit choice (it stops following Windows).
                let mut a = *cx.global::<ui::Appearance>();
                a.pref = if theme(cx).mode == ui::Mode::Dark { ui::Pref::Light } else { ui::Pref::Dark };
                crate::classic::settings::set_str("theme", a.pref.key());
                crate::classic::set_appearance(a, cx);
                w.refresh();
            }))
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .when(!self.embedded, |d| d.child(self.title_bar(window, cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_row()
                            // The nav itself is an overlay (below); this reserves its slot, so a panel collapsing it never moves the content.
                            .when(!self.embedded, |d| d.child(div().w(px(sidebar_w(window))).flex_shrink_0()))
                            .child(
                                // Content panel: Win11-style inset sheet with a rounded top-left corner.
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    // Embedded, the new shell draws the card (or none, for Messages' own columns).
                                    .when(!self.embedded, |d| d.bg(t.bg_app).rounded_tl(radius::LG).border_t_1().border_l_1().border_color(t.border_subtle))
                                    .overflow_hidden()
                                    .relative()
                                    .child(
                                        // Pushed down by the banner, so nothing sits under it.
                                        div()
                                            .absolute()
                                            .left_0()
                                            .right_0()
                                            .bottom_0()
                                            .top(px((1.0 - appear) * 8.0 + banner_h * BANNER_H))
                                            .opacity(appear)
                                            .child(screen),
                                    )
                                    .children(banner)
                                    .when(self.section == Section::Home && !self.embedded, |d| d.child(self.messages_pill(window, cx))),
                            ),
                    ),
            )
            // Click-outside catcher for the side panel and the More menu (below the nav, which stays clickable).
            .when(self.panel.is_some() || self.more_open, |d| {
                d.child(
                    div().id("dismiss-catcher").absolute().top(px(TITLE_H)).bottom_0().left_0().right_0().occlude().on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.more_open = false;
                            this.set_panel(None, window, cx);
                        }),
                    ),
                )
            })
            // Side panel slides out from behind the nav; the clip keeps it from showing through a translucent nav.
            .when(panel_p > 0.001, |d| {
                let content: AnyElement = match self.panel_shown {
                    Panel::Search => self.search.clone().into_any_element(),
                    Panel::Notifications => crate::classic::panels::notifications(window, cx).into_any_element(),
                };
                d.child(
                    div().absolute().top(px(TITLE_H)).bottom_0().left(px(SIDEBAR_W)).right_0().overflow_hidden().child(
                        div()
                            .id("side-panel")
                            .track_focus(&AppView::layer_fh(window, cx, if self.panel_shown == Panel::Search { "search" } else { "notifs" }))
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(-PANEL_W * (1. - panel_p)))
                            .w(px(PANEL_W))
                            .opacity(panel_p.min(1.))
                            .bg(t.surface1)
                            .rounded_tr(radius::XL)
                            .rounded_br(radius::XL)
                            .border_1()
                            .border_color(t.border_subtle)
                            .shadow(vec![BoxShadow::new(px(4.), px(0.), t.shadow_drop[1]).blur_radius(px(24.))])
                            .overflow_hidden()
                            .occlude()
                            .child(content),
                    ),
                )
            })
            .when(!self.embedded, |d| d.child(self.sidebar(window, cx)).children(self.nav_tooltip(window, cx)))
            .when(self.more_p.value() > 0.001 && !self.embedded, |d| d.child(self.more_menu(window, cx)))
            // Entity views size from their parent; give each overlay a full-window box.
            .child(full_window(div().absolute().inset_0().child(self.toasts.clone()), window))
            // Each modal is a focus trap: Tab cycles inside it instead of reaching the page behind.
            .when_some(self.archive.clone(), |d, m| d.child(trapped("archive", m, window, cx)))
            .when_some(self.story.clone(), |d, s| d.child(trapped("story", s, window, cx)))
            .when_some(self.post_view.clone(), |d, p| d.child(trapped("post", p, window, cx)))
            .when_some(self.media_view.clone(), |d, m| d.child(trapped("media", m, window, cx)))
            .when_some(self.edit_profile.clone(), |d, m| d.child(trapped("edit", m, window, cx)))
            .children(self.accounts_dialog(window, cx).map(|el| trapped("accounts", el, window, cx)))
            .when_some(self.palette.clone(), |d, p| d.child(trapped("palette", p, window, cx)))
            .children(self.shortcuts_dialog(cx).map(|el| trapped("shortcuts", el, window, cx)))
            .children(self.update_dialog(window, cx).map(|el| trapped("update", el, window, cx)))
            .when_some(self.onboard, |d, step| d.child(trapped("onboard", crate::classic::onboarding::view(step, window, cx), window, cx)))
            // A call stays reachable everywhere: the strip unless its chat's panel is on screen.
            .children({
                let call_thread = cx.try_global::<crate::classic::call::Call>().and_then(|c| c.thread);
                let panel_shown = self.section == Section::Messages && call_thread.is_some() && self.messages.read(cx).open_thread_id() == call_thread;
                (!panel_shown).then(|| crate::classic::call::strip(false, window, cx)).flatten().map(|s| div().absolute().bottom(px(16.)).left(px(if self.embedded { 16. } else { SIDEBAR_W + 16. })).child(s))
            })
            .children(crate::classic::call::ring_card(window, cx).map(|c| full_window(c, window)))
            .child(full_window(div().absolute().inset_0().child(self.ctx_menu.clone()), window))
            // Above everything, like the browser's autoscroll marker.
            .children(crate::classic::smooth_scroll::indicator(window, cx))
    }
}

/// Run the downloaded installer and quit; it installs over this copy and starts the new one.
pub(crate) fn restart_to_update(setup: &std::path::Path, cx: &mut gpui_kit::App) {
    if cx.try_global::<crate::classic::call::Call>().is_some_and(|c| c.thread.is_some()) {
        return toast(cx, "Finish your call first", "taqueria restarts to update.", 2);
    }
    match net::update::apply(setup) {
        Ok(()) => cx.quit(),
        Err(e) => toast(cx, "Couldn't start the update", e.to_string(), 3),
    }
}

/// Full-window box that traps Tab inside itself (see `Shell::sync_layer`).
fn trapped(key: &'static str, child: impl IntoElement, window: &mut Window, cx: &mut gpui_kit::App) -> AnyElement {
    use gpui_kit::base::FocusTrapElement as _;
    let el = div().absolute().inset_0().focus_trap(key, &AppView::layer_fh(window, cx, key)).child(child);
    full_window(el, window)
}

/// Hosted inside the new shell's page card, classic's full-window layers (viewers, dialogs,
/// onboarding, toasts) are lifted back over the whole window, where they were drawn before.
pub(crate) fn full_window(el: impl IntoElement, window: &Window) -> AnyElement {
    if !ui::ink::theme::hosting() {
        return el.into_any_element();
    }
    let v = window.viewport_size();
    gpui_kit::deferred(gpui_kit::anchored().position(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(0.))).child(div().w(v.width).h(v.height).relative().child(el))).with_priority(2).into_any_element()
}

/// Keep the window frame dark in dark mode and light in light mode, whatever the system uses.
fn sync_frame(cx: &gpui_kit::App) {
    net::tray::set_dark_frame(theme(cx).mode == ui::Mode::Dark);
}
