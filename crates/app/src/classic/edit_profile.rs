//! "Edit profile": name, username, bio, website — prefilled from Instagram, saved back with Save.

use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled, Task, Window,
    base::input::{Input, InputState},
    div, prelude::FluentBuilder,
};
use motion::{Animated, Spring};
use ui::{Pressable, Type, TypeExt, px, radius, theme};

use crate::classic::data::{Data, ProfileForm};

pub struct EditProfile {
    form: Option<ProfileForm>,
    name: Entity<InputState>,
    username: Entity<InputState>,
    bio: Entity<InputState>,
    website: Entity<InputState>,
    saving: bool,
    closed: bool,
    /// Open progress (smooth); closing runs it back to 0 before the shell drops the dialog.
    appear: Animated<f32>,
    closing: bool,
    _load: Task<()>,
}

impl EditProfile {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = |ph: &str, window: &mut Window, cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx).placeholder(ph.to_owned()));
        let (name, username, bio, website) = (field("Name", window, cx), field("Username", window, cx), field("Bio", window, cx), field("Website", window, cx));
        let data = cx.global::<Data>().0.clone();
        let load = cx.spawn_in(window, async move |this, cx| {
            let form = cx.background_spawn(async move { data.profile_form() }).await;
            this.update_in(cx, |v, window, cx| {
                match &form {
                    Some(f) => {
                        for (input, value) in [(&v.name, &f.name), (&v.username, &f.username), (&v.bio, &f.bio), (&v.website, &f.website)] {
                            input.update(cx, |i, cx| i.set_value(value.clone(), window, cx));
                        }
                    }
                    None => crate::classic::shell::toast(cx, "Couldn't load your profile", "Try again in a moment.", 3),
                }
                v.form = form;
                cx.notify();
            })
            .ok();
        });
        let mut appear = Animated::fade(0., Spring::QUICK);
        appear.animate_to(1.);
        Self { form: None, name, username, bio, website, saving: false, closed: false, appear, closing: false, _load: load }
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.closing = true;
        self.appear.animate_to(0.);
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(mut form) = self.form.clone().filter(|_| !self.saving) else { return };
        form.name = self.name.read(cx).value().trim().to_string();
        form.username = self.username.read(cx).value().trim().to_string();
        form.bio = self.bio.read(cx).value().to_string();
        form.website = self.website.read(cx).value().trim().to_string();
        if form.username.is_empty() {
            return crate::classic::shell::toast(cx, "Username can't be empty", "", 3);
        }
        self.saving = true;
        let data = cx.global::<Data>().0.clone();
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { data.save_profile(&form) }).await;
            this.update(cx, |v, cx| {
                v.saving = false;
                match result {
                    Ok(()) => {
                        crate::classic::shell::toast(cx, "Profile saved", "", 0);
                        crate::classic::profile::reload(cx);
                        v.close(cx);
                    }
                    Err(e) => crate::classic::shell::toast(cx, "Couldn't save your profile", e, 3),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

impl Render for EditProfile {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx).clone();
        let moving = self.appear.tick();
        motion::drive(window, moving);
        if self.closing && !moving && !self.closed {
            self.closed = true;
            crate::classic::shell::overlay_done(cx);
        }
        let a = self.appear.value().clamp(0., 1.);
        let row = |label: &'static str, input: &Entity<InputState>| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().type_style(Type::CalloutStrong).text_color(t.text).child(label))
                .child(div().h(px(40.)).px_3().rounded(radius::LG).border_1().border_color(t.border_subtle).bg(t.surface1).flex().items_center().type_style(Type::Body).child(Input::new(input)))
        };
        let loading = self.form.is_none();
        div()
            .id("edit-profile")
            .absolute()
            .inset_0()
            .when(!self.closing, |d| d.occlude())
            .bg(gpui_kit::hsla(0., 0., 0., 0.6 * a))
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
            .child(
                div()
                    .id("edit-profile-card")
                    .relative()
                    .top(px((1. - a) * 16.))
                    .opacity(a)
                    .w(px(440.))
                    .p_6()
                    .map(|d| crate::classic::widgets::dialog_card(d, radius::XL, t.surface2, &t))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(div().type_style(Type::Title2).text_color(t.text).child("Edit profile"))
                    .child(row("Name", &self.name))
                    .child(row("Username", &self.username))
                    .child(row("Bio", &self.bio))
                    .child(row("Website", &self.website))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .justify_end()
                            .child(Pressable::new("edit-cancel").radius(radius::LG).fill(t.surface3).h(px(38.)).px_4().flex().items_center().on_click(cx.listener(|this, _, _, cx| this.close(cx))).child(div().type_style(Type::BodyStrong).text_color(t.text).child("Cancel")))
                            .child(
                                Pressable::new("edit-save")
                                    .radius(radius::LG)
                                    .fill(t.accent_fill)
                                    .h(px(38.))
                                    .px_4()
                                    .flex()
                                    .items_center()
                                    .when(!loading, |d| d.on_click(cx.listener(|this, _, _, cx| this.save(cx))))
                                    .child(div().type_style(Type::BodyStrong).text_color(t.on_accent_fill).child(if self.saving { "Saving…" } else if loading { "Loading…" } else { "Save" })),
                            ),
                    ),
            )
    }
}
