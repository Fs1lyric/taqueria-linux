//! Classic call UI: the incoming ring card, the panel above an open chat, the compact strip
//! elsewhere and the pop-out window. State and actions live in `crate::call`.

use std::sync::Arc;

use gpui_kit::{AnyElement, App, InteractiveElement as _, IntoElement, ParentElement, RenderImage, StatefulInteractiveElement as _, Styled, StyledImage as _, Window, div, img, prelude::FluentBuilder};
use ui::{IconButton, Pressable, Type, TypeExt as _, icon, px, radius, theme};

use crate::classic::{
    data::{Data, user},
    widgets::user_avatar,
};
use crate::call::*;

/// Sicnorp's colour (the third ring button and the "Sicnorped" strip).
fn sicnorp_color() -> gpui_kit::Hsla {
    gpui_kit::rgb(0x4c1fe0).into()
}

/// Pick the call's mic, camera or speaker; ✓ marks the one in use (saved for the next call too).
fn devices_menu(at: gpui_kit::Point<gpui_kit::Pixels>, cx: &mut App) {
    let saved = crate::classic::settings::call_devices();
    let mut items = Vec::new();
    for (kind, which, title) in [("audioinput", "mic", "Microphone"), ("videoinput", "cam", "Camera"), ("audiooutput", "speaker", "Speaker")] {
        let list: Vec<_> = cx.global::<Call>().devices.iter().filter(|d| d.0 == kind).cloned().collect();
        if list.is_empty() {
            continue;
        }
        let current = saved[which].as_str().unwrap_or("default").to_owned();
        items.push(crate::classic::ctxmenu::header(title));
        for (i, (_, id, label)) in list.into_iter().enumerate() {
            // Windows' default is listed as "Default - <device>"; say "Default (<device>)".
            let label = label.strip_prefix("Default - ").map_or(label.clone(), |d| format!("Default ({d})"));
            let on = id == current || (current == "default" && i == 0);
            items.push(
                crate::classic::ctxmenu::item(label, move |cx| {
                    crate::classic::settings::set_call_device(which, &id);
                    cx.global::<Data>().0.clone().call_cmd(&format!("device:{kind}:{id}"));
                })
                .checked(on),
            );
        }
    }
    crate::classic::shell::context_menu(cx, at, items);
}

/// The call in its own small always-on-top window (bottom right), to keep beside a game.
pub fn pop_out(cx: &mut App) {
    if cx.global::<Call>().popped {
        return;
    }
    cx.global_mut::<Call>().popped = true;
    let size = gpui_kit::size(px(480.), px(340.));
    let origin = cx.primary_display().map(|d| {
        let b = d.bounds();
        gpui_kit::point(b.origin.x + b.size.width - size.width - px(24.), b.origin.y + b.size.height - size.height - px(72.))
    });
    let options = gpui_kit::WindowOptions {
        window_bounds: Some(gpui_kit::WindowBounds::Windowed(gpui_kit::Bounds::new(origin.unwrap_or_default(), size))),
        kind: gpui_kit::WindowKind::PopUp,
        // No title bar at all: a reserved one sat over our own drag bar.
        titlebar: None,
        ..Default::default()
    };
    let opened = cx.open_window(options, |window, cx| {
        // Closed by Alt+F4: the call goes back into the app.
        window.on_window_should_close(cx, |_, cx| {
            let c = cx.global_mut::<Call>();
            (c.popped, c.popout) = (false, None);
            cx.refresh_windows();
            true
        });
        gpui_kit::AppContext::new(cx, |_| Popout)
    });
    match opened {
        Ok(w) => cx.global_mut::<Call>().popout = Some(w.into()),
        Err(e) => {
            eprintln!("[call] pop out: {e}");
            cx.global_mut::<Call>().popped = false;
        }
    }
    cx.refresh_windows();
}

struct Popout;

