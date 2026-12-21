//! Instagram-style side panels that slide out next to the nav: Search and Notifications.

use ui::px;
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Task, Window,
    base::input::{Input, InputEvent, InputState},
    div, prelude::FluentBuilder, 
};
use ui::{IconButton, Pressable, Type, TypeExt, emoji_text, radius, theme};

use crate::classic::{
    data::{Data, user},
    widgets::{photo, user_avatar},
};

pub const PANEL_W: f32 = 425.;

pub enum SearchEvent {
    /// A user (`Users` index) was picked.
    OpenProfile(u64),
    Close,
}

pub struct SearchPanel {
    input: Entity<InputState>,
    query: String,
    /// User ids, most recent first.
    recent: Vec<u64>,
    /// `search` results for `query`; `None` while the first search for it runs.
    hits: Option<Vec<u64>>,
    tags: Vec<(String, String)>,
    places: Vec<(String, String, String)>,
    _search: Option<Task<()>>,
    _sub: Subscription,
}

impl EventEmitter<SearchEvent> for SearchPanel {}

impl SearchPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let sub = cx.subscribe(&input, |this, input, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.query = input.read(cx).value().to_string();
                this.search(cx);
            }
        });
        // Only what you open this run.
        let recent = Vec::new();
        Self { input, query: String::new(), recent, hits: None, tags: Vec::new(), places: Vec::new(), _search: None, _sub: sub }
    }

    /// Debounced (~200 ms) `search_users` on a worker; a new keystroke cancels the pending one.
    fn search(&mut self, cx: &mut Context<Self>) {
        let q = self.query.trim().to_string();
        self.hits = None;
        if q.is_empty() {
            self._search = None;
            return cx.notify();
        }
        let data = cx.global::<Data>().0.clone();
        self._search = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(200)).await;
            let hits = cx.background_spawn(async move { data.search(&q) }).await;
            this.update(cx, |this, cx| {
                crate::classic::data::refresh_users(cx);
                this.hits = Some(hits.users.into_iter().take(30).collect());
                this.tags = hits.hashtags.into_iter().take(8).collect();
                this.places = hits.places.into_iter().take(8).collect();
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |i, cx| i.focus(window, cx));
    }

    fn open(&mut self, id: u64, cx: &mut Context<Self>) {
        self.recent.retain(|r| *r != id);
        self.recent.insert(0, id);
        // Like Instagram, a search result opens that person's profile.
        cx.emit(SearchEvent::OpenProfile(id));
    }

    /// A hashtag or place row: round glyph, title, subtitle; opens its posts grid.
    fn topic_row(&self, id: ElementId, glyph: &'static str, title: String, subtitle: String, key: crate::classic::data::CollectionKey, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx).clone();
        Pressable::new(id)
            .radius(px(0.))
            .px(px(24.))
            .py(px(8.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.))
            .on_click(move |_, _, cx| crate::classic::shell::open_collection(cx, key.clone()))
            .child(div().size(px(44.)).flex_shrink_0().rounded(radius::FULL).border_1().border_color(t.border_subtle).flex().items_center().justify_center().type_style(Type::Title2).text_color(t.text).child(glyph))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().type_style(Type::Body).font_weight(FontWeight::SEMIBOLD).text_color(t.text).truncate().child(title))
                    .when(!subtitle.is_empty(), |d| d.child(div().type_style(Type::Body).text_color(t.text_secondary).truncate().child(subtitle))),
            )
            .into_any_element()
    }

    fn on_key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if e.keystroke.key == "escape" {
            cx.emit(SearchEvent::Close);
            cx.stop_propagation();
        }
    }

    fn row(&self, id: u64, removable: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx).clone();
        let u = user(cx, id).clone();
        Pressable::new(ElementId::NamedInteger(if removable { "recent".into() } else { "result".into() }, id))
            .radius(px(0.))
            .px(px(24.))
            .py(px(8.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.))
            .on_click(cx.listener(move |this, _, _, cx| this.open(id, cx)))
            .child(user_avatar(&u, 44., window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().type_style(Type::Body).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(u.username.clone()))
                    .child(div().type_style(Type::Body).text_color(t.text_secondary).child(u.name.clone())),
            )
            .when(removable, |d| {
                d.child(IconButton::new(ElementId::NamedInteger("recent-x".into(), id), "x").side(16.).tooltip("Remove").on_click(cx.listener(move |this, _, _, cx| {
                    this.recent.retain(|r| *r != id);
                    cx.stop_propagation();
                    cx.notify();
                })))
            })
            .into_any_element()
    }
}

