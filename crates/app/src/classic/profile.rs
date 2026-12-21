//! A profile, yours (user 0) or anyone's (INSTAGRAM_PARITY §5): header, highlights, icon tabs,
//! 3:4 grid with hover counts, empty states and footer. Data comes from `DataSource::profile`,
//! loaded per visit. Tab, bio and the followers/following list live in the `ProfileUi` global:
//! GPUI keyed state is dropped as soon as the profile isn't rendered, so it can't remember visits.

use std::{collections::HashMap, sync::Arc};

use ui::px;
use mock::Post;
use gpui_kit::AnyElement;
use gpui_kit::{
    App, AppContext as _, Bounds, ElementId, Entity, FocusHandle, ScrollHandle, Subscription, Task, FontWeight, Global, InteractiveElement, IntoElement, MouseButton, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled, Window, anchored, deferred, div, point, prelude::FluentBuilder, size,
    base::input::{Input, InputEvent, InputState},
};
use ui::{IconButton, Pressable, Type, TypeExt, icon, radius, skeleton, story_ring, theme};

use crate::classic::{
    data::{Data, ProfileData, user},
    widgets::{photo, user_avatar},
};

const HEADER_W: f32 = 680.;
const GRID_MAX_W: f32 = 935.;
const BIO_CUT: usize = 64;
/// (outline icon, active icon). Reposts has no filled form, so it stays outlined.
const TABS: [(&str, &str); 4] = [("grid-3x3", "grid-3x3-fill"), ("bookmark", "bookmark-fill"), ("repeat-2", "repeat-2"), ("square-user", "square-user-fill")];

#[derive(Default, Clone, Copy)]
struct ProfileState {
    tab: usize,
    /// Tab we came from, so new content slides in from that side.
    from: usize,
    bio_open: bool,
}

/// The followers / following modal.
struct PeopleList {
    owner: u64,
    followers: bool,
    open: bool,
    /// `None` while loading.
    ids: Option<Vec<u64>>,
    /// Cursor of the next page; `None` once everything is loaded.
    next: Option<String>,
    loading_more: bool,
    query: String,
    /// Bumped on every new search so late pages of an older one are dropped.
    generation: u64,
    input: Entity<InputState>,
    scroll: ScrollHandle,
    _sub: Subscription,
    _debounce: Option<Task<()>>,
}

/// Per-user profile UI state for the whole run, plus the open people list.
#[derive(Default)]
struct ProfileUi {
    users: HashMap<u64, ProfileState>,
    list: Option<PeopleList>,
    focus: Option<FocusHandle>,
    /// (user, tab) → Saved / Reposts / Tagged posts (a saved collection: tab 1000 + index);
    /// `None` while loading.
    tabs: HashMap<(u64, usize), Option<Vec<Post>>>,
    /// Where each grid continues: (user, tab) → next page's cursor, `None` once it's all loaded.
    /// Posts (tab 0) keep their extra pages in `more` (the first page lives in the profile).
    next: HashMap<(u64, usize), Option<String>>,
    more: HashMap<(u64, usize), Vec<Post>>,
    loading_more: std::collections::HashSet<(u64, usize)>,
    /// Why a tab came back empty (offline, logged out…); "Try again" clears it and the tab.
    tab_fails: HashMap<(u64, usize), String>,
    /// Your saved collections (`None` until loaded).
    collections: Option<Vec<crate::classic::data::SavedCollection>>,
    /// Saved tab: the collection picked (index into `collections`).
    saved_pick: Option<usize>,
    /// Bumped to reload every profile (after editing yours).
    epoch: u64,
    /// The profile's grid as drawn last frame, keyed (user, tab): what the arrow keys walk.
    grid: Option<((u64, usize), Arc<Vec<Post>>)>,
    /// Arrow-key highlight: the grid key and the tile in it.
    sel: Option<((u64, usize), usize)>,
    /// Bumped per arrow press (keys the highlighted tile's rect tracker).
    sel_seq: u64,
    /// Columns of the grid on screen (arrow keys step a row by this).
    grid_cols: usize,
    /// Scroll glide bringing the highlighted tile into view.
    reveal: Option<Reveal>,
    /// The profile page's scroll position.
    scroll: ScrollHandle,
}
impl Global for ProfileUi {}

struct Reveal {
    spring: motion::Animated<f32>,
    applied: f32,
    t0: std::time::Instant,
}

/// Glide the profile's scroll so the highlighted tile (`rect`, last painted) is fully on screen.
/// Re-measured every frame; ends when it fits, or after 900 ms.
fn reveal(rect: Option<Bounds<gpui_kit::Pixels>>, window: &mut Window, cx: &mut App) {
    let ui = cx.default_global::<ProfileUi>();
    let handle = ui.scroll.clone();
    let Some(r) = ui.reveal.as_mut() else { return };
    let mut done = r.t0.elapsed() > std::time::Duration::from_millis(900);
    if let Some(b) = rect {
        let top = px(crate::classic::shell::TITLE_H + 12.);
        let bottom = window.viewport_size().height - px(12.);
        let want = if b.top() < top {
            (b.top() - top).as_f32()
        } else if b.bottom() > bottom {
            (b.bottom() - bottom).as_f32()
        } else {
            0.
        };
        if (r.applied + want - r.spring.target()).abs() > 0.5 {
            r.spring.animate_to(r.applied + want);
        }
        let still = r.spring.tick();
        let o = handle.offset();
        let y = (o.y.as_f32() - (r.spring.value() - r.applied)).clamp(-handle.max_offset().y.as_f32(), 0.);
        handle.set_offset(point(o.x, gpui_kit::px(y)));
        r.applied = r.spring.value();
        done |= !still;
    }
    if done {
        ui.reveal = None;
    }
    motion::drive(window, !done);
}

/// A post grid's (columns, tile width, tile height, grid width) for `avail` layout px. Classic:
/// `classic_cols` columns of 3:4 tiles up to `classic_max`; the new look (DESIGN.md 3.3): it fills
/// the page, 180 px tiles at least, 3 to 6 columns, square, 2 px apart.
pub(crate) fn grid_dims(avail: f32, classic_cols: usize, classic_max: f32) -> (usize, f32, f32, f32) {
    if ui::ink::theme::hosting() {
        let grid_w = (avail - 32.).max(300.);
        let cols = ((grid_w / 180.).floor() as usize).clamp(3, 6);
        let tile = ((grid_w - (cols - 1) as f32 * grid_gap()) / cols as f32).floor();
        return (cols, tile, tile, cols as f32 * tile + (cols - 1) as f32 * grid_gap());
    }
    let grid_w = avail.clamp(300., classic_max);
    let tile_w = ((grid_w - (classic_cols - 1) as f32) / classic_cols as f32).floor();
    (classic_cols, tile_w, (tile_w * 4. / 3.).floor(), grid_w)
}

