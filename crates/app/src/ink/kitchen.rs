//! Demo-only kitchen sink (checkpoint 1): every token, type style, font and component of the new
//! interface on one scrolling page, for review before real screens are built. Never in releases.

use std::borrow::Cow;

use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, Context, Entity, Hsla, InteractiveElement, IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, Window, div, prelude::FluentBuilder,
};
use gpui_kit::base::input::InputState;
use motion::{Ease, Tween, ms};
use ui::{
    ink::{
        self as k, Button, IconButton, InkText, T, ink,
        overlay::{Dialog, DialogAction, Entry, Menu, Tone},
        radius, space,
    },
    px,
};

const CURVES: [(&str, Ease, u64); 6] = [
    ("panel 280 bezier(.22,1,.36,1)", Ease::PANEL, 280),
    ("outCirc 200 (menus)", Ease::OutCirc, 200),
    ("outQuint 650 (ripple)", Ease::OutQuint, 650),
    ("out(3) 260 (toast, fold)", Ease::Out(3), 260),
    ("out(4) 250 (viewer)", Ease::Out(4), 250),
    ("in(2) 130 (dialog out)", Ease::In(2), 130),
];

pub struct Kitchen {
    search: Entity<InputState>,
    menu: Option<Entity<Menu>>,
    dialog: Option<Entity<Dialog>>,
    seg: usize,
    on: bool,
    checked: bool,
    dots: Vec<Tween<f32>>,
}

impl Kitchen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Roundness samples (not bundled): read from the repo so the cut can be picked on screen.
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts-preview");
        let fonts: Vec<Cow<'static, [u8]>> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| std::fs::read(e.path()).ok()).map(Cow::Owned).collect();
        if !fonts.is_empty() {
            let _ = cx.text_system().add_fonts(fonts);
        }
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        Self { search, menu: None, dialog: None, seg: 0, on: true, checked: false, dots: CURVES.iter().map(|_| Tween::new(0.0)).collect() }
    }

    fn toast(&self, title: &str, body: &str, tone: Tone, cx: &mut App) {
        let (title, body) = (title.to_owned(), body.to_owned());
        crate::nav::send(cx, crate::nav::Req::Toast { title: title.into(), body: body.into(), kind: tone as usize, action: None });
    }
}

fn section(title: &str, body: impl IntoElement) -> impl IntoElement {
    let i = ink();
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .pb(px(32.))
        .border_b_1()
        .border_color(i.edge)
        .child(div().ink(T::Title).text_color(i.text).child(SharedString::from(title.to_owned())))
        .child(body)
}

fn label(s: impl Into<SharedString>) -> impl IntoElement {
    div().ink(T::Sm).text_color(ink().text3).child(s.into())
}