impl gpui_kit::Render for Popout {
    fn render(&mut self, window: &mut Window, cx: &mut gpui_kit::Context<Self>) -> impl IntoElement {
        let t = theme(cx).clone();
        let w = f32::from(ui::zoom::viewport(window).width);
        let c = cx.global::<Call>();
        let (name, thread) = (c.name.clone(), c.thread);
        let body = match thread {
            Some(id) => panel(id, w, true, window, cx),
            None => strip(true, window, cx),
        };
        div()
            .size_full()
            .bg(t.bg_app)
            .border_1()
            .border_color(t.border_subtle)
            .flex()
            .flex_col()
            .child(
                // Drag bar: the window has no frame of its own.
                div()
                    .id("popout-bar")
                    .h(px(32.))
                    .px_2()
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(div().flex_1().h_full().flex().items_center().window_control_area(gpui_kit::WindowControlArea::Drag).type_style(Type::Caption).text_color(t.text_secondary).child(name))
                    .child(IconButton::new("popout-back", "maximize-2").side(14.).tooltip("Back to taqueria").on_click(|_, window, cx| {
                        // Close this window itself, whether or not its handle was recorded.
                        pop_in(cx);
                        window.remove_window();
                        net::tray::show_main_window();
                        open(cx);
                    })),
            )
            .child(div().flex_1().min_h_0().flex().items_center().justify_center().children(body))
    }
}

/// An avatar with Discord's green speaking ring.
fn face(id: Option<u64>, side: f32, speaking: bool, window: &mut Window, cx: &mut App) -> gpui_kit::Div {
    let t = theme(cx).clone();
    let inner = match id {
        Some(u) => {
            let u = user(cx, u).clone();
            user_avatar(&u, side, window, cx).into_any_element()
        }
        None => div().size(px(side)).rounded(radius::FULL).bg(t.surface3).flex().items_center().justify_center().child(icon("phone", side * 0.4, t.text_secondary)).into_any_element(),
    };
    div().p(px(3.)).rounded(radius::FULL).border_2().border_color(if speaking { t.success } else { gpui_kit::transparent_black() }).child(inner)
}

fn controls(cx: &App) -> gpui_kit::Div {
    let t = theme(cx).clone();
    let c = cx.global::<Call>();
    let live = !matches!(c.phase, Phase::Ended | Phase::Incoming);
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .when(live, |d| {
            d.child(
                IconButton::new("call-mute", "mic")
                    .color(if c.muted { t.danger } else { t.text })
                    .fill(t.surface3)
                    .tooltip(if c.muted { "Unmute" } else { "Mute" })
                    .on_click(|_, _, cx| toggle_mute(cx)),
            )
            // Instagram allows the camera only in video calls (a voice call can't add it on web).
            .when(c.camera_available, |d| {
                d.child(
                    IconButton::new("call-camera", if c.camera_on { "video" } else { "video-off" })
                        .color(if c.camera_on { t.text } else { t.text_secondary })
                        .fill(if c.camera_on { t.surface4 } else { t.surface3 })
                        .tooltip(if c.camera_on { "Turn off camera" } else { "Turn on camera" })
                        .on_click(|_, _, cx| toggle_camera(cx)),
                )
            })
        })
        // Screen share swaps out your camera, so like the camera it's for video calls.
        .when(live && c.camera_available, |d| {
            let on = c.sharing;
            d.child(
                IconButton::new("call-share", if on { "monitor-x" } else { "monitor-up" })
                    .color(if on { t.success } else { t.text })
                    .fill(if on { t.surface4 } else { t.surface3 })
                    .tooltip(if on { "Stop sharing your screen" } else { "Share your screen" })
                    .on_click(move |_, _, cx| cx.global::<Data>().0.clone().call_cmd(if on { "share-off" } else { "share-on" })),
            )
        })
        .when(live && !c.devices.is_empty(), |d| {
            d.child(IconButton::new("call-devices", "settings").color(t.text).fill(t.surface3).tooltip("Mic, camera and speaker").on_click(|e, _, cx| devices_menu(e.position(), cx)))
        })
        .when(live && !c.popped, |d| {
            d.child(IconButton::new("call-popout", "picture-in-picture-2").color(t.text).fill(t.surface3).tooltip("Pop out (stays on top)").on_click(|_, _, cx| pop_out(cx)))
        })
        .when(c.phase != Phase::Ended, |d| {
            d.child(IconButton::new("call-hangup", "phone").color(gpui_kit::white()).fill(t.danger).tooltip("Hang up").on_click(|_, _, cx| hang_up(cx)))
        })
}

