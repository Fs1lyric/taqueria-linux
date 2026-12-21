//! Notifications (the heart): what others did, grouped by when. Rows 56: avatar 40 (opens the
//! profile), the sentence with the name bold and emoji drawn, time, then a post thumbnail or a
//! Follow / Follow Back button. The whole row opens the story frame, the post, or the person.
//! Follow requests sit on top, collapsed into one row that unfolds. Same data as classic
//! (`data::Notifications`, `data::FollowRequests`); "Your activity" (your own likes) is separate.

use gpui_kit::{AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, img, prelude::FluentBuilder};
use motion::{Ease, Tween, ms};
use ui::{
    ink::{Button, InkText, Kind, T, avatar, feel, glyph, ink, radius, ripple, skeleton},
    px,
};

use crate::{
    data::{ActivityItem, FollowRequests, Notifications, user},
    images::{self, ImageKey},
};

const ROW_H: f32 = 56.;
const AV: f32 = 40.;

fn face(id: u64, window: &Window, cx: &mut App) -> AnyElement {
    let u = user(cx, id).clone();
    let image = images::get(ImageKey::new(u.avatar_seed, AV, AV, window.scale_factor() * ui::zoom::zoom()), cx);
    avatar(image, &u.initials(), AV, None)
}

/// The avatar opens the person (the row itself may open a post).
fn profile_face(key: (&'static str, u64), id: u64, window: &Window, cx: &mut App) -> AnyElement {
    div()
        .id(ElementId::NamedInteger(key.0.into(), key.1))
        .rounded(px(radius::FULL))
        .child(face(id, window, cx))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            crate::classic::shell::open_profile(cx, id);
        })
        .into_any_element()
}

/// A full-width row with the instant hover wash and the press ripple.
fn row_shell(id: ElementId, window: &mut Window, cx: &mut App) -> gpui_kit::Stateful<gpui_kit::Div> {
    let el = div().id(id.clone()).relative().min_h(px(ROW_H)).mx(px(6.)).px(px(10.)).py(px(8.)).flex().items_center().gap(px(12.)).rounded(px(radius::R8)).hover(|s| s.bg(ink().hover));
    ripple(el, (id, "ripple"), radius::R8, ink().ripple, window, cx)
}

pub fn view(window: &mut Window, cx: &mut App) -> AnyElement {
    crate::data::ensure_notifications(cx);
    let i = ink();
    let mut list = div().id("ink-notifications").size_full().overflow_y_scroll().py(px(6.)).flex().flex_col().children(requests(window, cx));
    let Some(items) = cx.global::<Notifications>().0.clone() else {
        // The rows' shapes (the skeleton waits 150 ms before it pulses).
        return list
            .children((0..7u64).map(|k| {
                div()
                    .h(px(ROW_H))
                    .px(px(16.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(skeleton(ElementId::NamedInteger("ntf-skel-av".into(), k), window, cx).size(px(AV)).rounded(px(radius::FULL)))
                    .child(div().flex_1().flex().flex_col().gap(px(6.)).child(skeleton(ElementId::NamedInteger("ntf-skel-a".into(), k), window, cx).w(px(180.)).h(px(10.))).child(skeleton(ElementId::NamedInteger("ntf-skel-b".into(), k), window, cx).w(px(90.)).h(px(8.))))
            }))
            .into_any_element();
    };
    if items.is_empty() {
        let why = cx.global::<Notifications>().1.clone();
        return list
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .px(px(24.))
                    .pt(px(64.))
                    .child(glyph(if why.is_some() { "triangle-alert" } else { "bell" }, 28.).text_color(i.text3))
                    .child(div().ink(T::Lg).text_color(i.text).child(if why.is_some() { "Couldn't load notifications" } else { "No notifications yet" }))
                    .child(div().ink(T::Body).text_color(i.text2).text_center().child(why.clone().unwrap_or_else(|| "Likes, comments and new followers show up here.".into())))
                    .when(why.is_some(), |d| {
                        d.child(Button::new("ntf-retry", "Try again").on_click(|_, _, cx| {
                            cx.remove_global::<Notifications>();
                            cx.refresh_windows();
                        }))
                    }),
            )
            .into_any_element();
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
    for (ix, a) in items.iter().enumerate() {
        let b = bucket(a.at);
        if b != current {
            list = list.child(div().px(px(16.)).pt(px(if current.is_empty() { 6. } else { 14. })).pb(px(4.)).ink(T::Xs).text_color(i.text3).child(b));
            current = b;
        }
        list = list.child(feel::enter(ElementId::NamedInteger("ntf-in".into(), ix as u64), ix, notification(ix, a, window, cx), window, cx));
    }
    list.into_any_element()
}

fn notification(ix: usize, a: &ActivityItem, window: &mut Window, cx: &mut App) -> AnyElement {
    let i = ink();
    let u = user(cx, a.user).clone();
    // Instagram's sentence starts with the username: bold it, emoji drawn as images.
    let bold = if a.text.starts_with(&*u.username) { u.username.len() } else { 0 };
    let sentence = div()
        .flex_1()
        .min_w_0()
        .ink(T::Body)
        .text_color(i.text)
        .child(ui::emoji_text(format!("{} ", a.text)).bold_prefix(bold))
        .child(div().ink(T::Sm).tnum().text_color(i.text3).child(SharedString::from(mock::relative_time(a.at).to_string())));
    let scale = window.scale_factor() * ui::zoom::zoom();
    let trailing: Option<AnyElement> = match (a.following, a.thumb) {
        (Some(loaded), _) => {
            let (uid, following) = (a.user, crate::data::is_following(cx, a.user, loaded));
            Some(
                Button::new(ElementId::NamedInteger("ntf-follow".into(), ix as u64), if following { "Following" } else { "Follow Back" })
                    .size(28.)
                    .kind(if following { Kind::Secondary } else { Kind::Primary })
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        crate::data::set_following(cx, uid, !following);
                    })
                    .into_any_element(),
            )
        }
        (None, Some(seed)) => Some(match images::get(ImageKey::new(seed, AV, AV, scale), cx) {
            Some(im) => img(gpui_kit::ImageSource::Render(im)).size(px(AV)).flex_shrink_0().rounded(px(radius::R6)).into_any_element(),
            None => div().size(px(AV)).flex_shrink_0().rounded(px(radius::R6)).bg(i.wash2).into_any_element(),
        }),
        (None, None) => None,
    };
    let (uid, post, story) = (a.user, a.post.clone(), a.story.clone());
    row_shell(ElementId::NamedInteger("ntf-row".into(), ix as u64), window, cx)
        .on_click(move |_, _, cx| crate::classic::panels::open_activity(uid, post.clone(), story.clone(), cx))
        .child(profile_face(("ntf-face", ix as u64), uid, window, cx))
        .child(sentence)
        .children(trailing)
        .into_any_element()
}

