//! Scales (space, radius, size), shadows and the focus ring. Colours come from `theme`.

use gpui_kit::{BoxShadow, Hsla, point, rgba};

pub use super::theme::{Ink, ink};

use crate::zoom::px;

/// Space scale: 2, 4, 6, 8, 10, 12, 16, 20, 24, 32, 48.
pub mod space {
    pub const S2: f32 = 2.;
    pub const S4: f32 = 4.;
    pub const S6: f32 = 6.;
    pub const S8: f32 = 8.;
    pub const S10: f32 = 10.;
    pub const S12: f32 = 12.;
    pub const S16: f32 = 16.;
    pub const S20: f32 = 20.;
    pub const S24: f32 = 24.;
    pub const S32: f32 = 32.;
    pub const S48: f32 = 48.;
    pub const ALL: [f32; 11] = [S2, S4, S6, S8, S10, S12, S16, S20, S24, S32, S48];
}

/// Radius scale: 4, 6, 8, 12, 16 (+ full for circles and pills).
pub mod radius {
    pub const R4: f32 = 4.;
    pub const R6: f32 = 6.;
    pub const R8: f32 = 8.;
    pub const R12: f32 = 12.;
    pub const R16: f32 = 16.;
    pub const FULL: f32 = 9999.;
    pub const ALL: [f32; 5] = [R4, R6, R8, R12, R16];
    /// Windows 11 window corner; the page card's inset radius nests inside it.
    pub const WINDOW: f32 = 8.;
}

/// Concentric inner radius: outer minus each inset, never below 0 (a pill stays a pill).
pub fn nest(outer: f32, insets: &[f32]) -> f32 {
    if outer >= radius::FULL { outer } else { (outer - insets.iter().sum::<f32>()).max(0.) }
}

/// Control heights 28 / 32 / 40.
pub mod size {
    pub const SM: f32 = 28.;
    pub const MD: f32 = 32.;
    pub const LG: f32 = 40.;
}

fn shadow(y: f32, blur: f32, color: u32) -> BoxShadow {
    BoxShadow { color: rgba(color).into(), offset: point(px(0.), px(y)), blur_radius: px(blur), spread_radius: px(0.), inset: false }
}

/// Shadows go on floating layers only (menus, toasts, dialogs, viewer, jump buttons).
pub fn shadow_sm() -> Vec<BoxShadow> {
    vec![shadow(1., 2., 0x0000004d)]
}
pub fn shadow_md() -> Vec<BoxShadow> {
    vec![shadow(4., 12., 0x00000059)]
}
pub fn shadow_lg() -> Vec<BoxShadow> {
    vec![shadow(16., 40., 0x00000080)]
}

/// Keyboard focus ring: 2 px accent @ 0.6, 1 px off the edge (`under` = the surface behind).
pub fn focus_ring(under: Hsla) -> Vec<BoxShadow> {
    let ring = |spread: f32, color: Hsla| BoxShadow { color, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(spread), inset: false };
    vec![ring(3., ink().focus), ring(1., under)]
}