/// Width / height of a call frame (16:9 for a tile without video).
fn aspect(frame: &Option<Arc<RenderImage>>) -> f32 {
    frame.as_ref().map_or(16. / 9., |f| {
        let s = f.size(0);
        (s.width.0 as f32 / (s.height.0 as f32).max(1.)).clamp(0.4, 2.4)
    })
}

/// One participant, Discord-style. The tile takes its video's own shape (a portrait phone camera is a
/// portrait tile, shown whole) so the picture fills it exactly and the rounded corners sit on the
/// video's real edges. No video: avatar on a tinted 16:9 tile. Green ring while speaking; name and a
/// muted badge bottom-left.
fn tile(id: gpui_kit::ElementId, who: Option<u64>, label: String, frame: Option<Arc<RenderImage>>, speaking: bool, muted: bool, h: f32, window: &mut Window, cx: &mut App) -> gpui_kit::Stateful<gpui_kit::Div> {
    let t = theme(cx).clone();
    let w = (h * aspect(&frame)).round();
    let body = match frame {
        Some(f) => img(gpui_kit::ImageSource::Render(f)).size_full().rounded(radius::LG).object_fit(gpui_kit::ObjectFit::Cover).into_any_element(),
        None => div().size_full().rounded(radius::LG).bg(t.surface3).flex().items_center().justify_center().child(face(who, (h * 0.42).round().min(80.), false, window, cx)).into_any_element(),
    };
    div()
        .id(id)
        .relative()
        .w(px(w))
        .h(px(h))
        .flex_shrink_0()
        .child(body)
        // The ring sits on top so video never covers it.
        .child(div().absolute().inset_0().rounded(radius::LG).border_2().border_color(if speaking { t.success } else { gpui_kit::transparent_black() }))
        .child(
            div()
                .absolute()
                .left(px(8.))
                .bottom(px(8.))
                .px(px(8.))
                .py(px(3.))
                .rounded(radius::MD)
                .bg(gpui_kit::hsla(0., 0., 0., 0.55))
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .when(muted, |d| d.child(icon("mic", 12., t.danger)))
                .child(div().type_style(Type::Caption).text_color(gpui_kit::white()).child(label)),
        )
}

