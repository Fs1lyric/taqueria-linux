//! Settings in the new interface, laid out like Zeron's: sections on the left; on the right the
//! section's title and line, then cards of rows (what it is and what it does on the left, its
//! control on the right), hairlines between rows. Every setting classic had is here.

use gpui_kit::{AnyElement, App, AppContext as _, Context, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder};
use ui::ink::{Button, InkText, T, glyph, ink, radius};
use ui::px;

use crate::classic::shell::AppView;

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Appearance,
    General,
    Voice,
    Developer,
}

const SECTIONS: [(Section, &str, &str, &str); 4] = [
    (Section::Appearance, "palette", "Appearance", "How taqueria looks on this computer."),
    (Section::General, "settings-2", "General", "What taqueria does when you're not looking."),
    (Section::Voice, "mic", "Voice & calls", "Your mic during calls, and shortcuts that work in games."),
    (Section::Developer, "code", "Developer", "Previews and switches for checking how things behave."),
];

/// One row: title and line on the left, the control on the right.
pub(crate) fn row(title: impl Into<SharedString>, hint: impl Into<SharedString>, control: impl IntoElement) -> AnyElement {
    let (title, hint) = (title.into(), hint.into());
    div()
        .min_h(px(60.))
        .px(px(16.))
        .py(px(12.))
        .flex()
        .items_center()
        .gap(px(24.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().ink(T::BodyStrong).text_color(ink().text).child(title))
                .when(!hint.is_empty(), |d| d.child(div().ink(T::Sm).text_color(ink().text2).child(hint))),
        )
        .child(div().flex_shrink_0().child(control))
        .into_any_element()
}

/// Rows grouped on one card, hairlines between them.
pub(crate) fn card(rows: Vec<AnyElement>) -> AnyElement {
    let i = ink();
    let n = rows.len();
    div()
        .w_full()
        .rounded(px(radius::R12))
        .bg(i.page)
        .border_1()
        .border_color(i.edge)
        .overflow_hidden()
        .children(rows.into_iter().enumerate().map(|(ix, r)| div().when(ix + 1 < n, |d| d.border_b_1().border_color(ink().edge)).child(r)))
        .into_any_element()
}

/// A small heading over a card ("Motion", "Calls").
fn group(label: &'static str) -> AnyElement {
    div().pt(px(24.)).pb(px(8.)).px(px(4.)).ink(T::Sm).text_color(ink().text2).child(label).into_any_element()
}

fn switch(id: &'static str, on: bool, f: impl Fn(bool, &mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
    ui::ink::switch(id, on, f, window, cx)
}