impl Render for SearchPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx).clone();
        let q = self.query.trim().to_lowercase();
        let searching = !q.is_empty() && self.hits.is_none();
        let rows: Vec<AnyElement> = if q.is_empty() {
            self.recent.clone().into_iter().map(|id| self.row(id, true, window, cx)).collect()
        } else {
            let mut rows: Vec<AnyElement> = self.hits.clone().unwrap_or_default().into_iter().map(|id| self.row(id, false, window, cx)).collect();
            for (i, (name, sub)) in self.tags.clone().into_iter().enumerate() {
                rows.push(self.topic_row(ElementId::NamedInteger("tag".into(), i as u64), "#", format!("#{name}"), sub, crate::classic::data::CollectionKey::Hashtag(name), cx));
            }
            for (i, (id, title, sub)) in self.places.clone().into_iter().enumerate() {
                rows.push(self.topic_row(ElementId::NamedInteger("place".into(), i as u64), "\u{2316}", title.clone(), sub, crate::classic::data::CollectionKey::Place { id, title }, cx));
            }
            rows
        };
        let empty = rows.is_empty();
        div()
            .size_full()
            .flex()
            .flex_col()
            .capture_key_down(cx.listener(Self::on_key))
            .child(div().pt(px(24.)).pb(px(36.)).px(px(24.)).type_style(Type::Title1).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child("Search"))
            .child(
                div()
                    .mx(px(16.))
                    .mb(px(24.))
                    .h(px(40.))
                    .px(px(16.))
                    .rounded(px(25.))
                    .bg(t.surface3)
                    .flex()
                    .items_center()
                    .type_style(Type::Body)
                    .text_color(t.text)
                    .child(Input::new(&self.input)),
            )
            .child(div().h(px(1.)).bg(t.border_subtle))
            .when(q.is_empty(), |d| {
                d.child(
                    div()
                        .px(px(24.))
                        .pt(px(12.))
                        .pb(px(8.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(div().type_style(Type::Headline).text_color(t.text).child("Recent"))
                        .when(!empty, |d| {
                            // Pressable: the hover tint eases in instead of snapping.
                            d.child(
                                Pressable::new("clear-recent")
                                    .radius(radius::MD)
                                    .mx(px(-8.))
                                    .px(px(8.))
                                    .py(px(4.))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.recent.clear();
                                        cx.notify();
                                    }))
                                    .child(div().type_style(Type::CalloutStrong).text_color(t.accent).child("Clear all")),
                            )
                        }),
                )
            })
            .child(
                div()
                    .id("search-rows")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows)
                    .when(empty, |d| {
                        let msg = if q.is_empty() {
                            "No recent searches."
                        } else if searching {
                            "Searching…"
                        } else {
                            "No results found."
                        };
                        d.child(div().size_full().flex().items_center().justify_center().type_style(Type::Body).text_color(t.text_secondary).child(msg))
                    }),
            )
    }
}

/// Live notifications, loaded once per run. A global, not element state: element state is dropped
/// while the panel is closed, which would reload on every opening.
use crate::classic::data::{FollowRequests, Notifications as Activity, ensure_follow_requests};

/// Is `user` asking to follow you? (Starts the load on first use.)
pub fn wants_to_follow(cx: &mut gpui_kit::App, user: u64) -> bool {
    crate::classic::data::wants_to_follow(cx, user)
}

/// Confirm / Delete buttons, shared by the Notifications rows and the profile banner.
pub fn request_buttons(user: u64, cx: &gpui_kit::App) -> gpui_kit::Div {
    let t = theme(cx).clone();
    let button = |id: &'static str, label: &'static str, primary: bool| {
        Pressable::new(ElementId::NamedInteger(id.into(), user))
            .radius(radius::MD)
            .fill(if primary { t.accent_fill } else { t.surface3 })
            .h(px(32.))
            .px(px(16.))
            .flex()
            .items_center()
            .justify_center()
            .on_click(move |_, _, cx| answer_request(user, primary, cx))
            .child(div().type_style(Type::CalloutStrong).text_color(if primary { t.on_accent_fill } else { t.text }).child(label))
    };
    div().flex().flex_row().gap_2().child(button("req-confirm", "Confirm", true)).child(button("req-delete", "Delete", false))
}

fn answer_request(user: u64, approve: bool, cx: &mut gpui_kit::App) {
    crate::classic::data::answer_request(user, approve, cx);
}