/// The call panel above an open chat (Discord's DM call view). Nobody on camera: the two faces.
/// Any video: equal 16:9 tiles side by side; click one to focus it (big, the other a small strip
/// tile); right-click for "Show non-video participants". Drag the bottom edge to resize.
pub fn panel(thread: u64, pane_w: f32, in_popout: bool, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let c = cx.try_global::<Call>()?;
    if c.phase == Phase::Idle || c.thread != Some(thread) || elsewhere(c, in_popout) {
        return None;
    }
    let t = theme(cx).clone();
    let me = user(cx, 0).username.to_string();
    let line = status(c);
    let mine = c.frame_me.clone().filter(|_| c.camera_on);
    let (me_on, muted) = (c.me_speaking, c.muted);
    // Everyone else: (who, label, frame, speaking). Before anyone joins, the person you're calling.
    let others: Vec<(Option<u64>, String, Option<Arc<RenderImage>>, bool)> = if c.peers.is_empty() {
        vec![(c.user, c.name.clone(), None, false)]
    } else if !c.group {
        // 1:1: every stream is the one other person: their video if any stream has it, talking if any is.
        let frame = c.peers.iter().filter(|p| p.video && p.frame.is_some()).max_by_key(|p| p.frame_at).and_then(|p| p.frame.clone());
        vec![(c.user, c.name.clone(), frame, c.any_speaking())]
    } else {
        c.peers.iter().map(|p| {
            let (who, label) = c.who(p);
            (who, label, p.frame.clone().filter(|_| p.video), p.speaking)
        }).collect()
    };
    let ringing = c.phase == Phase::Outgoing;
    // The pop-out: the whole window under its drag bar. Else the height you dragged it to.
    let panel_h = if in_popout { f32::from(ui::zoom::viewport(window).height) - 32. } else if c.panel_h > 0. { c.panel_h } else { PANEL_H };
    let (focus, hide) = (c.focus, c.hide_nonvideo);
    // Room for tiles: the panel minus status line, controls and padding.
    let tile_h = (panel_h - 104.).max(90.);
    let avail = pane_w - 48.;
    let any_video = mine.is_some() || others.iter().any(|o| o.2.is_some());
    // Faces shrink as a group grows, so up to 8 fit the pane.
    let side = (((avail - 24. * others.len() as f32) / (others.len() + 1) as f32).min(72.)).max(40.);
    let body = if !any_video {
        let row = div().flex().flex_row().items_center().gap(px(24.)).child(face(Some(0), side, me_on, window, cx));
        others.into_iter().fold(row, |row, (who, _, _, speaking)| row.child(face(who, side, speaking, window, cx).when(ringing, |d| d.opacity(0.7)))).into_any_element()
    } else {
        // (index, who, label, frame, speaking, muted): 0 is you, then everyone else.
        let people = std::iter::once((0usize, Some(0u64), me, mine, me_on, muted)).chain(others.into_iter().enumerate().map(|(i, (who, label, frame, speaking))| (i + 1, who, label, frame, speaking, false)));
        // Focused: just that person, as large as the panel allows. Else everyone shown (minus
        // non-video tiles when hidden), one shared height so the row fits the pane.
        let shown: Vec<_> = people.into_iter().filter(|p| match focus {
            Some(f) => p.0 == f,
            None => !hide || p.3.is_some(),
        }).collect();
        let total: f32 = shown.iter().map(|p| aspect(&p.3)).sum();
        let gaps = 12. * (shown.len().max(1) - 1) as f32;
        let h = tile_h.min((avail - gaps) / total.max(0.1)).max(60.);
        let row = div().flex().flex_row().items_center().gap(px(12.));
        let row = shown.into_iter().fold(row, |row, (i, who, label, frame, speaking, muted)| {
            row.child(
                tile(gpui_kit::ElementId::NamedInteger("call-tile".into(), i as u64), who, label, frame, speaking, muted, h, window, cx)
                    .cursor_pointer()
                    .on_click(move |_, _, cx| toggle_focus(cx, i))
                    .when(i > 0 && ringing, |d| d.opacity(0.6)),
            )
        });
        row.into_any_element()
    };
    Some(
        div()
            .id("call-panel")
            .relative()
            .w_full()
            .h(px(panel_h))
            .flex_shrink_0()
            .pt(px(16.))
            .pb(px(16.))
            .bg(t.surface1)
            .border_b_1()
            .border_color(t.border_subtle)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .on_mouse_down(gpui_kit::MouseButton::Right, move |e, _, cx| {
                let label = if hide { "Show non-video participants" } else { "Hide non-video participants" };
                crate::classic::shell::context_menu(cx, e.position, vec![crate::classic::ctxmenu::item(label, |cx| {
                    let c = cx.global_mut::<Call>();
                    c.hide_nonvideo = !c.hide_nonvideo;
                    cx.refresh_windows();
                })]);
            })
            .child(body)
            .child(div().type_style(Type::Caption).text_color(t.text_secondary).child(line))
            .child(controls(cx))
            // Height handle along the bottom edge; double-click resets. Not in the pop-out.
            .when(!in_popout, |d| d.child(
                div()
                    .id("call-panel-resize")
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(px(-3.))
                    .h(px(6.))
                    .cursor_row_resize()
                    .hover(|s| s.bg(t.border))
                    .on_mouse_down(gpui_kit::MouseButton::Left, move |e, _, cx| {
                        cx.stop_propagation();
                        let c = cx.global_mut::<Call>();
                        c.drag = Some((e.position.y.as_f32() / ui::zoom::zoom(), panel_h));
                        cx.refresh_windows();
                    })
                    .on_click(|e, _, cx| {
                        if e.click_count() == 2 {
                            cx.global_mut::<Call>().panel_h = 0.;
                            cx.refresh_windows();
                        }
                    }),
            ))
            .into_any_element(),
    )
}