/// "Follow requests": one row ("name + 2 others") that unfolds into Confirm / Delete per person.
/// The fold opens its height first and lets the rows arrive into it.
fn requests(window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    crate::data::ensure_follow_requests(cx);
    let ids = cx.global::<FollowRequests>().ids.clone();
    if ids.is_empty() {
        return None;
    }
    let i = ink();
    let open = cx.global::<FollowRequests>().open;
    let fold = window.use_keyed_state("ntf-req-fold", cx, |_, _| Tween::new(0.0f32));
    let (p, moving) = fold.update(cx, |t, _| {
        if open { t.animate_to(1., ms(260), Ease::Out(3)) } else { t.animate_to(0., ms(240), Ease::Out(3)) }
        let m = t.tick();
        (t.value(), m)
    });
    motion::drive(window, moving);
    let first = user(cx, ids[0]).clone();
    let others = ids.len() - 1;
    let summary = if others == 0 { first.username.to_string() } else { format!("{} + {others} other{}", first.username, if others == 1 { "" } else { "s" }) };
    let head = row_shell("ntf-req".into(), window, cx)
        .on_click(|_, _, cx| {
            let r = cx.global_mut::<FollowRequests>();
            r.open = !r.open;
            cx.refresh_windows();
        })
        .child(face(ids[0], window, cx))
        .child(div().flex_1().min_w_0().flex().flex_col().child(div().ink(T::BodyStrong).text_color(i.text).child("Follow requests")).child(div().ink(T::Body).text_color(i.text2).truncate().child(summary)))
        .child(div().flex().items_center().gap(px(8.)).child(ui::ink::count_pill(ids.len() as u32, false)).child(glyph(if open { "chevron-down" } else { "chevron-right" }, 16.).text_color(i.text3)));
    let rows: Vec<AnyElement> = ids
        .iter()
        .map(|&id| {
            let u = user(cx, id).clone();
            div()
                .h(px(ROW_H))
                .mx(px(6.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(profile_face(("ntf-req-face", id), id, window, cx))
                .child(div().flex_1().min_w_0().flex().flex_col().child(div().ink(T::BodyStrong).text_color(i.text).truncate().child(u.username.clone())).child(div().ink(T::Body).text_color(i.text2).truncate().child(u.name.clone())))
                .child(Button::new(ElementId::NamedInteger("req-confirm".into(), id), "Confirm").size(28.).primary().on_click(move |_, _, cx| crate::data::answer_request(id, true, cx)))
                .child(Button::new(ElementId::NamedInteger("req-delete".into(), id), "Delete").size(28.).on_click(move |_, _, cx| crate::data::answer_request(id, false, cx)))
                .into_any_element()
        })
        .collect();
    let full = ids.len() as f32 * ROW_H;
    Some(
        div()
            .pb(px(4.))
            .border_b_1()
            .border_color(i.edge)
            .mb(px(4.))
            .child(head)
            // Space opens first, the rows fade in once most of it is there.
            .when(p > 0.001, |d| d.child(div().h(px(full * p)).overflow_hidden().child(div().opacity(((p - 0.5) / 0.5).clamp(0., 1.)).children(rows))))
            .into_any_element(),
    )
}
