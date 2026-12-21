//! Messages in the new interface (DESIGN.md 3.1). Classic's `MessagesView` keeps owning the state
//! and every handler (sending, retry, offline queue, drafts, edits, reactions, forwards, GIFs,
//! voice notes, notes, requests, search, calls...); this is only its new look, used while the new
//! interface hosts it. Nothing here talks to Instagram.
//!
//! Layout: the inbox on the window (list column), the chat on the page card, details on their
//! own card beside it. Inbox rows are Telegram's geometry (62, avatar 46); the chat has a 54 px
//! header, a jump button with the unread count, a date pill while scrolling, and a docked composer
//! whose send / voice slot swaps in place.

use std::time::{Duration, Instant};

use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window,
    base::input::{Input, Textarea},
    div, list, prelude::FluentBuilder,
};
use mock::MessageBody;
use motion::{Ease, Tween, ms};
use ui::{
    ink::{Button, IconButton, InkText, T, count_pill, feel, glyph, ink, radius, ripple, shadow_md, typing_dots},
    px,
};

use crate::classic::{
    data::user,
    messages::{MessagesView, PasteMedia, Row, active_label, active_of, group_face, is_draft, is_group, presence, story_face, thread_name},
    widgets::user_avatar,
};

const ROW: f32 = 62.;
const AVATAR: f32 = 46.;
const LIST_MIN: f32 = 260.;


impl MessagesView {
    pub(crate) fn render_ink(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let i = ink();
        // The list may take up to half of the page.
        let list_max = ((ui::zoom::viewport(window).width - crate::ink::RAIL_W) * 0.5).max(LIST_MIN);
        let list_w = self.inbox_w.clamp(LIST_MIN, list_max);
        let zoom = ui::zoom::zoom();
        let column = div()
            .w(px(list_w))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .when(self.requests, |d| d.child(self.ink_requests(window, cx)))
            .when(!self.requests, |d| d.child(self.ink_inbox_header(window, cx)).child(div().flex_1().min_h_0().child(self.ink_inbox(window, cx))));
        let chat = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .rounded(px(radius::R12))
            .bg(i.page)
            .border_1()
            .border_color(i.edge)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(if self.pane.is_some() { self.ink_chat(window, cx) } else { self.ink_empty(cx) });
        let details = self.ink_details(window, cx);
        let dialogs = self.ink_dialogs(window, cx);
        div()
            .size_full()
            .relative()
            .flex()
            .flex_row()
            .gap(px(4.))
            .when(self.split_drag.is_some(), |d| d.cursor_col_resize())
            .when(crate::classic::call::resizing(cx), |d| d.cursor_row_resize())
            .on_mouse_move(cx.listener(move |this, e: &gpui_kit::MouseMoveEvent, _, cx| {
                if crate::classic::call::resizing(cx) {
                    crate::classic::call::resize_to(e.position.y.as_f32() / zoom, e.pressed_button == Some(MouseButton::Left), cx);
                }
                if let Some((x0, w0)) = this.split_drag {
                    if e.pressed_button != Some(MouseButton::Left) {
                        this.split_drag = None;
                        crate::classic::settings::save_inbox_w(this.inbox_w);
                    } else {
                        this.inbox_w = (w0 + e.position.x.as_f32() / zoom - x0).clamp(LIST_MIN, list_max);
                    }
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    crate::classic::call::resize_to(0., false, cx);
                    if this.split_drag.take().is_some() {
                        crate::classic::settings::save_inbox_w(this.inbox_w);
                        cx.notify();
                    }
                }),
            )
            .child(column)
            .child(chat)
            .children(details)
            // Resize handle on the list's edge (double-click: back to 340).
            .child(
                div()
                    .id("inbox-split")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(list_w - 2.))
                    .w(px(8.))
                    .cursor_col_resize()
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, e: &gpui_kit::MouseDownEvent, _, cx| {
                        this.split_drag = Some((e.position.x.as_f32() / zoom, list_w));
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .on_click(cx.listener(|this, e: &gpui_kit::ClickEvent, _, cx| {
                        if e.click_count() == 2 {
                            this.inbox_w = 340.;
                            crate::classic::settings::save_inbox_w(340.);
                            cx.notify();
                        }
                    })),
            )
            // Over the whole window, like every other dialog (their dim covers the rail and title too).
            .children(dialogs)
            .capture_key_down(cx.listener(Self::on_key))
            .when(self.pane.is_some(), |d| {
                let name = self.pane.as_ref().map(|p| thread_name(cx, &p.thread)).unwrap_or_default();
                // Files dragged over Messages: a dim and where they'll go.
                d.child(
                    div()
                        .id("drop-zone")
                        .absolute()
                        .inset_0()
                        .opacity(0.)
                        .drag_over::<gpui_kit::ExternalPaths>(|s, _, _, _| s.opacity(1.))
                        .on_drop(cx.listener(|this, paths: &gpui_kit::ExternalPaths, _, cx| {
                            if this.pane.is_some() {
                                this.attach_paths(paths.paths().to_vec(), cx);
                            }
                        }))
                        .bg(gpui_kit::black().opacity(0.4))
                        .rounded(px(radius::R12))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().h(px(36.)).px(px(16.)).flex().items_center().gap(px(8.)).rounded(px(radius::FULL)).bg(i.overlay).border_1().border_color(i.edge).shadow(shadow_md()).ink(T::BodyStrong).text_color(i.text).child(glyph("image", 16.).text_color(i.accent)).child(format!("Drop to send to {name}"))),
                )
            })
            .on_drop(cx.listener(|this, paths: &gpui_kit::ExternalPaths, _, cx| {
                if this.pane.is_some() {
                    this.attach_paths(paths.paths().to_vec(), cx);
                }
            }))
            .into_any_element()
    }

