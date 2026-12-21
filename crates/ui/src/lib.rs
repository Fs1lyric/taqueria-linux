//! Lumen's design system: tokens, type, assets and restyled primitives. No Instagram logic.

pub mod assets;
pub mod emoji;
pub mod emoji_text;
pub mod ink;
pub mod primitives;
pub mod spacing;
pub mod theme;
pub mod typography;
pub mod zoom;

pub use emoji_text::{emoji_only, emoji_text};
pub use primitives::*;
pub use theme::{Accent, Appearance, Mode, Pref, Scrim, Theme, radius, scrim_bottom, scrim_top, theme};
pub use typography::{FONT, MONO, Type, TypeExt, font};
pub use spacing::space;
pub use zoom::px;

/// Reads right to left: the first letter with a direction is Arabic or Hebrew (#10), so the text
/// aligns right. Digits, punctuation and emoji don't decide.
pub fn is_rtl(text: &str) -> bool {
    text.chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(|c| matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF))
}

#[test]
fn rtl_by_first_letter() {
    assert!(is_rtl("123 مرحبا hello"));
    assert!(!is_rtl("hello مرحبا"));
    assert!(!is_rtl("🔥 ok"));
}
