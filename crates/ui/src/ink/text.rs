//! Type (DESIGN.md 1.2): DM Sans Taqueria (DM Sans 9pt + Inter Cyrillic/Greek + SB Georgian, one merged
//! file per weight, see assets/fonts-src). The user text size (12-16, body 13) scales the table.

use std::sync::atomic::{AtomicU32, Ordering};

use gpui_kit::{FontFeatures, FontWeight, Styled};

use crate::zoom::px;

pub const FONT: &str = "DM Sans Taqueria";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum T {
    /// 11 / 14 · 500: badges, micro labels.
    Xs,
    /// 12 / 16 · 400: timestamps, meta.
    Sm,
    /// 13 / 18 · 400: lists, captions, UI.
    Body,
    /// 13 / 18 · 600: names.
    BodyStrong,
    /// 14 / 20 · 400: bubbles, comments.
    Msg,
    /// 15 / 20 · 600: chat header name, post author.
    Lg,
    /// 20 / 26 · 600: section titles, profile name.
    Title,
    /// 28 / 34 · 600: empty states, onboarding.
    Display,
}

impl T {
    pub const ALL: [T; 8] = [T::Xs, T::Sm, T::Body, T::BodyStrong, T::Msg, T::Lg, T::Title, T::Display];

    /// (size, line height, weight) at the default text size.
    pub fn metrics(self) -> (f32, f32, FontWeight) {
        match self {
            T::Xs => (11., 14., FontWeight::MEDIUM),
            T::Sm => (12., 16., FontWeight::NORMAL),
            T::Body => (13., 18., FontWeight::NORMAL),
            T::BodyStrong => (13., 18., FontWeight::SEMIBOLD),
            T::Msg => (14., 20., FontWeight::NORMAL),
            T::Lg => (15., 20., FontWeight::SEMIBOLD),
            T::Title => (20., 26., FontWeight::SEMIBOLD),
            T::Display => (28., 34., FontWeight::SEMIBOLD),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            T::Xs => "xs",
            T::Sm => "sm",
            T::Body => "body",
            T::BodyStrong => "body.strong",
            T::Msg => "msg",
            T::Lg => "lg",
            T::Title => "title",
            T::Display => "display",
        }
    }
}

static TEXT_SIZE: AtomicU32 = AtomicU32::new(0x4150_0000); // 13.0f32

/// The user's text size (body px, 12-16): every style scales by `size / 13`.
pub fn set_text_size(size: f32) {
    TEXT_SIZE.store(size.clamp(12., 16.).to_bits(), Ordering::Relaxed);
}
pub fn text_size() -> f32 {
    f32::from_bits(TEXT_SIZE.load(Ordering::Relaxed))
}

pub trait InkText: Styled + Sized {
    fn ink(self, t: T) -> Self {
        let (size, line, weight) = t.metrics();
        let k = text_size() / 13.;
        // Sizes to half pixels, lines to whole ones, so scaled text stays crisp.
        self.font_family(FONT).text_size(px((size * k * 2.).round() / 2.)).line_height(px((line * k).round())).font_weight(weight)
    }
    /// Tabular numerals (counts, times).
    fn tnum(self) -> Self {
        self.font_features(FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])))
    }
}

impl<E: Styled> InkText for E {}