fn follow_requests_section(window: &mut Window, cx: &mut gpui_kit::App) -> Option<gpui_kit::AnyElement> {
    ensure_follow_requests(cx);
    let (ids, open) = cx.try_global::<FollowRequests>().map(|r| (r.ids.clone(), r.open)).filter(|(r, _)| !r.is_empty())?;
    let t = theme(cx).clone();
    // Collapsed like Instagram: one row ("name + N others"); clicking it lists everyone.
    let first = crate::classic::data::user(cx, ids[0]).clone();
    let others = ids.len() - 1;
    let summary = if others == 0 { first.username.to_string() } else { format!("{} + {others} other{}", first.username, if others == 1 { "" } else { "s" }) };
    let header = div()
        .id("follow-requests")
        .px(px(24.))
        .py(px(8.))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.))
        .cursor_pointer()
        .hover(|s| s.bg(t.overlay_hover))
        .on_click(|_, _, cx| {
            let r = cx.global_mut::<FollowRequests>();
            r.open = !r.open;
            cx.refresh_windows();
        })
        .child(crate::classic::widgets::user_avatar(&first, 44., window, cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().type_style(Type::CalloutStrong).text_color(t.text).child("Follow requests"))
                .child(div().type_style(Type::Callout).text_color(t.text_secondary).truncate().child(summary)),
        )
        .child(ui::icon(if open { "chevron-down" } else { "chevron-right" }, 18., t.text_secondary));
    let rows: Vec<gpui_kit::AnyElement> = if open {
        ids.iter()
            .map(|&id| {
                let u = crate::classic::data::user(cx, id).clone();
                div()
                    .px(px(24.))
                    .py(px(8.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.))
                    .child(crate::classic::widgets::profile_link(ElementId::NamedInteger("req-avatar".into(), id), id, crate::classic::widgets::user_avatar(&u, 44., window, cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().type_style(Type::CalloutStrong).text_color(t.text).truncate().child(u.username.clone()))
                            .child(div().type_style(Type::Callout).text_color(t.text_secondary).truncate().child(u.name.clone())),
                    )
                    .child(request_buttons(id, cx))
                    .into_any_element()
            })
            .collect()
    } else {
        Vec::new()
    };
    Some(div().pb(px(8.)).child(header).children(rows).into_any_element())
}

/// Follow / Following pill; through `Overrides` so it agrees with every other screen.
fn follow_button(id: ElementId, user: u64, loaded: bool, back: bool, cx: &mut gpui_kit::App) -> AnyElement {
    let t = theme(cx).clone();
    let following = crate::classic::data::is_following(cx, user, loaded);
    Pressable::new(id)
        .radius(radius::MD)
        .fill(if following { t.surface3 } else { t.accent_fill })
        .h(px(32.))
        .px(px(16.))
        .flex()
        .items_center()
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            crate::classic::data::set_following(cx, user, !following);
        })
        .child(
            div()
                .type_style(Type::Body)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if following { t.text } else { t.on_accent_fill })
                .child(if following { "Following" } else if back { "Follow Back" } else { "Follow" }),
        )
        .into_any_element()
}

/// Open what a notification is about: a story in the story viewer on its frame, a post in the post
/// view, else the person's profile.
pub fn open_activity(user: u64, post: Option<String>, story: Option<(String, String)>, cx: &mut gpui_kit::App) {
    if let Some((reel, frame)) = story {
        let data = cx.global::<crate::classic::data::Data>().0.clone();
        cx.spawn(async move |cx| {
            let found = cx.background_spawn(async move { data.story_frames(&reel) }).await;
            cx.update(|cx| match found {
                Some((owner, frames)) => {
                    crate::classic::data::refresh_users(cx);
                    let segment = frames.iter().position(|f| f.id == frame).unwrap_or(0);
                    let story = mock::Story { user: owner, seen: true, segments: frames.iter().map(|f| f.image).collect(), videos: frames.iter().map(|f| f.video.clone()).collect(), liked: Vec::new(), close: false };
                    // No avatar to fly out of: grow from the middle of the window.
                    let origin = gpui_kit::Bounds::new(gpui_kit::point(gpui_kit::px(600.), gpui_kit::px(400.)), gpui_kit::size(gpui_kit::px(80.), gpui_kit::px(80.)));
                    crate::classic::shell::open_story(cx, crate::classic::feed::OpenStory { segment, stories: std::sync::Arc::new(vec![story]), index: 0, origin, origins: vec![] });
                }
                // Expired and not archived: the person is the next best thing.
                None => crate::classic::shell::open_profile(cx, user),
            });
        })
        .detach();
        return;
    }
    let Some(media) = post else { return crate::classic::shell::open_profile(cx, user) };
    let data = cx.global::<crate::classic::data::Data>().0.clone();
    cx.spawn(async move |cx| {
        let found = cx.background_spawn(async move { data.media_post(&media) }).await;
        cx.update(|cx| match found {
            Some(p) => {
                crate::classic::data::refresh_users(cx);
                crate::classic::shell::open_post(cx, p);
            }
            // Deleted, or private now: the person is the next best thing.
            None => crate::classic::shell::open_profile(cx, user),
        });
    })
    .detach();
}