fn grid_gap() -> f32 {
    if ui::ink::theme::hosting() { 4. } else { 1. }
}

/// Arrow keys / Enter on the profile's post grid. False: no grid on screen, or not
/// a key for it.
pub fn nav(k: crate::classic::shell::NavKey, cx: &mut App) -> bool {
    use crate::classic::shell::NavKey::*;
    let ui = cx.default_global::<ProfileUi>();
    let Some((key, posts)) = ui.grid.clone().filter(|(_, p)| !p.is_empty()) else { return false };
    let n = posts.len();
    let cols = ui.grid_cols.max(1);
    let cur = ui.sel.filter(|(k, _)| *k == key).map(|(_, i)| i);
    let to = match (k, cur) {
        (Open, Some(i)) => {
            crate::classic::shell::open_post_in(cx, posts, i);
            return true;
        }
        (Left, Some(i)) => i.saturating_sub(1),
        (Right, Some(i)) => (i + 1).min(n - 1),
        (Up, Some(i)) if i >= cols => i - cols,
        (Down, Some(i)) if i / cols < (n - 1) / cols => (i + cols).min(n - 1),
        (Up | Down, Some(i)) => i,
        (Left | Right | Up | Down, None) => 0,
        _ => return false,
    };
    ui.sel = Some((key, to));
    ui.sel_seq += 1;
    ui.reveal = Some(Reveal { spring: motion::Animated::new(0.0, motion::Spring::SMOOTH), applied: 0., t0: std::time::Instant::now() });
    cx.refresh_windows();
    true
}

fn state_of(user: u64, cx: &mut App) -> ProfileState {
    cx.default_global::<ProfileUi>().users.get(&user).copied().unwrap_or_default()
}

fn update_state(user: u64, cx: &mut App, f: impl FnOnce(&mut ProfileState)) {
    f(cx.default_global::<ProfileUi>().users.entry(user).or_default());
    cx.refresh_windows();
}

/// Your own profile opens on the Saved tab (More menu).
pub fn show_saved_tab(cx: &mut App) {
    update_state(0, cx, |s| {
        s.from = s.tab;
        s.tab = 1;
    });
}

fn list_focus(cx: &mut App) -> FocusHandle {
    if let Some(f) = &cx.default_global::<ProfileUi>().focus {
        return f.clone();
    }
    let f = cx.focus_handle();
    cx.default_global::<ProfileUi>().focus = Some(f.clone());
    f
}

fn open_list(owner: u64, followers: bool, window: &mut Window, cx: &mut App) {
    let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
    let sub = cx.subscribe(&input, |input, ev: &InputEvent, cx| {
        if matches!(ev, InputEvent::Change) {
            let q = input.read(cx).value().to_string();
            set_query(q, cx);
        }
    });
    cx.default_global::<ProfileUi>().list = Some(PeopleList {
        owner,
        followers,
        open: true,
        ids: None,
        next: None,
        loading_more: false,
        query: String::new(),
        generation: 0,
        input: input.clone(),
        scroll: ScrollHandle::new(),
        _sub: sub,
        _debounce: None,
    });
    input.update(cx, |i, cx| i.focus(window, cx));
    load_page(0, String::new(), None, cx);
}

