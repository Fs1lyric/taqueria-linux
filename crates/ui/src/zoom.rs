//! Ctrl + / Ctrl - zoom. Every layout size in Lumen goes through [`px`], which multiplies by the
//! current zoom; the window's rem size follows too (spacing helpers like `.p_4()` are rems).
//! Corner radii (`theme::radius`) are `const` and stay unscaled.

use std::sync::atomic::{AtomicU32, Ordering};

use gpui_kit::Pixels;

pub const MIN: f32 = 0.5;
pub const MAX: f32 = 2.0;
/// Browser-like steps.
const STEPS: &[f32] = &[0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];

static ZOOM: AtomicU32 = AtomicU32::new(0x3F80_0000); // 1.0f32

pub fn zoom() -> f32 {
    f32::from_bits(ZOOM.load(Ordering::Relaxed))
}

pub fn set_zoom(z: f32) {
    ZOOM.store(z.clamp(MIN, MAX).to_bits(), Ordering::Relaxed);
}

/// The next step up (`dir > 0`) or down from the current zoom.
pub fn step(dir: i32) -> f32 {
    let z = zoom();
    let next = if dir > 0 { STEPS.iter().copied().find(|s| *s > z + 0.001) } else { STEPS.iter().rev().copied().find(|s| *s < z - 0.001) };
    next.unwrap_or(z)
}

/// `gpui::px`, scaled by the zoom.
pub fn px(v: f32) -> Pixels {
    gpui_kit::px(v * zoom())
}

/// The window's size in layout units (unscaled viewport / zoom): compare this, not
/// `viewport_size()`, against sizes that went through [`px`].
pub fn viewport(window: &gpui_kit::Window) -> gpui_kit::Size<f32> {
    let v = window.viewport_size();
    gpui_kit::size(v.width.as_f32() / zoom(), v.height.as_f32() / zoom())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_and_clamps() {
        set_zoom(1.0);
        assert_eq!(step(1), 1.1);
        assert_eq!(step(-1), 0.9);
        set_zoom(2.0);
        assert_eq!(step(1), 2.0);
        set_zoom(9.0);
        assert_eq!(zoom(), MAX);
        set_zoom(1.0);
        assert_eq!(f32::from(px(10.)), 10.);
    }
}