pub(crate) fn page(app: &AppView, window: &mut Window, cx: &mut Context<AppView>) -> AnyElement {
    let i = ink();
    let at = window.use_keyed_state("ink-settings-section", cx, |_, _| Section::Appearance);
    let section = *at.read(cx);
    let nav = div()
        .w(px(220.))
        .flex_shrink_0()
        .h_full()
        .pt(px(28.))
        .px(px(12.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(div().px(px(12.)).pb(px(12.)).ink(T::Title).text_color(i.text).child("Settings"))
        .children(SECTIONS.iter().map(|&(s, icon, label, _)| {
            let on = s == section;
            let at = at.clone();
            div()
                .id(ElementId::Name(format!("set-sec-{label}").into()))
                .h(px(36.))
                .px(px(12.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(px(radius::R8))
                .when(on, |d| d.bg(ink().selected))
                .when(!on, |d| d.hover(|s| s.bg(ink().hover)))
                .role(gpui_kit::Role::Tab)
                .aria_label(label)
                .on_click(move |_, _, cx| {
                    at.update(cx, |cur, cx| {
                        *cur = s;
                        cx.notify();
                    })
                })
                .child(glyph(icon, 16.).text_color(if on { ink().text } else { ink().text2 }))
                .child(div().ink(if on { T::BodyStrong } else { T::Body }).text_color(if on { ink().text } else { ink().text2 }).child(label))
        }));
    let (_, _, title, line) = SECTIONS.iter().find(|(s, ..)| *s == section).copied().unwrap_or(SECTIONS[0]);
    let body: Vec<AnyElement> = match section {
        Section::Appearance => {
            let reduced = motion::reduced_motion();
            vec![
                card(super::appearance_rows(window, cx)),
                group("Motion"),
                card(vec![row(
                    "Reduce motion",
                    "Moves land at once and fades stay short. On whenever Windows' animation effects are off.",
                    switch("set-reduce", reduced, |on, _, cx| {
                        motion::set_reduced_motion(on);
                        cx.set_reduce_motion(on);
                        cx.refresh_windows();
                    }, window, cx),
                )]),
            ]
        }
        Section::General => {
            let dir = crate::classic::settings::cache_dir();
            let custom = dir != crate::classic::settings::default_cache_dir();
            vec![
                card(vec![
                    row(
                        "Keep running in the tray when closed",
                        "Closing hides taqueria; messages and calls keep coming.",
                        switch("set-tray", crate::classic::settings::tray(), |on, _, cx| {
                            crate::classic::settings::set("tray", on);
                            cx.refresh_windows();
                        }, window, cx),
                    ),
                    row(
                        "Start with Windows",
                        "Starts hidden in the tray.",
                        switch("set-autostart", crate::classic::settings::start_with_windows(), |on, _, cx| {
                            match net::tray::set_start_with_windows(on) {
                                Ok(()) => crate::classic::settings::set("start_with_windows", on),
                                Err(e) => crate::nav::toast(cx, "Couldn't change that", e, 3),
                            }
                            cx.refresh_windows();
                        }, window, cx),
                    ),
                    row(
                        "Game mode",
                        "While a fullscreen game runs: no pop-ups or sounds, lighter background checks. Calls still ring.",
                        switch("set-game", crate::classic::settings::game_mode(), |on, _, cx| {
                            crate::classic::settings::set("game_mode", on);
                            net::taskbar::GAME_MODE.store(on, std::sync::atomic::Ordering::Relaxed);
                            cx.refresh_windows();
                        }, window, cx),
                    ),
                ]),
                group("Feed"),
                card(vec![row(
                    "Calm feed",
                    "Photos from people you follow. No reels, videos or suggestions.",
                    switch("set-calm", crate::classic::settings::calm_feed(), |on, window, cx| {
                        crate::classic::settings::set("calm_feed", on);
                        window.dispatch_action(Box::new(crate::classic::shell::RefreshFeed), cx);
                        cx.refresh_windows();
                    }, window, cx),
                )]),
                group("Storage"),
                card(vec![row(
                    "Cache location",
                    SharedString::from(format!("Images and your inbox, so taqueria opens instantly. {}", dir.display())),
                    div()
                        .flex()
                        .gap(px(8.))
                        .when(custom, |d| d.child(Button::new("set-cache-reset", "Use default").ghost().on_click(|_, _, cx| crate::classic::shell::move_cache(false, cx))))
                        .child(Button::new("set-cache", "Move…").on_click(|_, _, cx| crate::classic::shell::move_cache(true, cx))),
                )]),
            ]
        }
        Section::Voice => {
            let key = crate::classic::settings::ptt_key();
            let capturing = app.ptt_capture;
            let me = cx.entity().downgrade();
            let label: SharedString = if capturing {
                "Press a key…".into()
            } else if key == 0 {
                "Set key".into()
            } else {
                net::hotkey::key_name(key).into()
            };
            vec![
                card(vec![row(
                    "Push to talk",
                    if key == 0 { "Off: your mic follows the mute button." } else { "Hold the key to talk; you're muted otherwise. Esc cancels picking." },
                    div()
                        .flex()
                        .gap(px(8.))
                        .when(key != 0 && !capturing, |d| {
                            d.child(Button::new("set-ptt-off", "Turn off").ghost().on_click(|_, window, _| {
                                crate::classic::settings::set_ptt_key(0);
                                window.refresh();
                            }))
                        })
                        .child(Button::new("set-ptt", label).open(capturing).on_click(move |_, _, cx| {
                            let _ = me.update(cx, |this, cx| {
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
                            });
                        })),
                )]),
                group("In games"),
                card(vec![row("Mute", "During a call, even while a game has focus.", ui::ink::key_hint("Ctrl Shift M"))]),
            ]
        }
        Section::Developer => {
            let me = cx.entity().downgrade();
            let (m1, m2, m3) = (me.clone(), me.clone(), me.clone());
            vec![card(vec![
                row("Toast", "Stacks; × or swipe right dismisses.", Button::new("set-toast", "Show one").on_click(move |_, _, cx| drop(m1.update(cx, |a, cx| a.toasts.update(cx, |t, cx| t.push_random(cx)))))),
                row("Three toasts", "Tests stacking.", Button::new("set-toast-3", "Show three").on_click(move |_, _, cx| drop(m2.update(cx, |a, cx| a.toasts.update(cx, |t, cx| (0..3).for_each(|_| t.push_random(cx))))))),
                row("Update popup", "What shows when a new version is ready.", Button::new("set-update", "Preview").on_click(move |_, _, cx| {
                    drop(m3.update(cx, |a, cx| {
                        // A dummy setup path: "Restart now" just fails with a toast here.
                        a.update_ready.get_or_insert_with(|| ("0.0.0".into(), std::path::PathBuf::from("preview"), vec!["clicking a notification opens the chat or post it's about".into(), "this list is what the release notes say".into()]));
                        a.update_prompt = true;
                        cx.notify();
                    }))
                })),
                row("Slow motion", "Every animation at 0.2×.", ui::ink::key_hint("F11")),
                row("Frame-time overlay", "How long each frame takes.", ui::ink::key_hint("F12")),
            ])]
        }
    };
    let content = div()
        .id("ink-settings-scroll")
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_y_scroll()
        .child(
            div()
                .w_full()
                .max_w(px(760.))
                .mx_auto()
                .px(px(32.))
                .pt(px(36.))
                .pb(px(48.))
                .flex()
                .flex_col()
                .child(div().ink(T::Title).text_color(i.text).child(title))
                .child(div().pt(px(4.)).pb(px(20.)).ink(T::Body).text_color(i.text2).child(line))
                .children(body),
        );
    let el = div().size_full().flex().flex_row().child(nav).child(content);
    // Switching sections: the page fades and rises in.
    ui::ink::feel::appear(ElementId::Name("ink-settings".into()), section as u64, false, el, window, cx).size_full().into_any_element()
}

/// "Update ready", new interface: a centred card. An accent mark and the version, what's new as a
/// checked list (scrolls when long), and the two choices. Fades and rises in once; Esc, the
/// backdrop or Later closes it.
pub(crate) fn update_popup(version: String, setup: std::path::PathBuf, notes: Vec<String>, window: &mut Window, cx: &mut Context<AppView>) -> AnyElement {
    let i = ink();
    let me = cx.entity().downgrade();
    let close = move |cx: &mut App| {
        drop(me.update(cx, |a, cx| {
            a.update_prompt = false;
            cx.notify();
        }))
    };
    let close2 = close.clone();
    let list = (!notes.is_empty()).then(|| {
        div()
            .mt(px(16.))
            .p(px(12.))
            .rounded(px(radius::R12))
            .bg(i.wash1)
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().ink(T::Sm).text_color(i.text2).child("What's new"))
            .child(
                div()
                    .id("update-notes")
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(notes.into_iter().map(|line| {
                        div()
                            .flex()
                            .gap(px(10.))
                            .child(div().pt(px(2.)).child(glyph("check", 14.).text_color(ink().accent)))
                            .child(div().flex_1().min_w_0().ink(T::Body).text_color(ink().text).child(line))
                    })),
            )
    });
    let card = div()
        .id("update-card")
        .w(px(440.))
        .p(px(24.))
        .rounded(px(16.))
        .bg(i.overlay)
        .border_1()
        .border_color(i.edge)
        .shadow(ui::ink::shadow_lg())
        .occlude()
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(div().size(px(40.)).flex_shrink_0().rounded(px(radius::FULL)).bg(i.accent.opacity(0.16)).flex().items_center().justify_center().child(glyph("download", 18.).text_color(i.accent)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().ink(T::Title).text_color(i.text).child(format!("taqueria {version} is ready")))
                        .child(div().ink(T::Sm).text_color(i.text2).child("Downloaded and verified. Your sign-ins and settings stay.")),
                ),
        )
        .children(list)
        .child(
            div()
                .mt(px(20.))
                .flex()
                .justify_end()
                .gap(px(8.))
                .child(Button::new("update-later", "Later").ghost().on_click(move |_, _, cx| close(cx)))
                .child(Button::new("update-now", "Restart now").primary().on_click(move |_, _, cx| crate::classic::shell::restart_to_update(&setup, cx))),
        );
    div()
        .id("update-layer")
        .absolute()
        .inset_0()
        .occlude()
        .on_mouse_down(gpui_kit::MouseButton::Left, move |_, _, cx| close2(cx))
        .child(div().absolute().inset_0().bg(i.scrim))
        .child(div().size_full().flex().items_center().justify_center().child(ui::ink::feel::appear("update-card-in", 0, true, card, window, cx)))
        .into_any_element()
}