/// Fetch a page (the first one when `cursor` is `None`) and add it to the list on screen,
/// unless the list was closed or searched again meanwhile.
fn load_page(generation: u64, query: String, cursor: Option<String>, cx: &mut App) {
    let Some((owner, followers)) = cx.default_global::<ProfileUi>().list.as_ref().map(|l| (l.owner, l.followers)) else { return };
    let source = cx.global::<Data>().0.clone();
    cx.spawn(async move |cx| {
        let (ids, next) = cx.background_executor().spawn(async move { source.follow_page(owner, followers, &query, cursor.as_deref()) }).await;
        let _ = cx.update(|cx| {
            crate::classic::data::refresh_users(cx);
            if let Some(l) = cx.default_global::<ProfileUi>().list.as_mut().filter(|l| l.open && l.owner == owner && l.followers == followers && l.generation == generation) {
                match l.ids.as_mut() {
                    Some(have) if l.loading_more => have.extend(ids.into_iter().filter(|id| !have.contains(id)).collect::<Vec<_>>()),
                    _ => l.ids = Some(ids),
                }
                l.next = next;
                l.loading_more = false;
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

/// A new search: start over from the first page, ~250 ms after the last keystroke.
fn set_query(query: String, cx: &mut App) {
    let Some(l) = cx.default_global::<ProfileUi>().list.as_mut() else { return };
    if l.query.trim() == query.trim() {
        return;
    }
    l.query = query.clone();
    l.generation += 1;
    l.ids = None;
    l.next = None;
    l.loading_more = false;
    let generation = l.generation;
    let task = cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(250)).await;
        let _ = cx.update(|cx| load_page(generation, query, None, cx));
    });
    if let Some(l) = cx.default_global::<ProfileUi>().list.as_mut() {
        l._debounce = Some(task);
    }
    cx.refresh_windows();
}

/// Near the end of what's loaded: fetch the next page, once.
fn load_more(cx: &mut App) {
    let Some(l) = cx.default_global::<ProfileUi>().list.as_mut() else { return };
    let Some(cursor) = l.next.clone().filter(|_| l.ids.is_some() && !l.loading_more) else { return };
    l.loading_more = true;
    let (generation, query) = (l.generation, l.query.clone());
    load_page(generation, query, Some(cursor), cx);
}

fn close_list(cx: &mut App) {
    if let Some(l) = cx.default_global::<ProfileUi>().list.as_mut() {
        l.open = false;
    }
    cx.refresh_windows();
}

/// Their conversation, or a toast when there's none.
pub(crate) fn message(user: u64, cx: &mut App) {
    let source = cx.global::<Data>().0.clone();
    cx.spawn(async move |cx| {
        let thread = cx.background_executor().spawn(async move { source.thread_for_user(user) }).await;
        let _ = cx.update(|cx| match thread {
            Some(t) => crate::classic::shell::open_thread(cx, t),
            None => crate::classic::shell::toast(cx, "No conversation yet", "Start one from Messages.", 2),
        });
    })
    .detach();
}

/// A grid of posts in `cols` columns (`grid_dims` picks them): profile tabs, Explore, hashtag and
/// place pages; a tile opens the post.
pub(crate) fn post_grid_cols(prefix: &'static str, posts: &[Post], cols: usize, tile_w: f32, tile_h: f32, window: &mut Window, cx: &mut App) -> AnyElement {
    post_grid_sel(prefix, posts, cols, tile_w, tile_h, None, window, cx)
}

/// `post_grid_cols`, opening posts with the whole grid as Left / Right neighbours. With `focus` (this is
/// the profile's own grid, keyed by (user, tab)) the arrow-key highlight shows and is kept in view.
fn post_grid_sel(prefix: &'static str, posts: &[Post], cols: usize, tile_w: f32, tile_h: f32, focus: Option<(u64, usize)>, window: &mut Window, cx: &mut App) -> AnyElement {
    let list = Arc::new(posts.to_vec());
    let ui_state = cx.default_global::<ProfileUi>();
    let sel = focus.and_then(|key| {
        ui_state.grid = Some((key, list.clone()));
        ui_state.sel.filter(|(k, _)| *k == key).map(|(_, i)| i).filter(|&i| i < posts.len())
    });
    let seq = ui_state.sel_seq;
    // Fresh rect cell per selection, so a stale one from an earlier visit to this tile can't end the scroll early.
    let mut tracker = sel.map(|_| {
        let (cell, el) = crate::classic::media_view::track(ElementId::NamedInteger("profile-sel".into(), seq), window, cx);
        reveal(cell.get(), window, cx);
        el
    });
            div()
                .w(px(cols as f32 * tile_w + (cols - 1) as f32 * grid_gap()))
                .flex()
                .flex_row()
                .flex_wrap()
                // New interface: a row that isn't full (2 posts, the last few) sits in the middle.
                .when(ui::ink::theme::hosting(), |d| d.justify_center())
                .gap(px(grid_gap()))
                .children(posts.iter().enumerate().map(|(i, post)| {
                    let id = ElementId::NamedInteger(prefix.into(), post.id);
                    // Shared press/hover springs: the overlay fades instead of popping.
                    let (press, _, hover) = ui::use_press(&id, window, cx);
                    let focused = if focus.is_some() { crate::classic::widgets::spring_to(ElementId::NamedInteger(format!("{prefix}-sel").into(), post.id), 0., if sel == Some(i) { 1. } else { 0. }, motion::Spring::SNAPPY, true, window, cx) } else { 0. };
                    let tile = div().id(id).relative().cursor_pointer().on_mouse_down(gpui_kit::MouseButton::Right, {
                        let post = post.clone();
                        move |e, _, cx| crate::classic::ctxmenu::post_menu(cx, e.position, &post)
                    }).on_click({
                        let list = list.clone();
                        move |_, _, cx| crate::classic::shell::open_post_in(cx, list.clone(), i)
                    });
                ui::press_handlers(tile, &press, true)
                        .active(|s| s.opacity(0.88))
                        .child(photo(ElementId::NamedInteger(format!("{prefix}-photo").into(), post.id), post.image_seed, tile_w, tile_h))
                        .children(if sel == Some(i) { tracker.take() } else { None })
                        // Instagram's corner badge: reel, or several photos.
                        .when_some(if post.video.is_some() { Some("clapperboard-fill") } else if post.slides.len() > 1 { Some("copy") } else { None }, |d, glyph| {
                            d.child(div().absolute().top(px(10.)).right(px(10.)).child(icon(glyph, 20., gpui_kit::white())))
                        })
                        .when(focused > 0.01, |d| d.child(div().absolute().inset_0().border_2().border_color(gpui_kit::white()).opacity(focused * 0.9)))
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .bg(gpui_kit::hsla(0., 0., 0., 0.7))
                                .opacity(hover.max(focused))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .gap_6()
                                .type_style(Type::BodyStrong)
                                .text_color(gpui_kit::white())
                                .child(div().flex().flex_row().items_center().gap_2().child(icon("heart-fill", 20., gpui_kit::white())).child(mock::compact_count(post.likes)))
                                .child(div().flex().flex_row().items_center().gap_2().child(icon("message-circle-fill", 20., gpui_kit::white())).child(mock::compact_count(post.comments))),
                        )
                }))
                .into_any_element()
}

/// Saved tab: "All posts" and one chip per collection (none shown when you have no collections).
fn saved_collections(cx: &mut App) -> Option<gpui_kit::AnyElement> {
    if cx.default_global::<ProfileUi>().collections.is_none() {
        cx.default_global::<ProfileUi>().collections = Some(Vec::new());
        let source = cx.global::<Data>().0.clone();
        cx.spawn(async move |cx| {
            let cols = cx.background_executor().spawn(async move { source.collections() }).await;
            let _ = cx.update(|cx| {
                cx.default_global::<ProfileUi>().collections = Some(cols);
                cx.refresh_windows();
            });
        })
        .detach();
    }
    let ui = cx.default_global::<ProfileUi>();
    let cols = ui.collections.clone().unwrap_or_default();
    if cols.is_empty() {
        return None;
    }
    let pick = ui.saved_pick;
    let t = theme(cx).clone();
    let chip = |id: gpui_kit::ElementId, label: String, on: bool, value: Option<usize>| {
        div()
            .id(id)
            .px_3()
            .py_1()
            .rounded(radius::FULL)
            .bg(if on { t.text } else { t.surface2 })
            .text_color(if on { t.bg_app } else { t.text })
            .type_style(Type::CalloutStrong)
            .cursor_pointer()
            .on_click(move |_, _, cx| {
                cx.default_global::<ProfileUi>().saved_pick = value;
                cx.refresh_windows();
            })
            .child(label)
    };
    Some(
        div()
            .py_3()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_2()
            .child(chip(ElementId::Name("saved-all".into()), "All posts".into(), pick.is_none(), None))
            .children(cols.iter().enumerate().map(|(i, c)| chip(ElementId::NamedInteger("saved-col".into(), i as u64), c.name.clone(), pick == Some(i), Some(i))))
            .into_any_element(),
    )
}

/// Scrolled near the bottom of a grid that continues: fetch its next page, once at a time, and
/// append it (Posts to `more`, Reposts / Tagged to their cached tab).
fn grid_more(user: u64, tab: usize, cx: &mut App) {
    let ui = cx.default_global::<ProfileUi>();
    let Some(Some(cursor)) = ui.next.get(&(user, tab)).cloned() else { return };
    if !ui.loading_more.insert((user, tab)) {
        return;
    }
    let source = cx.global::<Data>().0.clone();
    cx.spawn(async move |cx| {
        let (posts, next) = cx.background_executor().spawn(async move { source.grid_page(user, tab, Some(&cursor)) }).await;
        let _ = cx.update(|cx| {
            crate::classic::data::refresh_users(cx);
            let ui = cx.default_global::<ProfileUi>();
            ui.loading_more.remove(&(user, tab));
            // A failed page leaves the cursor, so scrolling tries it again.
            if posts.is_empty() && next.is_some() {
                return;
            }
            ui.next.insert((user, tab), next);
            match tab {
                0 => ui.more.entry((user, 0)).or_default().extend(posts),
                _ => {
                    if let Some(Some(list)) = ui.tabs.get_mut(&(user, tab)) {
                        list.extend(posts);
                    }
                }
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

/// Posts of the Reposts (2) or Tagged (3) tab: cached, else `None` while a load starts.
fn tab_posts(user: u64, tab: usize, cx: &mut App) -> Option<Vec<Post>> {
    if let Some(cached) = cx.default_global::<ProfileUi>().tabs.get(&(user, tab)) {
        return cached.clone();
    }
    cx.default_global::<ProfileUi>().tabs.insert((user, tab), None);
    let source = cx.global::<Data>().0.clone();
    cx.spawn(async move |cx| {
        let ((posts, next), err) = cx
            .background_executor()
            .spawn(async move {
                net::health::track(|| match tab {
                    1 => (source.saved(None), None),
                    2 | 3 => source.grid_page(user, tab, None),
                    _ => {
                        // A saved collection (1000 + index).
                        let cols = source.collections();
                        (cols.get(tab - 1000).map(|c| source.saved(Some(&c.id))).unwrap_or_default(), None)
                    }
                })
            })
            .await;
        let _ = cx.update(|cx| {
            crate::classic::data::refresh_users(cx);
            cx.default_global::<ProfileUi>().next.insert((user, tab), next);
            if let Some(why) = err.filter(|_| posts.is_empty()) {
                cx.default_global::<ProfileUi>().tab_fails.insert((user, tab), why);
            }
            cx.default_global::<ProfileUi>().tabs.insert((user, tab), Some(posts));
            cx.refresh_windows();
        });
    })
    .detach();
    None
}

pub fn profile(user: u64, _: &mut Window, _: &mut App) -> impl IntoElement {
    Profile { user }
}

/// RenderOnce so the keyed state is read inside element layout.
#[derive(IntoElement)]
struct Profile {
    user: u64,
}

/// Load `user`'s profile once per run (keyed by user), then re-render.
/// `user`'s current story, fetched once per visit (`None` while loading or when there's none).
fn profile_story(user: u64, window: &mut Window, cx: &mut App) -> Option<mock::Story> {
    let epoch = cx.default_global::<ProfileUi>().epoch;
    let state = window.use_keyed_state(ElementId::NamedInteger("profile-story".into(), user ^ (epoch << 48)), cx, |_, _| (false, None::<mock::Story>));
    if !state.read(cx).0 {
        state.update(cx, |s, _| s.0 = true);
        let source = cx.global::<Data>().0.clone();
        let state = state.clone();
        cx.spawn(async move |cx| {
            let story = cx.background_executor().spawn(async move { source.story_of(user) }).await;
            let _ = cx.update(|cx| {
                state.update(cx, |s, cx| {
                    s.1 = story;
                    cx.notify();
                });
                cx.refresh_windows();
            });
        })
        .detach();
    }
    state.read(cx).1.clone()
}

/// Load profiles again (after you edited yours).
pub fn reload(cx: &mut App) {
    let ui = cx.default_global::<ProfileUi>();
    ui.epoch += 1;
    ui.tabs.clear();
    ui.tab_fails.clear();
    ui.next.clear();
    ui.more.clear();
    ui.collections = None;
    cx.refresh_windows();
}

/// The profile, or why it didn't load. Retrying restarts the load.
fn load(user: u64, window: &mut Window, cx: &mut App) -> (Option<ProfileData>, Option<(String, Entity<bool>)>) {
    let epoch = cx.default_global::<ProfileUi>().epoch;
    let key = user ^ (epoch << 48);
    let data = window.use_keyed_state(ElementId::NamedInteger("profile-data".into(), key), cx, |_, _| None::<ProfileData>);
    let started = window.use_keyed_state(ElementId::NamedInteger("profile-started".into(), key), cx, |_, _| false);
    let failed = window.use_keyed_state(ElementId::NamedInteger("profile-failed".into(), key), cx, |_, _| None::<String>);
    if !*started.read(cx) {
        started.update(cx, |s, _| *s = true);
        failed.update(cx, |f, _| *f = None);
        let source = cx.global::<Data>().0.clone();
        let (data, failed) = (data.clone(), failed.clone());
        cx.spawn(async move |cx| {
            let (loaded, err) = cx.background_executor().spawn(async move { net::health::track(|| source.profile(user)) }).await;
            let _ = cx.update(|cx| {
                crate::classic::data::refresh_users(cx);
                failed.update(cx, |f, _| *f = err.filter(|_| loaded.is_none()));
                data.update(cx, |d, cx| {
                    *d = loaded;
                    cx.notify();
                });
                cx.refresh_windows();
            });
        })
        .detach();
    }
    let why = failed.read(cx).clone().map(|w| (w, started));
    (data.read(cx).clone(), why)
}

/// Open a highlight in the story viewer once its frames are loaded.
fn open_highlight(owner: u64, key: String, origin: Bounds<gpui_kit::Pixels>, cx: &mut App) {
    let source = cx.global::<Data>().0.clone();
    cx.spawn(async move |cx| {
        let frames = cx.background_executor().spawn(async move { source.highlight_frames(&key) }).await;
        if frames.is_empty() {
            return;
        }
        let _ = cx.update(|cx| {
            let (segments, videos) = frames.into_iter().unzip();
            let story = mock::Story { user: owner, seen: true, segments, videos, liked: Vec::new(), close: false };
            crate::classic::shell::open_story(cx, crate::classic::feed::OpenStory { segment: 0, stories: Arc::new(vec![story]), index: 0, origin, origins: vec![] });
        });
    })
    .detach();
}

impl RenderOnce for Profile {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Set again below only if a post grid is on screen this frame.
        cx.default_global::<ProfileUi>().grid = None;
        let t = theme(cx).clone();
        let own = self.user == 0;
        let (cols, tile_w, tile_h, grid_w) = grid_dims(crate::classic::shell::content_w(window) - 40., 3, GRID_MAX_W);
        cx.default_global::<ProfileUi>().grid_cols = cols;
        let (loaded, failed) = load(self.user, window, cx);
        let Some(p) = loaded else {
            let body = match failed {
                Some((why, started)) => ui::error_state(why, move |_, cx| started.update(cx, |s, cx| {
                    *s = false;
                    cx.notify();
                }), cx),
                // Skeleton header (after 150 ms) at the real header's size.
                None => crate::classic::widgets::slow_skeleton("profile-skel", window, cx, |cx| {
                    div()
                        .pt(px(56.))
                        .flex()
                        .flex_row()
                        .justify_center()
                        .gap(px(48.))
                        .child(skeleton(cx).size(px(150.)).rounded(radius::FULL))
                        .child(div().flex().flex_col().gap_4().pt(px(20.)).child(skeleton(cx).w(px(180.)).h(px(22.))).child(skeleton(cx).w(px(260.)).h(px(16.))).child(skeleton(cx).w(px(220.)).h(px(16.))))
                        .into_any_element()
                }),
            };
            return div().id("profile").size_full().child(body).into_any_element();
        };
        let u = user(cx, self.user).clone();
        let ProfileState { tab, from, bio_open } = state_of(self.user, cx);
        let me = self.user;
        let private = p.is_private;
        let following = crate::classic::data::is_following(cx, me, p.you_follow);
        let requested = !following && crate::classic::data::is_requested(cx, me, p.requested);
        // Private and not followed: Instagram shows only the header (no highlights, tabs or lists).
        let locked = p.is_private && !own && !following;
        // Your optimistic follow shows in their count too.
        let followers = (p.followers as i64 + following as i64 - p.you_follow as i64).max(0) as u64;

        let stat = |n: String, label: &'static str| {
            div()
                .flex()
                .flex_row()
                .gap_1()
                .type_style(Type::Body)
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(n))
                .child(div().text_color(t.text_secondary).child(label))
        };
        let big_button = |id: &'static str, label: &'static str, primary: bool| {
            Pressable::new(id)
                .radius(radius::LG)
                .fill(if primary { t.accent_fill } else { t.surface3 })
                .flex_1()
                .h(px(44.))
                .flex()
                .items_center()
                .justify_center()
                .child(div().relative().type_style(Type::BodyStrong).text_color(if primary { t.on_accent_fill } else { t.text }).child(label))
        };
        // Their current story: gradient ring, click plays it out of the avatar.
        let story = profile_story(self.user, window, cx);
        let seen_story = story.as_ref().is_some_and(|s| crate::classic::data::overrides(cx).seen_stories.contains(&s.user));
        let (avatar_rect, avatar_tracker) = crate::classic::media_view::track(ElementId::NamedInteger("profile-avatar-rect".into(), self.user), window, cx);
        // The new look's header: a 120 avatar in a header at most 760 wide (DESIGN.md 3.3).
        let ink = ui::ink::theme::hosting();
        let av = if ink { 120. } else { 150. };
        let avatar = match story {
            Some(st) => {
                let close = st.close;
                div()
                .id("profile-story")
                .relative()
                .cursor_pointer()
                .on_click(move |e, _, cx| {
                    let pos = e.position();
                    let origin = avatar_rect.get().unwrap_or_else(|| Bounds::new(point(pos.x - px(av / 2.), pos.y - px(av / 2.)), size(px(av), px(av))));
                    crate::classic::shell::open_story(cx, crate::classic::feed::OpenStory { segment: 0, stories: Arc::new(vec![st.clone()]), index: 0, origin, origins: vec![] });
                })
                .child(ui::story_ring_close(user_avatar(&u, av, window, cx), av, seen_story, close, theme(cx).bg_app, cx))
                .child(avatar_tracker)
                .into_any_element()
            }
            None => user_avatar(&u, av, window, cx).into_any_element(),
        };
        let who = self.user;
        let avatar = div().on_mouse_down(gpui_kit::MouseButton::Right, move |e, _, cx| crate::classic::ctxmenu::profile_menu(cx, e.position, who)).child(avatar).into_any_element();
        let bio = &p.bio;
        let long_bio = bio.chars().count() > BIO_CUT;
        let bio_text: String = if bio_open || !long_bio { bio.clone() } else { format!("{}…", bio.chars().take(BIO_CUT).collect::<String>().trim_end()) };
        let count = |n: u64| mock::compact_count(n.min(u32::MAX as u64) as u32);

        // Own: Edit profile / View archive. Others: Follow (or Following) / Message.
        let actions = if own {
            div()
                .flex()
                .flex_row()
                .gap_2()
                .child(big_button("edit-profile", "Edit profile", false).on_click(|_, _, cx| crate::classic::shell::open_edit_profile(cx)))
                .child(big_button("view-archive", "View archive", false).on_click(|_, _, cx| crate::classic::shell::open_archive(cx, false)))
        } else {
            div()
                .flex()
                .flex_row()
                .gap_2()
                .child(
                    big_button("profile-follow", if following { "Following" } else if requested { "Requested" } else { "Follow" }, !following && !requested)
                        .on_click(move |_, _, cx| crate::classic::data::set_following_hint(cx, me, !following && !requested, private)),
                )
                .child(big_button("profile-message", "Message", false).on_click(move |_, _, cx| message(me, cx)))
        };

        // Instagram's "<name> wants to follow you" bar over a requester's profile.
        let request = (!own && crate::classic::panels::wants_to_follow(cx, me)).then(|| {
            div()
                .w_full()
                .mb(px(24.))
                .pb(px(16.))
                .border_b_1()
                .border_color(t.border_subtle)
                .flex()
                .flex_col()
                .items_center()
                .gap_3()
                .child(div().flex().flex_row().items_center().gap_2().type_style(Type::Body).text_color(t.text).child(icon("user", 18., t.text)).child(format!("{} wants to follow you", u.username)))
                .child(crate::classic::panels::request_buttons(me, cx))
        });
        let header = div()
            .w(px(if ink { 760f32 } else { HEADER_W }.min(grid_w)))
            .flex()
            .flex_col()
            .children(request)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(48.))
                    .child(div().flex_shrink_0().child(avatar))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(div().type_style(Type::Title2).font_weight(FontWeight::BOLD).text_color(t.text).child(u.username.clone()))
                                    .when(p.verified, |d| d.child(icon("circle-check", 18., t.accent)))
                                    .child(IconButton::new("profile-settings", if own { "settings" } else { "ellipsis" }).side(24.).color(t.text).tooltip(if own { "Settings" } else { "More options" }).on_click(move |e, _, cx| {
                                        if own { crate::classic::shell::jump(cx, 5) } else { crate::classic::ctxmenu::profile_menu(cx, e.position(), who) }
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(32.))
                                    .child(stat(count(p.posts), "posts"))
                                    .child(div().id("profile-followers").when(!locked, |d| d.cursor_pointer().on_click(move |_, w, cx| open_list(me, true, w, cx))).child(stat(count(followers), "followers")))
                                    .child(div().id("profile-following").when(!locked, |d| d.cursor_pointer().on_click(move |_, w, cx| open_list(me, false, w, cx))).child(stat(count(p.following), "following"))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .type_style(Type::Body)
                                    .when(u.name != u.username, |d| d.child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(u.name.clone())))
                                    .when(!bio.is_empty(), |d| d.child(crate::classic::widgets::selectable(ElementId::NamedInteger("profile-bio".into(), self.user), bio_text, 0, t.text, Type::Body, cx)))
                                    .when(long_bio && !bio_open, |d| {
                                        d.child(
                                            div()
                                                .id("profile-bio-more")
                                                .cursor_pointer()
                                                .text_color(t.text_secondary)
                                                .child("more")
                                                .on_click(move |_, _, cx| update_state(me, cx, |s| s.bio_open = true)),
                                        )
                                    })
                                    .when_some(mutuals_line(&p.mutuals, p.mutual_count, cx), |d, line| {
                                        let faces = p.mutuals.iter().map(|&id| crate::classic::data::user(cx, id).clone()).collect::<Vec<_>>();
                                        d.child(
                                            div()
                                                .id("profile-mutuals")
                                                .mt_2()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_2()
                                                .cursor_pointer()
                                                .when(!locked, |d| d.on_click(move |_, w, cx| open_list(me, true, w, cx)))
                                                .child(div().flex().flex_row().children(faces.iter().enumerate().map(|(i, f)| div().when(i > 0, |d| d.ml(px(-6.))).child(user_avatar(f, 20., window, cx)))))
                                                .child(div().type_style(Type::Caption).text_color(t.text_secondary).child(line)),
                                        )
                                    }),
                            ),
                    ),
            )
            .child(actions.mt_6())
            // Highlights: yours start with "New"; each opens in the story viewer.
            .when((own || !p.highlights.is_empty()) && !locked, |d| {
                d.child(
                    div()
                        .id("profile-highlights")
                        .mt_10()
                        .flex()
                        .flex_row()
                        .gap_6()
                        .overflow_x_scroll().restrict_scroll_to_axis()
                        .when(own, |d| {
                            d.child(
                                div()
                                    .id("highlight-new")
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap_2()
                                    .cursor_pointer()
                                    .on_click(|_, _, cx| crate::classic::shell::open_archive(cx, true))
                                    .child(
                                        div()
                                            .size(px(77.))
                                            .rounded(radius::FULL)
                                            .border_1()
                                            .border_color(t.ring_seen)
                                            .p(px(3.))
                                            .child(div().size_full().rounded(radius::FULL).bg(t.surface2).flex().items_center().justify_center().child(icon("plus", 44., t.text_tertiary))),
                                    )
                                    .child(div().type_style(Type::Caption).text_color(t.text).child("New")),
                            )
                        })
                        .children(p.highlights.iter().enumerate().map(|(i, h)| {
                            let key = h.key.clone();
                            let owner = self.user;
                            let (rect, tracker) = crate::classic::media_view::track(ElementId::NamedInteger("highlight-rect".into(), i as u64), window, cx);
                            div()
                                .id(ElementId::NamedInteger("highlight".into(), i as u64))
                                .w(px(88.))
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap_2()
                                .cursor_pointer()
                                .on_click(move |e, _, cx| {
                                    // The cover's real rect (any zoom); the click point only before first paint.
                                    let pos = e.position();
                                    let origin = rect.get().unwrap_or_else(|| Bounds::new(point(pos.x - px(38.), pos.y - px(38.)), size(px(77.), px(77.))));
                                    open_highlight(owner, key.clone(), origin, cx);
                                })
                                .child(div().relative().child(story_ring(photo(ElementId::NamedInteger("highlight-cover".into(), h.cover), h.cover, 77., 77.).radius(radius::FULL), 77., true, cx)).child(tracker))
                                .child(div().w_full().flex().justify_center().type_style(Type::Caption).text_color(t.text).truncate().child(h.title.clone()))
                        })),
                )
            });

        // The underline slides between tabs; the tabs themselves are centred, ≤193 wide each.
        let tab_w = (grid_w / TABS.len() as f32).min(193.);
        let tabs_x = (grid_w - tab_w * TABS.len() as f32) / 2.;
        let underline = crate::classic::widgets::spring_to(ElementId::NamedInteger("profile-underline".into(), self.user), tab as f32, tab as f32, motion::Spring::FOLLOW, false, window, cx);
        let tabs = div()
            .mt_10()
            .w(px(grid_w))
            .relative()
            .border_b_1()
            .border_color(t.border_subtle)
            .flex()
            .flex_row()
            .justify_center()
            .children(TABS.iter().enumerate().map(|(i, &(off, on))| {
                let active = i == tab;
                div()
                    .id(ElementId::NamedInteger("profile-tab".into(), i as u64))
                    .w(px(tab_w))
                    .h(px(44.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(move |_, _, cx| update_state(me, cx, |s| {
                        if s.tab != i {
                            s.from = s.tab;
                            s.tab = i;
                        }
                    }))
                    .child(icon(if active { on } else { off }, 24., if active { t.text } else { t.text_secondary }))
            }))
            .child(div().absolute().bottom(px(-1.)).left(px(tabs_x + underline * tab_w)).w(px(tab_w)).h(px(2.)).bg(t.text));
        let tabs = if ink {
            let pick = move |i: usize, _: &mut Window, cx: &mut App| update_state(me, cx, |s| {
                if s.tab != i {
                    s.from = s.tab;
                    s.tab = i;
                }
            });
            div().mt(px(32.)).mb(px(16.)).w(px(grid_w)).flex().justify_center().child(ui::ink::segmented(ElementId::NamedInteger("profile-tabs".into(), self.user), &["Posts", "Saved", "Reposts", "Tagged"], tab, pick, window, cx))
        } else {
            tabs
        };
        // Keyed by tab: each switch starts a fresh 0 → 1 entrance (fade + slide from the direction of travel).
        let enter = crate::classic::widgets::spring_to(ElementId::NamedInteger("profile-body".into(), tab as u64 * 1_000_003 ^ self.user), 0., 1., motion::Spring::SMOOTH, true, window, cx);
        let slide = (1. - enter) * 24. * (tab as f32 - from as f32).signum();

        // Reposts (2) and Tagged (3) load the first time their tab opens.
        let saved_tab = own && tab == 1;
        let pick = cx.default_global::<ProfileUi>().saved_pick;
        let extra: Option<Vec<Post>> = if !locked && (tab == 2 || tab == 3 || saved_tab) { tab_posts(self.user, if saved_tab { pick.map_or(1, |i| 1000 + i) } else { tab }, cx) } else { None };
        let saved_chips = saved_tab.then(|| saved_collections(cx)).flatten();
        let tab_key = (self.user, if saved_tab { pick.map_or(1, |i| 1000 + i) } else { tab });
        let tab_fail = cx.default_global::<ProfileUi>().tab_fails.get(&tab_key).cloned();
        let body = if locked {
            ui::empty_state("lock", "This account is private", "Follow this account to see their photos and videos.", None, cx)
        } else if tab == 0 && !p.grid.is_empty() {
            // The profile's first page, then any pages loaded as you scrolled.
            let ui = cx.default_global::<ProfileUi>();
            ui.next.entry((self.user, 0)).or_insert_with(|| p.grid_next.clone());
            let all: Vec<Post> = p.grid.iter().chain(ui.more.get(&(self.user, 0)).into_iter().flatten()).cloned().collect();
            post_grid_sel("grid", &all, cols, tile_w, tile_h, Some(tab_key), window, cx)
        } else if let Some(posts) = extra.as_ref().filter(|x| !x.is_empty()) {
            post_grid_sel("tabgrid", posts, cols, tile_w, tile_h, Some(tab_key), window, cx)
        } else if (tab == 2 || tab == 3 || saved_tab) && extra.is_none() {
            crate::classic::widgets::slow_skeleton("profile-grid-skel", window, cx, |cx| grid_skeleton(cols, tile_w, tile_h, cx))
        } else if let Some(why) = tab_fail {
            ui::error_state(
                why,
                move |_, cx| {
                    let ui = cx.default_global::<ProfileUi>();
                    ui.tab_fails.remove(&tab_key);
                    ui.tabs.remove(&tab_key);
                    cx.refresh_windows();
                },
                cx,
            )
        } else {
            match (tab, own) {
                (0, true) => ui::empty_state("camera", "Share Photos", "When you share photos, they will appear on your profile.", None, cx),
                (0, false) => ui::empty_state("camera", "No Posts Yet", "", None, cx),
                (1, _) => ui::empty_state("bookmark", "Save", "Save photos you want to see again. Only you can see what you've saved.", None, cx),
                (2, _) => ui::empty_state("repeat-2", "Reposts", "Reposts will show up here.", None, cx),
                _ => ui::empty_state("square-user", "Photos of you", "When people tag you in photos, they'll appear here.", None, cx),
            }
        };

        let footer = div()
            .mt_12()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .type_style(Type::Caption)
            .text_color(t.text_secondary)
            .child(crate::classic::widgets::footer_links("profile-footer"))
            .child("© 2026 TAQUERIA");

        let scroll = cx.default_global::<ProfileUi>().scroll.clone();
        // Within ~two rows of the bottom: the grid's next page (Posts, Reposts, Tagged).
        if !locked && matches!(tab_key.1, 0 | 2 | 3) && -scroll.offset().y >= scroll.max_offset().y - px(tile_h * 2.) {
            grid_more(self.user, tab_key.1, cx);
        }
        div()
            .id("profile")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .child(
                div()
                    .py(px(32.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(header)
                    .when(!locked, |d| d.child(tabs))
                    .children(saved_chips)
                    .child(div().relative().left(px(slide)).opacity(enter).child(body))
                    .child(footer),
            )
            .child(people_list(window, cx))
            .into_any_element()
    }
}

const LIST_W: f32 = 400.;
const LIST_H: f32 = 520.;
const ROW_H: f32 = 60.;

/// Followers / following modal over the window below the title bar: fades in, closes on Esc,
/// outside click or ×, stays mounted while fading out.
fn people_list(window: &mut Window, cx: &mut App) -> gpui_kit::AnyElement {
    let Some((owner, followers, open, ids, input, scroll, searching, more)) = cx
        .default_global::<ProfileUi>()
        .list
        .as_ref()
        .map(|l| (l.owner, l.followers, l.open, l.ids.clone(), l.input.clone(), l.scroll.clone(), !l.query.trim().is_empty(), l.next.is_some()))
    else {
        return div().into_any_element();
    };
    // Within a few rows of the bottom (or everything fits): get the next page.
    if more && ids.is_some() && -scroll.offset().y >= scroll.max_offset().y - px(ROW_H * 5.) {
        load_more(cx);
    }
    let a = crate::classic::widgets::spring_to("people-list", 0., if open { 1. } else { 0. }, motion::Spring::SNAPPY, true, window, cx);
    if !open && a < 0.01 {
        cx.default_global::<ProfileUi>().list = None;
        return div().into_any_element();
    }
    let t = theme(cx).clone();
    let focus = list_focus(cx);
    let vp = window.viewport_size();
    let top = px(crate::classic::shell::TITLE_H);
    let rows: Vec<gpui_kit::AnyElement> = match &ids {
        None => (0..6)
            .map(|_| {
                div()
                    .h(px(ROW_H))
                    .px_4()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(skeleton(cx).size(px(44.)).rounded(radius::FULL))
                    .child(div().flex().flex_col().gap_2().child(skeleton(cx).w(px(120.)).h(px(12.))).child(skeleton(cx).w(px(80.)).h(px(10.))))
                    .into_any_element()
            })
            .collect(),
        Some(ids) if ids.is_empty() => vec![
            div()
                .py(px(48.))
                .flex()
                .justify_center()
                .type_style(Type::Callout)
                .text_color(t.text_secondary)
                .child(if searching { "No one matches." } else if followers { "No followers to show." } else { "Not following anyone to show." })
                .into_any_element(),
        ],
        Some(ids) => ids
            .iter()
            .map(|&id| {
                let u = user(cx, id).clone();
                // Known follow state from the list response; else your own following list is, by definition, people you follow.
                let follows = crate::classic::data::is_following(cx, id, u.you_follow.unwrap_or(owner == 0 && !followers));
                let goto = move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                    close_list(cx);
                    crate::classic::shell::open_profile(cx, id);
                };
                div()
                    .h(px(ROW_H))
                    .px_4()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(div().id(ElementId::NamedInteger("people-avatar".into(), id)).cursor_pointer().on_mouse_down(gpui_kit::MouseButton::Right, move |e, _, cx| crate::classic::ctxmenu::profile_menu(cx, e.position, id)).on_click(goto).child(user_avatar(&u, 44., window, cx)))
                    .child(
                        div()
                            .id(ElementId::NamedInteger("people-name".into(), id))
                            .flex_1()
                            .min_w_0()
                            .cursor_pointer()
                            .on_click(goto)
                            .flex()
                            .flex_col()
                            .child(div().type_style(Type::BodyStrong).text_color(t.text).truncate().child(u.username.clone()))
                            .child(div().type_style(Type::Callout).text_color(t.text_secondary).truncate().child(u.name.clone())),
                    )
                    .when(id != 0, |d| {
                        d.child(
                            Pressable::new(ElementId::NamedInteger("people-follow".into(), id))
                                .radius(radius::MD)
                                .fill(if follows { t.surface3 } else { t.accent_fill })
                                .h(px(32.))
                                .px_4()
                                .flex()
                                .items_center()
                                .on_click(move |_, _, cx| crate::classic::data::set_following(cx, id, !follows))
                                .child(div().relative().type_style(Type::BodyStrong).text_color(if follows { t.text } else { t.on_accent_fill }).child(if follows { "Following" } else { "Follow" })),
                        )
                    })
                    .into_any_element()
            })
            .collect(),
    };
    let modal = div()
        .id("people-layer")
        .track_focus(&focus)
        .on_action(|_: &crate::classic::shell::Dismiss, _, cx| close_list(cx))
        .relative()
        .w(vp.width)
        .h(vp.height - top)
        .when(open, |d| d.occlude().on_mouse_down(MouseButton::Left, |_, _, cx| close_list(cx)))
        .child(div().absolute().inset_0().bg(t.scrim).opacity(0.5 * a))
        .child(
            div()
                .id("people-list")
                .absolute()
                .left((vp.width - px(LIST_W)) / 2.)
                .top((vp.height - top - px(LIST_H)) / 2. + px(8. * (1. - a)))
                .w(px(LIST_W))
                .h(px(LIST_H))
                .opacity(a)
                .map(|d| crate::classic::widgets::dialog_card(d, radius::LG, t.surface3, &t))
                .overflow_hidden()
                .flex()
                .flex_col()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .h(px(44.))
                        .relative()
                        .flex()
                        .items_center()
                        .justify_center()
                        .border_b_1()
                        .border_color(t.border_subtle)
                        .child(div().type_style(Type::BodyStrong).text_color(t.text).child(if followers { "Followers" } else { "Following" }))
                        .child(div().absolute().right(px(8.)).child(IconButton::new("people-close", "x").side(20.).color(t.text).tooltip("Close").on_click(|_, _, cx| close_list(cx)))),
                )
                .child(
                    div()
                        .mx_4()
                        .mt_3()
                        .mb_1()
                        .h(px(36.))
                        .px_3()
                        .rounded(radius::LG)
                        .bg(t.surface1)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .type_style(Type::Body)
                        .text_color(t.text)
                        .child(icon("search", 16., t.text_secondary))
                        .child(div().flex_1().min_w_0().child(Input::new(&input))),
                )
                .child(
                    div()
                        .id("people-rows")
                        .track_scroll(&scroll)
                        .flex_1()
                        .overflow_y_scroll()
                        .py_2()
                        .children(rows)
                        .when(more && ids.is_some(), |d| {
                            d.child(div().h(px(ROW_H)).flex().items_center().justify_center().child(skeleton(cx).w(px(120.)).h(px(12.))))
                        }),
                ),
        );
    deferred(anchored().position(point(px(0.), top)).child(modal)).with_priority(1).into_any_element()
}

/// Three rows of placeholder tiles, exactly the real grid's columns, tiles and gaps (so nothing
/// re-flows when the posts land).
pub(crate) fn grid_skeleton(cols: usize, tile_w: f32, tile_h: f32, cx: &App) -> AnyElement {
    let gap = grid_gap();
    let w = cols as f32 * tile_w + (cols - 1) as f32 * gap;
    let tiles = div().w(px(w)).flex().flex_row().flex_wrap().gap(px(gap)).children((0..cols * 3).map(|_| skeleton(cx).w(px(tile_w)).h(px(tile_h)).rounded(px(0.))));
    div().w_full().flex().justify_center().child(tiles).into_any_element()
}

/// Instagram's line under the bio: "Followed by a, b + 3 more" (names are usernames).
fn mutuals_text(names: &[String], count: u64) -> Option<String> {
    if names.is_empty() {
        return None;
    }
    let shown = names.iter().take(2).cloned().collect::<Vec<_>>().join(", ");
    let rest = count.saturating_sub(names.len().min(2) as u64);
    Some(if rest > 0 { format!("Followed by {shown} + {rest} more") } else { format!("Followed by {shown}") })
}

fn mutuals_line(ids: &[u64], count: u64, cx: &App) -> Option<String> {
    let names: Vec<String> = ids.iter().map(|&id| crate::classic::data::user(cx, id).username.clone()).collect();
    mutuals_text(&names, count)
}

#[cfg(test)]
mod mutuals_tests {
    use super::mutuals_text;

    #[test]
    fn followed_by_line() {
        let n = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(mutuals_text(&[], 4), None);
        assert_eq!(mutuals_text(&n(&["a"]), 1).as_deref(), Some("Followed by a"));
        assert_eq!(mutuals_text(&n(&["a", "b", "c"]), 3).as_deref(), Some("Followed by a, b + 1 more"));
        assert_eq!(mutuals_text(&n(&["a", "b", "c"]), 12).as_deref(), Some("Followed by a, b + 10 more"));
    }
}
