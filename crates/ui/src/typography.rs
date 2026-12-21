//! Type scale. GPUI has no letter-spacing, so tracking tokens are not applied.

use crate::zoom::px;
use gpui_kit::{FontWeight, Styled};

/// Static DM Sans cuts in assets/fonts with no STAT table: DirectWrite builds family names from STAT
/// (it registered "DM Sans 14pt"), which made "DM Sans" miss and fall back to Segoe UI.
pub const FONT: &str = "DM Sans";
pub const MONO: &str = "DM Mono";

/// The UI font classic's screens draw with: DM Sans, or the new interface's merged DM Sans
/// (Georgian / Cyrillic included) while it hosts them.
pub fn font() -> &'static str {
    if crate::ink::theme::hosting() { crate::ink::FONT } else { FONT }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    Display,
    Title1,
    Title2,
    Headline,
    Body,
    BodyStrong,
    Message,
    Callout,
    CalloutStrong,
    Caption,
    /// Uppercase it yourself; GPUI has no text-transform.
    Micro,
    Mono,
}

impl Type {
    /// (size, line height, weight)
    pub fn metrics(self) -> (f32, f32, FontWeight) {
        use Type::*;
        // Hosted by the new interface: its type scale (DESIGN.md 1.2), so old screens match it.
        if crate::ink::theme::hosting() {
            return match self {
                Display => (28., 34., FontWeight::SEMIBOLD),
                Title1 | Title2 => (20., 26., FontWeight::SEMIBOLD),
                Headline => (15., 20., FontWeight::SEMIBOLD),
                Body | Callout => (13., 18., FontWeight::NORMAL),
                BodyStrong | CalloutStrong => (13., 18., FontWeight::SEMIBOLD),
                Message => (14., 20., FontWeight::NORMAL),
                Caption => (12., 16., FontWeight::NORMAL),
                Micro => (11., 14., FontWeight::MEDIUM),
                Mono => (12., 16., FontWeight::NORMAL),
            };
        }
        match self {
            Display => (32., 38., FontWeight::SEMIBOLD),
            Title1 => (24., 30., FontWeight::SEMIBOLD),
            Title2 => (20., 26., FontWeight::SEMIBOLD),
            Headline => (16., 22., FontWeight::SEMIBOLD),
            Body => (14., 20., FontWeight::NORMAL),
            BodyStrong => (14., 20., FontWeight::MEDIUM),
            // Instagram's bubble text: 15 / 20.
            Message => (15., 20., FontWeight::NORMAL),
            Callout => (13., 18., FontWeight::NORMAL),
            CalloutStrong => (13., 18., FontWeight::MEDIUM),
            Caption => (12., 16., FontWeight::MEDIUM),
            Micro => (11., 14., FontWeight::MEDIUM),
            Mono => (12., 16., FontWeight::NORMAL),
        }
    }
}

pub trait TypeExt: Styled + Sized {
    fn type_style(self, t: Type) -> Self {
        let (size, line, weight) = t.metrics();
        self.font_family(if t == Type::Mono { MONO } else { font() })
            .text_size(px(size))
            .line_height(px(line))
            .font_weight(weight)
    }
}

impl<T: Styled> TypeExt for T {}
