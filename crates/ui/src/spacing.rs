//! 4px spacing scale + migration guide for call-site agents. Use as `px(space::S4)` (zoom-aware).
//!
//! # Migration guide
//! ## Spacing
//! Snap one-off gaps/padding/margins/sizes to the nearest scale step (round to nearest 4, ties up;
//! 1-3 px hairlines, 2 px bars and 6 px optical nudges may stay literal):
//! `2,3,4,5 -> S1`, `6,7,8,9,10 -> S2`, `11,12,13,14 -> S3`, `15..18 -> S4`, `19..22 -> S5`,
//! `23..28 -> S6`, `30..36 -> S8`, `38..44 -> S10`, `46..52 -> S12`, `60..68 -> S16`.
//! Tailwind helpers on the grid (`gap_1`=4, `gap_2`=8, `gap_3`=12, `p_4`=16, `px_6`=24) are already fine.
//! Never snap fixed asset dimensions (avatars, media aspect sizes, icon glyph sizes).
//! ## Radii (`ui::radius`)
//! `rounded(px(4.))->XS`, `6->SM`, `8->MD`, `12->LG`, `16->XL`, `20->XL2`, `24->XXL`,
//! `14->LG`, `22/23->XXL`, `25/44/9999 and any radius >= half the side -> FULL`, `2->HAIR`.
//! Use `rounded(radius::X)`, not `px(..)`, for radii (radii are not zoom-scaled).
//! ## Media overlays (`ui::Scrim`, `ui::media_button`)
//! - `hsla(0,0,0,a)` on photo/video: `a<=.45 -> Scrim::Subtle`, `.5-.65 -> Medium`, `.7-.8 -> Strong`,
//!   `>=.9 -> Full`. For fades keep the level and call `.at(a)` (e.g. `Scrim::Full.at(open)`).
//! - `gpui_kit::black()` full-bleed backgrounds stay black. `white()` glyphs on media stay white.
//! - black->transparent `linear_gradient` under captions/controls -> `scrim_bottom(level)`, top -> `scrim_top(level)`.
//! - Round dark translucent buttons over media (mute, close, play, arrows, clapperboard) -> `media_button`.
//! ## Raw clickable divs
//! `div().id(..).on_click(..)` with hover/press/cursor styling becomes:
//! - icon-only round: `IconButton` (+ `.tooltip("..")` always; `.shortcut(..)` if bound);
//! - icon-only on media: `media_button(id, icon).side(..).tooltip("..").on_click(..)`;
//! - row/card/labelled button: `Pressable`.
//! Keep the same handler, size, position (wrap in an absolute div when positioned) and behaviour; delete the
//! hand-rolled `.hover/.cursor_pointer/.active` styling. Do not convert drag handles, scrubbers or
//! multi-region hit targets that need mouse_down/move handlers.

/// Spacing scale in px (4px grid). `px(space::S4)`.
pub mod space {
    pub const S1: f32 = 4.;
    pub const S2: f32 = 8.;
    pub const S3: f32 = 12.;
    pub const S4: f32 = 16.;
    pub const S5: f32 = 20.;
    pub const S6: f32 = 24.;
    pub const S8: f32 = 32.;
    pub const S10: f32 = 40.;
    pub const S12: f32 = 48.;
    pub const S16: f32 = 64.;
}