/// Compact call strip while you're elsewhere in the app (Discord's "Voice Connected").
pub fn strip(in_popout: bool, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let c = cx.try_global::<Call>()?;
    if matches!(c.phase, Phase::Idle | Phase::Incoming) || elsewhere(c, in_popout) {
        return None;
    }
    let t = theme(cx).clone();
    let (them, them_on, name, line, thread) = (c.user, c.any_speaking(), c.name.clone(), status(c), c.thread);
    let ignored = c.phase == Phase::Ignored;
    let label = if ignored { "Sicnorped" } else if c.any_video() || c.camera_on { "Video connected" } else { "Voice connected" };
    // Sicnorped: still ringing on their side, so Join / Decline instead of call controls.
    let small = |id: &'static str, label: &'static str, fill: gpui_kit::Hsla, join: bool| {
        Pressable::new(id).radius(radius::MD).fill(fill).h(px(32.)).px(px(12.)).flex().items_center().justify_center().on_click(move |_, _, cx| answer(cx, join)).child(div().type_style(Type::CalloutStrong).text_color(gpui_kit::white()).child(label))
    };
    let actions = if ignored {
        div().flex().flex_row().gap_2().child(small("strip-decline", "Decline", t.danger, false)).child(small("strip-join", "Join", t.success, true)).into_any_element()
    } else {
        controls(cx).into_any_element()
    };
    Some(
        div()
            .id("call-strip")
            .occlude()
            .w(px(360.))
            .p(px(10.))
            .rounded(radius::XL)
            .bg(t.surface2)
            .shadow(t.e2())
            // Who and status on top, the controls in their own row (8 buttons don't fit beside it).
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div().flex().flex_row().items_center().gap_2().child(
                div()
                    .id("call-strip-open")
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .when_some(thread, |d, id| d.cursor_pointer().on_click(move |_, _, cx| crate::classic::shell::open_thread(cx, id)))
                    .child(face(them, 32., them_on, window, cx))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().type_style(Type::CalloutStrong).text_color(if ignored { sicnorp_color() } else { t.success }).truncate().child(label))
                            .child(div().type_style(Type::Caption).text_color(t.text_secondary).truncate().child(format!("{name} · {line}"))),
                    ),
                )
                // Back to the call's chat with the full panel (and video).
                .when(thread.is_some() && !ignored, |d| d.child(IconButton::new("call-open", "square").color(t.text).fill(t.surface3).tooltip("Open call").on_click(|_, _, cx| open(cx)))),
            )
            .child(actions)
            .into_any_element(),
    )
}

/// Incoming call card, centred above everything while it rings.
pub fn ring_card(window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let c = cx.try_global::<Call>()?;
    if c.phase != Phase::Incoming {
        return None;
    }
    let t = theme(cx).clone();
    let (name, line) = (c.name.clone(), status(c));
    let button = |id: &'static str, label: &'static str, fill: gpui_kit::Hsla, join: bool| {
        Pressable::new(id).radius(radius::LG).fill(fill).h(px(40.)).flex_1().flex().items_center().justify_center().on_click(move |_, _, cx| answer(cx, join)).child(div().type_style(Type::BodyStrong).text_color(gpui_kit::white()).child(label))
    };
    Some(
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(t.scrim)
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(380.))
                    .p(px(24.))
                    .rounded(radius::XL)
                    .bg(t.surface2)
                    .shadow(t.e2())
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .child(face(None, 88., true, window, cx))
                    .child(div().type_style(Type::Headline).text_color(t.text).text_center().child(name))
                    .child(div().type_style(Type::Callout).text_color(t.text_secondary).child(line))
                    .child(
                        div()
                            .w_full()
                            .mt_2()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(button("call-decline", "Decline", t.danger, false))
                            // Sicnorp: stop the ring here without answering (they keep ringing).
                            .child(Pressable::new("call-sicnorp").radius(radius::LG).fill(sicnorp_color()).h(px(40.)).flex_1().flex().items_center().justify_center().on_click(|_, _, cx| ignore(cx)).child(div().type_style(Type::BodyStrong).text_color(gpui_kit::white()).child("Sicnorp")))
                            .child(button("call-join", "Join", t.success, true)),
                    ),
            )
            .into_any_element(),
    )
}