fn swatch(name: &'static str, c: Hsla, on: Hsla) -> AnyElement {
    let i = ink();
    div()
        .w(px(120.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(div().h(px(56.)).rounded(px(radius::R8)).bg(on).border_1().border_color(i.edge).child(div().size_full().rounded(px(radius::R8)).bg(c)))
        .child(label(name))
        .into_any_element()
}

fn row(children: impl IntoIterator<Item = AnyElement>) -> gpui_kit::Div {
    div().flex().flex_wrap().items_center().gap(px(12.)).children(children)
}

impl Render for Kitchen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let i = ink();
        let mut moving = false;
        for d in &mut self.dots {
            moving |= d.tick();
        }
        motion::drive(window, moving);
        if self.menu.as_ref().is_some_and(|m| m.read(cx).is_closed()) {
            self.menu = None;
        }
        if self.dialog.as_ref().is_some_and(|d| d.read(cx).is_closed()) {
            self.dialog = None;
        }
        let me = cx.entity().downgrade();

        let colours = row([
            swatch("window", i.window, i.window),
            swatch("page", i.page, i.window),
            swatch("wash.1", i.wash1, i.page),
            swatch("wash.2", i.wash2, i.page),
            swatch("wash.3", i.wash3, i.page),
            swatch("hover", i.hover, i.page),
            swatch("ripple", i.ripple, i.page),
            swatch("selected", i.selected, i.window),
            swatch("edge", i.edge, i.page),
            swatch("edge.strong", i.edge_strong, i.page),
            swatch("overlay", i.overlay, i.page),
            swatch("text", i.text, i.page),
            swatch("text.2", i.text2, i.page),
            swatch("text.3", i.text3, i.page),
            swatch("text.off", i.text_off, i.page),
            swatch("accent", i.accent, i.page),
            swatch("accent.deep", i.accent_deep, i.page),
            swatch("link", i.link, i.page),
            swatch("primary.btn", i.primary, i.page),
            swatch("success", i.success, i.page),
            swatch("warning", i.warning, i.page),
            swatch("danger", i.danger, i.page),
        ]);

        let type_scale = div().flex().flex_col().gap(px(10.)).children(T::ALL.map(|t| {
            let (s, l, w) = t.metrics();
            div()
                .flex()
                .items_baseline()
                .gap(px(16.))
                .child(div().w(px(150.)).child(label(format!("{} {s}/{l} {}", t.name(), w.0 as u32))))
                .child(div().ink(t).text_color(i.text).child("Tacos al pastor, 12:45 · 1,284 likes"))
        }));

        let scripts = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().ink(T::Msg).child("Latin (DM Sans 9pt): The quick brown fox jumps over the lazy dog 0123456789"))
            .child(div().ink(T::Msg).child("Georgian (SB Georgian): ქართული ენა ლამაზია · ᲥᲐᲠᲗᲣᲚᲘ"))
            .child(div().ink(T::Msg).child("Cyrillic (Inter): Съешь же ещё этих мягких французских булок"))
            .child(div().ink(T::Msg).child("Greek (Inter): Γαζέες καὶ μυρτιὲς δὲν θὰ βρῶ πιὰ"))
            .child(div().ink(T::Msg).tnum().child("Tabular: 11:11 · 00:58 · 1,000,000"))
            .child(div().flex().gap(px(16.)).children([400u16, 500, 600, 700].map(|w| div().ink(T::Lg).font_weight(gpui_kit::FontWeight(w as f32)).child(format!("Weight {w}")))));

        let theme = super::appearance(window, cx);

        let space_scale = row(space::ALL.map(|s| div().flex().flex_col().items_center().gap(px(4.)).child(div().size(px(s)).bg(i.accent)).child(label(format!("{s}"))).into_any_element()))
            .child(div().w(px(24.)))
            .children(radius::ALL.map(|r| div().flex().flex_col().items_center().gap(px(4.)).child(div().size(px(48.)).rounded(px(r)).bg(i.wash3).border_1().border_color(i.edge_strong)).child(label(format!("r{r}"))).into_any_element()));

        let buttons = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .children([28., 32., 40.].map(|s| {
                row([
                    Button::new(("b-pri", s as u32), "Follow").primary().size(s).into_any_element(),
                    Button::new(("b-sec", s as u32), "Message").size(s).into_any_element(),
                    Button::new(("b-gho", s as u32), "Cancel").ghost().size(s).into_any_element(),
                    Button::new(("b-dan", s as u32), "Block").danger().size(s).into_any_element(),
                    Button::new(("b-ico", s as u32), "New post").icon("square-plus").size(s).into_any_element(),
                    Button::new(("b-dis", s as u32), "Disabled").size(s).disabled(true).into_any_element(),
                ])
            }))
            .child(row([
                IconButton::new("ib-1", "heart").size(28.).tooltip("Like").shortcut("L").into_any_element(),
                IconButton::new("ib-2", "message-circle").tooltip("Comment").into_any_element(),
                IconButton::new("ib-3", "send").tooltip("Share").into_any_element(),
                IconButton::new("ib-4", "bookmark").tooltip("Save").shortcut("S").into_any_element(),
                IconButton::new("ib-5", "heart-fill").tint(i.accent).tooltip("Liked").into_any_element(),
                IconButton::new("ib-6", "house-fill").selected(true).size(40.).tooltip("Home").shortcut("Ctrl 1").into_any_element(),
                IconButton::new("ib-7", "phone").round().size(40.).tooltip("Call").into_any_element(),
            ]));

        let me2 = me.clone();
        let me3 = me.clone();
        let inputs = row([
            div().w(px(320.)).child(k::field("kf", &self.search, Some("search"), Some(k::key_hint("Ctrl K")), window, cx)).into_any_element(),
            k::segmented("seg", &["All", "Unread", "Requests", "Groups"], self.seg, move |ix, _, cx| drop(me.update(cx, |k, cx| {
                k.seg = ix;
                cx.notify();
            })), window, cx),
            k::switch("sw", self.on, move |v, _, cx| drop(me2.update(cx, |k, cx| {
                k.on = v;
                cx.notify();
            })), window, cx),
            k::checkbox("cb", self.checked, move |v, _, cx| drop(me3.update(cx, |k, cx| {
                k.checked = v;
                cx.notify();
            })), window, cx),
        ]);

        let atoms = row([
            k::count_pill(3, false),
            k::count_pill(128, false),
            k::count_pill(7, true),
            k::avatar(None, "AL", 46., Some(i.page)),
            k::avatar(None, "MR", 36., None),
            k::avatar(None, "TQ", 28., None),
            k::story_ring(k::avatar(None, "SR", 60., None), 60., false, i.page),
            k::story_ring(k::avatar(None, "SN", 60., None), 60., true, i.page),
            div().flex().flex_col().gap(px(6.)).child(k::skeleton("sk1", window, cx).w(px(180.)).h(px(12.))).child(k::skeleton("sk2", window, cx).w(px(120.)).h(px(12.))).into_any_element(),
            div().h(px(32.)).px(px(12.)).flex().items_center().gap(px(8.)).rounded(px(radius::R16)).bg(i.wash2).child(div().ink(T::Body).text_color(i.text2).child("typing")).child(k::typing_dots(i.text2, window, cx)).into_any_element(),
        ]);

        // Inbox-geometry rows: instant hover wash, ripple from the pointer, selected = accent @ 0.16.
        let rows = div().w(px(340.)).flex().flex_col().children((0..3).map(|ix| {
            let sel = ix == 1;
            let id = gpui_kit::ElementId::Name(format!("row-{ix}").into());
            let base = div().id(id.clone()).relative().h(px(62.)).px(px(10.)).flex().items_center().gap(px(10.)).rounded(px(radius::R8)).when(sel, |d| d.bg(i.selected)).when(!sel, |d| d.hover(|s| s.bg(ink().hover)));
            k::ripple(base, ("row-rp", ix), radius::R8, i.ripple, window, cx)
                .child(k::avatar(None, ["AL", "MR", "TQ"][ix], 46., (ix == 0).then_some(if sel { i.page } else { i.page })))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().flex().child(div().flex_1().ink(T::BodyStrong).text_color(i.text).child(["Ana López", "Mateo Ruiz", "Taqueria crew"][ix])).child(div().ink(T::Sm).tnum().text_color(i.text3).child(["12:45", "09:12", "Tue"][ix])))
                        .child(div().flex().items_center().child(div().flex_1().truncate().ink(T::Body).text_color(i.text2).child(["Sent a reel", "see u at 8?", "Lu: who brings salsa"][ix])).when(ix != 1, |d| d.child(k::count_pill([2, 0, 14][ix], ix == 2)))),
                )
        }));

        let me4 = cx.entity().downgrade();
        let overlays = row([
            Button::new("open-menu", "Open menu").icon("ellipsis").open(self.menu.is_some()).on_click(move |e, window, cx| {
                let at = e.position();
                let _ = me4.update(cx, |k, cx| {
                    k.menu = Some(cx.new(|cx| {
                        Menu::new(
                            vec![
                                Entry::Header("Conversation".into()),
                                Entry::item("Mark as unread", |_, _| {}).icon("message-circle").shortcut("U"),
                                Entry::item("Mute", |_, _| {}).icon("bell-off"),
                                Entry::item("Pin", |_, _| {}).icon("bookmark").shortcut("P"),
                                Entry::Sep,
                                Entry::item("Delete chat", |_, _| {}).icon("x").danger(),
                            ],
                            at,
                            Anchor::TopLeft,
                            window,
                            cx,
                        )
                    }));
                    cx.notify();
                });
            }).into_any_element(),
            {
                let me = cx.entity().downgrade();
                Button::new("open-dialog", "Open dialog").on_click(move |_, window, cx| {
                    let _ = me.update(cx, |k, cx| {
                        k.dialog = Some(cx.new(|cx| Dialog::new("Block Mateo?", "They won't be able to message you or find your profile.", vec![DialogAction::new("Cancel", k::Kind::Ghost, |_, _| {}), DialogAction::new("Block", k::Kind::Danger, |_, _| {})], window, cx)));
                        cx.notify();
                    });
                }).into_any_element()
            },
            {
                let me = cx.entity().downgrade();
                Button::new("toast-ok", "Toast: success").on_click(move |_, _, cx| drop(me.update(cx, |k, cx| k.toast("Sent", "Your reel was shared to 3 chats", Tone::Success, cx)))).into_any_element()
            },
            {
                let me = cx.entity().downgrade();
                Button::new("toast-saved", "Toast: saved").on_click(move |_, _, cx| drop(me.update(cx, |k, cx| k.toast("Saved", "", Tone::Saved, cx)))).into_any_element()
            },
            {
                let me = cx.entity().downgrade();
                Button::new("toast-err", "Toast: error").on_click(move |_, _, cx| drop(me.update(cx, |k, cx| k.toast("Couldn't send", "Instagram is limiting requests, trying again in a minute", Tone::Error, cx)))).into_any_element()
            },
            Button::new("open-palette", "Palette").shortcut("Ctrl K").tooltip("Search").on_click(|_, window, cx| window.dispatch_action(Box::new(super::TogglePalette), cx)).into_any_element(),
        ]);

        let me5 = cx.entity().downgrade();
        let curves = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().flex().child(Button::new("play-curves", "Play curves").icon("play").on_click(move |_, _, cx| drop(me5.update(cx, |k, cx| {
                for (d, (_, ease, dur)) in k.dots.iter_mut().zip(CURVES) {
                    let to = if d.target() > 0.5 { 0. } else { 1. };
                    d.animate_to(to, ms(dur), ease);
                }
                cx.notify();
            })))))
            .children(CURVES.iter().zip(&self.dots).map(|((name, ..), d)| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(div().w(px(220.)).child(label(*name)))
                    .child(div().relative().w(px(320.)).h(px(12.)).rounded(px(radius::FULL)).bg(i.wash1).child(div().absolute().top_0().left(px(308. * d.value())).size(px(12.)).rounded(px(radius::FULL)).bg(i.accent)))
            }));

        div()
            .id("kitchen")
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .max_w(px(1040.))
                    .mx_auto()
                    .p(px(32.))
                    .flex()
                    .flex_col()
                    .gap(px(32.))
                    .child(div().flex().flex_col().gap(px(4.)).child(div().ink(T::Display).text_color(i.text).child("Ink")).child(div().ink(T::Body).text_color(i.text2).child("Kitchen sink for checkpoint 1: tokens, type, fonts, components, motion. Demo builds only.")))
                    .child(section("Theme", theme))
                    .child(section("Colour", colours))
                    .child(section("Type scale", type_scale))
                    .child(section("Scripts and weights", scripts))
                    .child(section("Space and radius", space_scale))
                    .child(section("Buttons", buttons))
                    .child(section("Fields and toggles", inputs))
                    .child(section("Atoms", atoms))
                    .child(section("Rows: hover wash, ripple, selected", rows))
                    .child(section("Overlays", overlays))
                    .child(section("Motion curves", curves)),
            )
            .children(self.menu.clone())
            .children(self.dialog.clone())
    }
}