    // ------------------------------------------------------------------ inbox

    fn ink_inbox_header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let i = ink();
        let field = div()
            .id("inbox-search")
            .h(px(32.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(radius::R8))
            .bg(i.wash1)
            .border_1()
            .border_color(i.edge)
            .hover(|s| s.border_color(ink().edge_strong))
            .ink(T::Body)
            .text_color(i.text)
            .child(glyph("search", 16.).text_color(i.text3))
            .child(div().flex_1().min_w_0().child(Input::new(&self.inbox_query)));
        div()
            .flex_shrink_0()
            .px(px(12.))
            .pt(px(12.))
            .pb(px(8.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .h(px(32.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().pl(px(4.)).ink(T::Lg).text_color(i.text).child("Messages"))
                    // Which account you're on; it switches (as classic's header did).
                    .child(
                        div()
                            .id("inbox-account")
                            .h(px(24.))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .rounded(px(radius::R6))
                            .hover(|s| s.bg(ink().hover))
                            .ink(T::Sm)
                            .text_color(i.text3)
                            .child(SharedString::from(format!("@{}", user(cx, 0).username)))
                            .child(glyph("chevron-down", 12.).text_color(i.text3))
                            .on_click(|_, _, cx| crate::classic::shell::open_accounts(cx)),
                    )
                    .child(div().flex_1())
                    .child(IconButton::new("compose", "square-pen").size(32.).on_surface(i.window).tooltip("New message").on_click(cx.listener(|this, _, w, cx| this.open_new_message(w, cx)))),
            )
            .child(field)
            .child(div().mx(px(-12.)).px(px(12.)).child(self.notes_tray(window, cx)))
            // Instagram web's: Messages, and Requests on the right.
            .child(
                div()
                    .px(px(4.))
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .child(div().flex_1().ink(T::BodyStrong).text_color(i.text).child("Messages"))
                    .child(
                        div()
                            .id("inbox-requests")
                            .h(px(24.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .rounded(px(radius::R6))
                            .hover(|s| s.bg(ink().hover))
                            .ink(T::BodyStrong)
                            .text_color(i.text2)
                            .role(gpui_kit::Role::Button)
                            .child("Requests")
                            .on_click(cx.listener(|this, _, _, cx| this.show_requests(cx))),
                    ),
            )
            .into_any_element()
    }

    fn ink_inbox(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let i = ink();
        let Some(_) = self.threads.as_ref() else {
            return div()
                .px(px(6.))
                .flex()
                .flex_col()
                .children((0..9u64).map(|k| {
                    div()
                        .h(px(ROW))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(ui::ink::skeleton(ElementId::NamedInteger("inbox-skel-a".into(), k), window, cx).size(px(AVATAR)).rounded(px(radius::FULL)))
                        .child(div().flex_1().flex().flex_col().gap(px(8.)).child(ui::ink::skeleton(ElementId::NamedInteger("inbox-skel-b".into(), k), window, cx).h(px(10.)).w(px(120.))).child(ui::ink::skeleton(ElementId::NamedInteger("inbox-skel-c".into(), k), window, cx).h(px(9.)).w(px(180.))))
                }))
                .into_any_element();
        };
        if self.inbox_filter.is_empty() {
            let state = self.inbox.clone();
            return div().relative().size_full().child(list(state.clone(), cx.processor(|this, ix, window, cx| this.ink_inbox_row(ix, window, cx))).size_full()).child(gpui_kit::base::Scrollbar::vertical(&state)).into_any_element();
        }
        // Searching covers every chat: keep loading pages while there are more.
        self.load_older(cx);
        let hits = self.inbox_hits(cx);
        let more = self.inbox_next.is_some();
        let rows: Vec<AnyElement> = hits.iter().map(|&ix| self.ink_inbox_row(ix, window, cx)).collect();
        let empty = rows.is_empty();
        div()
            .id("inbox-hits")
            .size_full()
            .overflow_y_scroll()
            .children(rows)
            .when(empty, |d| d.child(div().py(px(32.)).flex().justify_center().ink(T::Body).text_color(i.text3).child(if more { "Looking through older chats…" } else { "No chats match" })))
            .into_any_element()
    }

    /// One chat: avatar 46 (story ring, online dot), name and time on the first line, the preview
    /// (or "typing") and the unread count on the second. Instant hover wash, ripple, selection in
    /// the accent; right-click for Pin · Mute · Delete; hovering fetches the chat ahead.
    pub(crate) fn ink_inbox_row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.threads.as_ref().is_some_and(|v| ix + 4 >= v.len()) {
            self.load_older(cx);
        }
        let i = ink();
        let t = ui::theme(cx).clone();
        let Some(thread) = self.threads.as_ref().and_then(|v| v.get(ix)).cloned() else { return div().into_any_element() };
        let id = thread.id;
        let selected = self.pane.as_ref().is_some_and(|p| p.thread.id == id);
        let typing = crate::classic::presence::typing_in(cx, id).is_some();
        let u = user(cx, thread.user).clone();
        // The online dot's ring and the story ring's gap are in the list's colour.
        let bg = i.window;
        // A face with a story opens the story; without one, the person's profile.
        let has_story = crate::classic::feed::story_of(cx, thread.user).is_some();
        let face = if thread.members.len() <= 1 {
            story_face(("inbox-story", id), thread.user, AVATAR, bg, |s, cx| {
                let av = user_avatar(&u, s, window, cx);
                if has_story { av.into_any_element() } else { crate::classic::widgets::profile_link(ElementId::NamedInteger("inbox-face".into(), id), u.id, av).into_any_element() }
            }, cx)
        } else {
            group_face(&thread, AVATAR, bg, window, cx)
        };
        let active = active_of(cx, &thread);
        let avatar = presence(face, AVATAR, active == Some(0), bg, &t);
        let muted = self.mute.get(&id).copied().unwrap_or(thread.muted);
        let preview: AnyElement = match active {
            _ if typing => div().flex().items_center().gap(px(6.)).text_color(i.accent).child("typing").child(typing_dots(i.accent, window, cx)).into_any_element(),
            Some(a) if !thread.unread => div().child(active_label(a)).into_any_element(),
            _ if thread.unread_count > 1 => div().child(format!("{} new messages", thread.unread_count)).into_any_element(),
            _ => crate::classic::widgets::emoji_line(&thread.preview, 14., cx).into_any_element(),
        };
        let badge: Option<AnyElement> = match (thread.unread, thread.unread_count) {
            (true, n) if n > 0 => Some(count_pill(n, muted)),
            (true, _) => Some(div().size(px(9.)).rounded(px(radius::FULL)).bg(if muted { i.wash3 } else { i.accent }).into_any_element()),
            _ => None,
        };
        // Long names fade out at the edge (no "…"): a 24 px ramp into the row's current colour.
        let base = if self.dock { i.overlay } else { i.window };
        let solid = |c: gpui_kit::Hsla| ui::ink::theme::mix(base, gpui_kit::Hsla { a: 1., ..c }, c.a);
        let (rest, over) = if selected { (solid(i.selected), solid(i.selected)) } else { (base, solid(i.hover)) };
        let ramp = |c: gpui_kit::Hsla| gpui_kit::linear_gradient(90., gpui_kit::linear_color_stop(c.opacity(0.), 0.), gpui_kit::linear_color_stop(c, 1.));
        let name_el = div()
            .flex_1()
            .min_w_0()
            .relative()
            .overflow_hidden()
            .whitespace_nowrap()
            .ink(T::BodyStrong)
            .text_color(i.text)
            .child(thread_name(cx, &thread))
            .child(div().absolute().top_0().bottom_0().right_0().w(px(24.)).bg(ramp(rest)).group_hover("inbox-row", move |s| s.bg(ramp(over))));
        let row_id = ElementId::NamedInteger("inbox-row".into(), id);
        let el = div()
            .id(row_id.clone())
            .group("inbox-row")
            .relative()
            .w_full()
            .h(px(ROW))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded(px(radius::R12))
            .when(selected, |d| d.bg(i.selected))
            .when(!selected, |d| d.hover(|s| s.bg(ink().hover)))
            .role(gpui_kit::Role::ListBoxOption);
        let row = ripple(el, (row_id, "ripple"), radius::R12, i.ripple, window, cx)
            .on_hover(cx.listener(move |this, h: &bool, _, cx| {
                this.hovered = h.then_some(id);
                if *h {
                    this.prefetch(id, cx);
                }
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, e: &gpui_kit::MouseDownEvent, _, cx| {
                let (pinned, muted) = (thread.pinned, this.mute.get(&id).copied().unwrap_or(thread.muted));
                let me = cx.weak_entity();
                let act = |f: fn(&mut Self, u64, &mut Context<Self>)| {
                    let me = me.clone();
                    move |cx: &mut gpui_kit::App| drop(me.update(cx, |this, cx| f(this, id, cx)))
                };
                let items = vec![
                    crate::classic::ctxmenu::item(if pinned { "Unpin" } else { "Pin" }, act(Self::toggle_pin)),
                    crate::classic::ctxmenu::item(if muted { "Unmute" } else { "Mute" }, act(Self::toggle_mute)),
                    crate::classic::ctxmenu::item("Delete chat", act(Self::delete_chat)).danger(),
                ];
                crate::classic::shell::context_menu(cx, e.position, items);
            }))
            .on_click(cx.listener(move |this, _, window, cx| this.open_thread(id, window, cx)))
            .child(avatar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(name_el)
                            .when(thread.pinned, |d| d.child(glyph("bookmark", 12.).text_color(i.text3)))
                            .when(muted, |d| d.child(glyph("bell-off", 12.).text_color(i.text3)))
                            .child(div().flex_shrink_0().ink(T::Sm).tnum().text_color(if thread.unread && !muted { i.accent } else { i.text3 }).child(SharedString::from(mock::relative_time(thread.last_at).to_string()))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().ink(T::Body).text_color(if thread.unread { i.text } else { i.text2 }).child(preview))
                            .children(badge),
                    ),
            );
        // The list sizes rows to their content: this keeps each one the column's full width.
        div().w_full().px(px(6.)).child(row).into_any_element()
    }

    // ------------------------------------------------------------------ requests

    /// Message requests, Instagram's way: "Hidden requests" (its own folder) on top, then each
    /// request with Accept. Opening one shows the chat without accepting it.
    fn ink_requests(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let i = ink();
        let hidden = self.show_hidden;
        let list = if hidden { Some(self.hidden_threads.clone()) } else { self.request_threads.clone() };
        let header = div()
            .flex_shrink_0()
            .h(px(64.))
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(6.))
            .child(IconButton::new("requests-back", "arrow-left").size(32.).on_surface(i.window).tooltip("Back").on_click(cx.listener(|this, _, _, cx| {
                if this.show_hidden {
                    this.show_hidden = false;
                } else {
                    this.requests = false;
                }
                cx.notify();
            })))
            .child(div().ink(T::Title).text_color(i.text).child(if hidden { "Hidden requests" } else { "Requests" }));
        let row = |th: mock::Thread, window: &mut Window, cx: &mut Context<Self>| -> AnyElement {
            let u = user(cx, th.user).clone();
            let (open, accept) = (th.clone(), th.clone());
            let id = ElementId::NamedInteger("ink-request".into(), th.id);
            let el = div()
                .id(id.clone())
                .w_full()
                .h(px(ROW))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(12.))
                .rounded(px(radius::R12))
                .hover(|s| s.bg(ink().hover))
                .role(gpui_kit::Role::ListBoxOption);
            ripple(el, (id, "ripple"), radius::R12, i.ripple, window, cx)
                .on_click(cx.listener(move |this, _, window, cx| {
                    let list = this.threads.get_or_insert_with(Vec::new);
                    if !list.iter().any(|t| t.id == open.id) {
                        list.push(open.clone());
                        this.inbox.splice(list.len() - 1..list.len() - 1, 1);
                    }
                    this.open_thread(open.id, window, cx);
                }))
                .child(if th.members.len() > 1 { group_face(&th, AVATAR, i.window, window, cx).into_any_element() } else { user_avatar(&u, AVATAR, window, cx).into_any_element() })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(div().truncate().ink(T::BodyStrong).text_color(i.text).child(thread_name(cx, &th)))
                        .child(div().truncate().ink(T::Sm).text_color(i.text2).child(format!("{} · {}", th.preview, mock::relative_time(th.last_at)))),
                )
                .child(Button::new(ElementId::NamedInteger("ink-accept".into(), th.id), "Accept").primary().size(28.).on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.accept_request(accept.clone(), window, cx);
                })))
                .into_any_element()
        };
        let mut body: Vec<AnyElement> = Vec::new();
        if hidden {
            body.push(div().px(px(16.)).pb(px(8.)).ink(T::Sm).text_color(i.text2).child("Requests that may be offensive or unwanted are moved here. They won't know you've seen them unless you accept.").into_any_element());
        } else if !self.hidden_threads.is_empty() || self.request_threads.is_some() {
            let n = self.hidden_threads.len();
            let el = div()
                .id("ink-hidden-requests")
                .w_full()
                .h(px(ROW))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(12.))
                .rounded(px(radius::R12))
                .hover(|s| s.bg(ink().hover))
                .role(gpui_kit::Role::Button);
            body.push(
                div()
                    .px(px(6.))
                    .child(
                        ripple(el, (ElementId::Name("ink-hidden-requests".into()), "ripple"), radius::R12, i.ripple, window, cx)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_hidden = true;
                                cx.notify();
                            }))
                            .child(div().size(px(AVATAR)).flex_shrink_0().rounded(px(radius::FULL)).bg(i.wash2).flex().items_center().justify_center().child(glyph("eye-off", 20.).text_color(i.text2)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(div().ink(T::BodyStrong).text_color(i.text).child("Hidden requests"))
                                    .child(div().ink(T::Sm).text_color(i.text2).child(if n == 0 { "None right now".to_string() } else if n == 1 { "1 request".to_string() } else { format!("{n} requests") })),
                            )
                            .child(glyph("chevron-right", 16.).text_color(i.text3)),
                    )
                    .into_any_element(),
            );
        }
        match list {
            None => {
                for k in 0..6u64 {
                    body.push(
                        div()
                            .h(px(ROW))
                            .px(px(16.))
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(ui::ink::skeleton(("req-skel-a", k), window, cx).size(px(AVATAR)).rounded(px(radius::FULL)))
                            .child(div().flex().flex_col().gap(px(6.)).child(ui::ink::skeleton(("req-skel-b", k), window, cx).w(px(140.)).h(px(12.))).child(ui::ink::skeleton(("req-skel-c", k), window, cx).w(px(200.)).h(px(10.))))
                            .into_any_element(),
                    );
                }
            }
            Some(l) if l.is_empty() => {
                let (title, sub): (&str, SharedString) = match (&self.request_err, hidden) {
                    (Some(e), _) => ("Couldn't load requests", e.clone().into()),
                    (None, true) => ("No hidden requests", "Nothing has been filtered.".into()),
                    (None, false) => ("No message requests", "Messages from people you don't follow show up here.".into()),
                };
                body.push(
                    div()
                        .pt(px(48.))
                        .px(px(24.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(6.))
                        .child(div().size(px(56.)).mb(px(6.)).rounded(px(radius::FULL)).bg(i.wash2).flex().items_center().justify_center().child(glyph(if hidden { "eye-off" } else { "message-circle" }, 24.).text_color(i.text2)))
                        .child(div().ink(T::BodyStrong).text_color(i.text).child(title))
                        .child(div().ink(T::Sm).text_color(i.text2).text_center().child(sub))
                        .into_any_element(),
                );
            }
            Some(l) => body.extend(l.into_iter().map(|th| div().w_full().px(px(6.)).child(row(th, window, cx)).into_any_element())),
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(div().id("ink-requests").flex_1().min_h_0().overflow_y_scroll().pb(px(12.)).children(body))
            .into_any_element()
    }

    // ------------------------------------------------------------------ chat

    fn ink_empty(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let i = ink();
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .child(div().size(px(64.)).mb(px(8.)).rounded(px(radius::FULL)).bg(i.wash2).flex().items_center().justify_center().child(glyph("send", 28.).text_color(i.text2)))
            .child(div().ink(T::Title).text_color(i.text).child("Your messages"))
            .child(div().ink(T::Body).text_color(i.text2).child("Pick a chat, or start a new one."))
            .child(div().mt(px(8.)).child(Button::new("send-message", "New message").primary().on_click(cx.listener(|this, _, w, cx| this.open_new_message(w, cx)))))
            .into_any_element()
    }

    fn ink_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // Chat-to-chat: the new one rises in (the shared springs in `render` drive it).
        let appear = self.pane.as_ref().map_or(1.0, |p| p.appear.value());
        let header = self.ink_header(window, cx);
        let body = self.ink_body(window, cx);
        let composer = self.ink_composer(window, cx);
        let (call, search) = {
            let p = self.pane.as_ref().expect("pane");
            let w = ui::zoom::viewport(window).width - crate::ink::RAIL_W - self.inbox_w;
            (crate::classic::call::panel(p.thread.id, w, false, window, cx), self.search_bar(window, cx))
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .children(call)
            .children(search)
            .child(div().flex_1().min_h_0().relative().top(px(if motion::reduced_motion() { 0. } else { (1. - appear) * 6. })).opacity(appear).child(body))
            .child(composer)
            .into_any_element()
    }

    /// 54 tall: avatar 36, name `lg`, status `sm` (active / typing / members); call, details, more.
    fn ink_header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let i = ink();
        let t = ui::theme(cx).clone();
        let p = self.pane.as_ref().expect("pane");
        let thread = p.thread.clone();
        let u = user(cx, thread.user).clone();
        let group = is_group(&thread);
        let active = active_of(cx, &thread);
        let typing = crate::classic::presence::typing_in(cx, thread.id).is_some();
        let status: AnyElement = if typing {
            div().flex().items_center().gap(px(6.)).text_color(i.accent).child("typing").child(typing_dots(i.accent, window, cx)).into_any_element()
        } else if group {
            // A group: when someone in it was last active, else how many are in it.
            div().child(active.map_or_else(|| format!("{} members", p.people().len() + 1), active_label)).into_any_element()
        } else {
            div().child(active.map_or_else(|| format!("@{}", u.username), active_label)).into_any_element()
        };
        let face = if group { presence(group_face(&thread, 36., i.page, window, cx), 36., active == Some(0), i.page, &t).into_any_element() } else { presence(story_face(("header-story", u.id), u.id, 36., i.page, |s, cx| crate::classic::widgets::profile_link("thread-header-avatar", u.id, user_avatar(&u, s, window, cx)).into_any_element(), cx), 36., active == Some(0), i.page, &t).into_any_element() };
        // A call that started here and hasn't ended (on your phone, say): calling joins it.
        let ongoing = !crate::classic::call::is_active(cx)
            && p.messages.iter().rev().find(|m| matches!(m.body, MessageBody::Call { .. })).is_some_and(|m| matches!(m.body, MessageBody::Call { ended: false, missed: false, .. }) && mock::now() - m.sent_at < 4 * 3600);
        let details_open = self.details_shown(window);
        let (t1, t2, t3) = (thread.clone(), thread.clone(), thread.id);
        div()
            .h(px(54.))
            .flex_shrink_0()
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(10.))
            .border_b_1()
            .border_color(i.edge)
            .child(face)
            .child({
                // The name opens their profile (a group's: its details).
                let names = div().min_w_0().flex().flex_col().child(div().truncate().ink(T::Lg).text_color(i.text).hover(|s| s.underline()).child(thread_name(cx, &thread))).child(div().ink(T::Sm).text_color(i.text2).child(status));
                let link: AnyElement = if group {
                    div()
                        .id("header-names")
                        .cursor_pointer()
                        .min_w_0()
                        .child(names)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.details = Some(!this.details_shown(window));
                            cx.notify();
                        }))
                        .into_any_element()
                } else {
                    crate::classic::widgets::profile_link("header-names", u.id, names).into_any_element()
                };
                div().flex_1().min_w_0().flex().child(link)
            })
            .when(!is_draft(thread.id) && ongoing, |d| d.child(Button::new("call-join", "Join call").icon("phone").size(28.).primary().on_click(move |_, _, cx| crate::classic::call::join(cx, &t1))))
            .when(!is_draft(thread.id) && !ongoing, |d| d.child(IconButton::new("call-start", "phone").size(32.).tooltip("Start voice call").on_click(move |_, _, cx| crate::classic::call::start(cx, &t2))))
            .child(IconButton::new("info", "info").size(32.).selected(details_open).tooltip("Details").on_click(cx.listener(|this, _, window, cx| {
                this.details = Some(!this.details_shown(window));
                cx.notify();
            })))
            .child(IconButton::new("chat-more", "ellipsis").size(32.).tooltip("More").on_click(cx.listener(move |this, e: &gpui_kit::ClickEvent, window, cx| {
                let (pinned, muted) = (this.pane.as_ref().is_some_and(|p| p.thread.pinned), this.mute.get(&t3).copied().unwrap_or(false));
                let me = cx.weak_entity();
                let act = |f: fn(&mut Self, u64, &mut Context<Self>)| {
                    let me = me.clone();
                    move |cx: &mut gpui_kit::App| drop(me.update(cx, |this, cx| f(this, t3, cx)))
                };
                let me2 = me.clone();
                let win = window.window_handle();
                let items = vec![
                    crate::classic::ctxmenu::item("Search in chat", move |cx| drop(win.update(cx, |_, w, cx| drop(me2.update(cx, |this, cx| this.open_search(w, cx)))))),
                    crate::classic::ctxmenu::item(if pinned { "Unpin" } else { "Pin" }, act(Self::toggle_pin)),
                    crate::classic::ctxmenu::item(if muted { "Unmute" } else { "Mute" }, act(Self::toggle_mute)),
                    crate::classic::ctxmenu::item("Delete chat", act(Self::delete_chat)).danger(),
                ];
                crate::classic::shell::context_menu(cx, e.position(), items);
            })))
            .into_any_element()
    }

    /// The thread, the jump button (with the unread count) and the date pill while scrolling.
    fn ink_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let i = ink();
        let p = self.pane.as_ref().expect("pane");
        if p.loading {
            return div()
                .size_full()
                .p(px(16.))
                .flex()
                .flex_col()
                .justify_end()
                .gap(px(6.))
                .children((0..6u64).map(|k| {
                    let mine = k % 3 == 1;
                    div().flex().when(mine, |d| d.justify_end()).child(ui::ink::skeleton(ElementId::NamedInteger("msg-skel".into(), k), window, cx).h(px(36.)).w(px(120. + (k * 37 % 140) as f32)).rounded(px(radius::R16)))
                }))
                .into_any_element();
        }
        let state = p.list.clone();
        let (unread, jump) = (p.unread, p.pill.value().max(p.down.value()));
        // Date pill: the time label above the first row on screen, while scrolling and 1 s after.
        let top = state.logical_scroll_top();
        let label = p.rows[..=top.item_ix.min(p.rows.len().saturating_sub(1))].iter().rev().find_map(|r| match r {
            Row::Time(l) => Some(l.clone()),
            _ => None,
        });
        let scroll_y = state.scroll_px_offset_for_scrollbar().y.as_f32();
        let pill_state = window.use_keyed_state("ink-date-pill", cx, |_, _| (0f32, None::<Instant>));
        let since = pill_state.update(cx, |(y, at), _| {
            if (*y - scroll_y).abs() > 0.5 {
                *y = scroll_y;
                *at = Some(Instant::now());
            }
            *at
        });
        let pill_o = match since.map(|t| t.elapsed()) {
            Some(e) if e < Duration::from_millis(1000) => 1.,
            Some(e) if e < Duration::from_millis(1200) => 1. - (e.as_secs_f32() - 1.) / 0.2,
            _ => 0.,
        };
        if pill_o > 0. {
            window.request_animation_frame();
        }
        div()
            .size_full()
            .relative()
            // Breathing room above the composer for the newest message.
            .pb(px(12.))
            .child(list(state.clone(), cx.processor(|this, ix, window, cx| this.render_row(ix, window, cx))).size_full())
            .child(gpui_kit::base::Scrollbar::vertical(&state))
            .when(pill_o > 0. && label.is_some(), |d| {
                d.child(div().absolute().top(px(10.)).left_0().right_0().flex().justify_center().child(div().opacity(pill_o).h(px(24.)).px(px(10.)).flex().items_center().rounded(px(radius::FULL)).bg(i.overlay).border_1().border_color(i.edge).shadow(shadow_md()).ink(T::Sm).text_color(i.text2).child(label.unwrap_or_default())))
            })
            .when(jump > 0.01, |d| {
                let rise = if motion::reduced_motion() { 0. } else { 8. * (1. - jump) };
                d.child(
                    div()
                        .absolute()
                        .right(px(16.))
                        .bottom(px(12. - rise))
                        .opacity(jump)
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.))
                        .when(unread > 0, |d| d.child(count_pill(unread as u32, false)))
                        .child(
                            div()
                                .id("jump-down")
                                .size(px(40.))
                                .rounded(px(radius::FULL))
                                .bg(i.overlay)
                                .border_1()
                                .border_color(i.edge)
                                .shadow(shadow_md())
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|s| s.bg(ink().wash3))
                                .role(gpui_kit::Role::Button)
                                .aria_label("Jump to the newest message")
                                .on_click(cx.listener(|this, _, _, cx| this.jump_down(cx)))
                                .child(glyph("chevron-down", 18.).text_color(i.text)),
                        ),
                )
            })
            .into_any_element()
    }

    /// The docked composer: a bar across the chat, the field in a well (radius 20, 40 to 224 then
    /// it scrolls), attach and GIF on the left, emoji then send / voice in one slot on the right.
    fn ink_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let i = ink();
        let send = self.send.value().clamp(0., 1.);
        let pick = self.emoji_p.value();
        let picker = (pick > 0.01).then(|| {
            let this = cx.entity().downgrade();
            div()
                .id("composer-emoji")
                .absolute()
                .right(px(12.))
                .bottom(px(60. - (1.0 - pick) * 6.))
                .opacity(pick)
                .on_mouse_down_out(cx.listener(|this, _, _, cx| this.toggle_emoji(false, cx)))
                .child(crate::classic::emoji_picker::picker("compose-picker", move |e, window, cx| {
                    let _ = this.update(cx, |v, cx| {
                        v.composer.update(cx, |c, cx| {
                            c.insert(e.to_string(), window, cx);
                            c.focus(window, cx);
                        });
                        v.set_has_text(true, cx);
                    });
                }, window, cx))
        });
        // Reply / edit strip: a 2 px accent bar, what it's about, and a way out.
        let strip = |label: SharedString, close: AnyElement| {
            div()
                .mx(px(4.))
                .mb(px(6.))
                .h(px(36.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(10.))
                .child(div().w(px(2.)).h(px(24.)).rounded(px(1.)).bg(ink().accent))
                .child(div().flex_1().min_w_0().truncate().ink(T::Sm).text_color(ink().text2).child(label))
                .child(close)
        };
        let editing = self.editing.map(|_| {
            strip(
                "Editing message".into(),
                IconButton::new("cancel-edit", "x").size(28.).on_surface(i.window).tooltip("Cancel edit").on_click(cx.listener(|this, _, window, cx| {
                    this.editing = None;
                    this.composer.update(cx, |c, cx| c.set_value("", window, cx));
                    this.set_has_text(false, cx);
                    cx.notify();
                })).into_any_element(),
            )
        });
        let reply = self.reply_to.clone().map(|name| {
            strip(
                format!("Replying to {name}").into(),
                IconButton::new("cancel-reply", "x").size(28.).on_surface(i.window).tooltip("Cancel reply").on_click(cx.listener(|this, _, _, cx| {
                    this.reply_to = None;
                    this.reply_msg = None;
                    cx.notify();
                })).into_any_element(),
            )
        });
        // The strip folds open (height 0 → 42, 260 ms) and its content fades in once there's room;
        // closing reverses it, so the last label is kept around while it folds shut.
        let label = self.editing.map(|_| SharedString::from("Editing message")).or_else(|| self.reply_to.as_ref().map(|n| format!("Replying to {n}").into()));
        let current = editing.or(reply);
        let fold = window.use_keyed_state("composer-strip", cx, |_, _| (Tween::new(0.0f32), SharedString::default()));
        let (p, moving, last) = fold.update(cx, |(t, last), _| {
            let to = if label.is_some() { 1. } else { 0. };
            if t.target() != to {
                t.animate_to(to, ms(260), Ease::Out(3));
            }
            if let Some(l) = &label {
                *last = l.clone();
            }
            let m = t.tick();
            (t.value(), m, last.clone())
        });
        motion::drive(window, moving);
        let strip_el = current
            .map(|s| s.into_any_element())
            .or_else(|| (p > 0.01).then(|| strip(last, div().size(px(28.)).into_any_element()).into_any_element()))
            .map(|el| div().h(px(42. * p)).overflow_hidden().opacity(((p - 0.4) / 0.6).clamp(0., 1.)).child(el));
        let gif_panel = self.gif_panel(window, cx);
        let recording_bar = self.recording_bar(window, cx);
        let tray = self.attachment_tray(window, cx);
        // Send and voice share one slot: the arrow grows in from 80% as text appears, the mic out.
        let reduced = motion::reduced_motion();
        let size = |v: f32| if reduced { 32. } else { 32. * (0.8 + 0.2 * v) };
        let slot = div()
            .relative()
            .size(px(36.))
            .flex_shrink_0()
            .when(send < 0.99, |d| {
                d.child(div().absolute().inset_0().flex().items_center().justify_center().opacity(1. - send).child(IconButton::new("mic", "mic").size(size(1. - send)).round().on_surface(i.window).tooltip("Voice message").on_click(cx.listener(|this, _, _, cx| this.start_recording(cx)))))
            })
            .when(send > 0.01, |d| {
                d.child(
                    div().absolute().inset_0().flex().items_center().justify_center().opacity(send).child(
                        div()
                            .id("send")
                            .size(px(size(send)))
                            .rounded(px(radius::FULL))
                            .bg(i.accent)
                            .hover(|s| s.bg(ink().accent_hover))
                            .flex()
                            .items_center()
                            .justify_center()
                            .role(gpui_kit::Role::Button)
                            .aria_label("Send")
                            .on_click(cx.listener(|this, _, window, cx| this.send_message(window, cx)))
                            .child(glyph("send-horizontal", 16.).text_color(i.on_accent)),
                    ),
                )
            });
        div()
            .flex_shrink_0()
            .relative()
            .px(px(10.))
            .pt(px(8.))
            .pb(px(10.))
            .bg(i.window)
            .border_t_1()
            .border_color(i.edge)
            .children(picker)
            .children(gif_panel)
            .children(recording_bar)
            .children(tray)
            .children(strip_el)
            .key_context("Composer")
            .on_action(cx.listener(|this, _: &PasteMedia, window, cx| {
                if !this.paste_media(cx)
                    && let Some(text) = cx.read_from_clipboard().and_then(|c| c.text())
                {
                    this.composer.update(cx, |c, cx| c.replace(text, window, cx));
                }
            }))
            .when(self.recording.is_none(), |d| {
                d.child(
                    div()
                        .flex()
                        .items_end()
                        .gap(px(4.))
                        .child(IconButton::new("photo", "image").size(36.).round().on_surface(i.window).tooltip("Attach photo or video").on_click(cx.listener(|this, _, _, cx| this.pick_photo(cx))))
                        .child(IconButton::new("sticker", "sticker").size(36.).round().on_surface(i.window).tooltip("GIF").on_click(cx.listener(|this, _, window, cx| this.toggle_gifs(window, cx))))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .min_h(px(40.))
                                .max_h(px(224.))
                                .px(px(14.))
                                .py(px(10.))
                                .flex()
                                .items_center()
                                .rounded(px(20.))
                                .bg(i.wash1)
                                .border_1()
                                .border_color(i.edge)
                                .overflow_hidden()
                                .ink(T::Msg)
                                .text_color(i.text)
                                .child(div().w_full().child(Textarea::new(&self.composer).token(crate::classic::messages::emoji_token))),
                        )
                        .child(IconButton::new("emoji", "smile").size(36.).round().on_surface(i.window).tooltip("Emoji").on_click(cx.listener(|this, _, _, cx| this.toggle_emoji(true, cx))))
                        .child(slot),
                )
            })
            .into_any_element()
    }

    /// Details beside the chat on their own card: the space opens first (280 ms), the content
    /// arrives into it; closing, the content leaves first.
    fn ink_details(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.pane.is_some() && self.details_shown(window);
        let st = window.use_keyed_state("ink-details", cx, move |_, _| (Tween::new(if open { 1.0f32 } else { 0. }), Tween::fade(if open { 1.0f32 } else { 0. }), open));
        let (space, content, moving) = st.update(cx, |(space, content, was), _| {
            if *was != open {
                *was = open;
                if open {
                    space.animate_to(1., feel::PANEL.0, feel::PANEL.1);
                    content.animate_after(1., ms(120), ms(180), Ease::Out(3));
                } else {
                    content.animate_to(0., ms(90), Ease::In(2));
                    space.animate_after(0., ms(90), ms(240), Ease::PANEL);
                }
            }
            let m = space.tick() | content.tick();
            (space.value(), content.value(), m)
        });
        motion::drive(window, moving);
        if space < 0.001 || self.pane.is_none() {
            return None;
        }
        let i = ink();
        const W: f32 = 320.;
        Some(
            div()
                .w(px((W + 4.) * space - 4.).max(px(0.)))
                .h_full()
                .flex_shrink_0()
                .overflow_hidden()
                .child(
                    div()
                        .w(px(W))
                        .h_full()
                        .rounded(px(radius::R12))
                        .bg(i.page)
                        .border_1()
                        .border_color(i.edge)
                        .overflow_hidden()
                        .relative()
                        .top(px(if motion::reduced_motion() { 0. } else { 6. * (1. - content) }))
                        .opacity(content)
                        .child(self.details_view(window, cx)),
                )
                .into_any_element(),
        )
    }
}

impl MessagesView {
    /// Home's floating Messages panel body (the shell draws its header): the inbox, or one chat
    /// with its own composer. Same state and handlers as the Messages page.
    /// New message, a note, forwarding: over the whole window, from the page or the dock alike.
    fn ink_dialogs(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let new_msg = self.new_msg.is_some().then(|| self.new_message_view(window, cx));
        [new_msg, self.note_popup(window, cx), self.forward_view(window, cx)].into_iter().flatten().map(|e| crate::classic::shell::full_window(e, window)).collect()
    }

    pub(crate) fn render_dock(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let dialogs = self.ink_dialogs(window, cx);
        if self.pane.is_none() {
            return div().size_full().pt(px(4.)).child(self.ink_inbox(window, cx)).children(dialogs).into_any_element();
        }
        let appear = self.pane.as_ref().map_or(1.0, |p| p.appear.value());
        let body = self.ink_body(window, cx);
        let composer = self.ink_composer(window, cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex_1().min_h_0().relative().top(px(if motion::reduced_motion() { 0. } else { (1. - appear) * 6. })).opacity(appear).child(body))
            .child(composer)
            .children(dialogs)
            .into_any_element()
    }
}