/// A notification row: the whole row opens its story or post, or the person's profile.
fn notif_row(id: ElementId, user: u64, post: Option<String>, story: Option<(String, String)>) -> Pressable {
    Pressable::new(id)
        .radius(px(0.))
        .px(px(24.))
        .py(px(8.))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.))
        .on_click(move |_, _, cx| open_activity(user, post.clone(), story.clone(), cx))
}

/// Your real notifications, loaded once per app run when the panel first opens. It never marks
/// them seen on Instagram.
fn live_notifications(window: &mut Window, cx: &mut gpui_kit::App) -> gpui_kit::AnyElement {
    let t = theme(cx).clone();
    crate::classic::data::ensure_notifications(cx);
    let title = div().pt(px(24.)).pb(px(12.)).px(px(24.)).type_style(Type::Title1).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child("Notifications");
    let requests = follow_requests_section(window, cx);
    let mut col = div().id("notifications").size_full().overflow_y_scroll().pb(px(16.)).child(title).children(requests);
    let Some(items) = cx.global::<Activity>().0.clone() else {
        let rows = crate::classic::widgets::slow_skeleton("notif-skel", window, cx, |cx| {
            div()
                .children((0..8).map(|_| {
                    div()
                        .px(px(24.))
                        .py(px(8.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.))
                        .child(ui::skeleton(cx).size(px(44.)).rounded(radius::FULL))
                        .child(div().flex().flex_col().gap(px(6.)).child(ui::skeleton(cx).w(px(200.)).h(px(12.))).child(ui::skeleton(cx).w(px(120.)).h(px(10.))))
                })).into_any_element()
        });
        return col.child(rows).into_any_element();
    };
    if items.is_empty() {
        let body = match cx.global::<Activity>().1.clone() {
            Some(why) => ui::error_state(
                why,
                |_, cx| {
                    cx.remove_global::<Activity>();
                    cx.refresh_windows();
                },
                cx,
            ),
            None => ui::empty_state("bell", "No notifications yet", "Likes, comments and new followers show up here.", None, cx),
        };
        return col.child(body).into_any_element();
    }
    let now = mock::now();
    let bucket = |at: i64| match now - at {
        d if d < 86_400 => "Today",
        d if d < 2 * 86_400 => "Yesterday",
        d if d < 7 * 86_400 => "This week",
        d if d < 30 * 86_400 => "This month",
        _ => "Earlier",
    };
    let mut current = "";
    for (i, a) in items.iter().enumerate() {
        let b = bucket(a.at);
        if b != current {
            col = col.child(
                div()
                    .when(!current.is_empty(), |d| d.border_t_1().border_color(t.border_subtle))
                    .px(px(24.))
                    .pt(px(16.))
                    .pb(px(8.))
                    .type_style(Type::Headline)
                    .text_color(t.text)
                    .child(b),
            );
            current = b;
        }
        let u = user(cx, a.user).clone();
        // Instagram's sentence starts with the username; bold it like Instagram does.
        let bold = if a.text.starts_with(&u.username) { u.username.len() } else { 0 };
        let text = format!("{} {}", a.text, mock::relative_time(a.at));
        let trailing: Option<AnyElement> = match (a.following, a.thumb) {
            (Some(following), _) => Some(follow_button(ElementId::NamedInteger("live-notif-follow".into(), i as u64), a.user, following, true, cx)),
            (None, Some(seed)) => Some(photo(ElementId::NamedInteger("live-notif-img".into(), i as u64), seed, 44., 44.).radius(radius::MD).into_any_element()),
            (None, None) => None,
        };
        col = col.child(
            notif_row(ElementId::NamedInteger("live-notif".into(), i as u64), a.user, a.post.clone(), a.story.clone())
                .child(crate::classic::widgets::profile_link(ElementId::NamedInteger("live-notif-avatar".into(), i as u64), a.user, user_avatar(&u, 44., window, cx)))
                .child(div().flex_1().min_w_0().type_style(Type::Body).text_color(t.text).child(emoji_text(text).bold_prefix(bold)))
                .children(trailing),
        );
    }
    col.into_any_element()
}

pub fn notifications(window: &mut Window, cx: &mut gpui_kit::App) -> gpui_kit::AnyElement {
    live_notifications(window, cx)
}
