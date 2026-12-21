//! Color emoji as images. GPUI doesn't draw color font glyphs, so Lumen renders them itself with
//! Pango + cairo (color fonts on) from the system's emoji font (Noto Color Emoji) into a BGRA
//! bitmap.

use cairo::{Context, Format, ImageSurface};

const FONT: &str = "Noto Color Emoji";

/// Kept for the app's API (one per thread). Pango and cairo need no shared factories, so it
/// holds nothing.
pub struct Renderer(());

impl Renderer {
    pub fn new() -> Option<Renderer> {
        Some(Renderer(()))
    }

    /// `emoji` drawn in a `side × side` px square, BGRA premultiplied. `None` if no font has a glyph.
    pub fn render(&self, emoji: &str, side: u32) -> Option<Vec<u8>> {
        let side = side.clamp(8, 256);
        let mut surface = ImageSurface::create(Format::ARgb32, side as i32, side as i32).ok()?;
        {
            let cr = Context::new(&surface).ok()?;
            let layout = pangocairo::functions::create_layout(&cr);
            let mut desc = pango::FontDescription::new();
            desc.set_family(FONT);
            desc.set_absolute_size(side as f64 * 0.78 * pango::SCALE as f64);
            layout.set_font_description(Some(&desc));
            layout.set_text(emoji);
            // Centre the ink, not the line box: emoji fonts sit high in their line.
            let (ink, _) = layout.pixel_extents();
            let x = (side as f64 - ink.width() as f64) / 2. - ink.x() as f64;
            let y = (side as f64 - ink.height() as f64) / 2. - ink.y() as f64;
            cr.move_to(x, y);
            pangocairo::functions::show_layout(&cr, &layout);
        }
        surface.flush();
        let stride = surface.stride() as usize;
        let data = surface.data().ok()?;
        // cairo's ARGB32 is premultiplied BGRA in memory on little-endian machines.
        let row = side as usize * 4;
        let mut buf = Vec::with_capacity(row * side as usize);
        for y in 0..side as usize {
            buf.extend_from_slice(&data[y * stride..y * stride + row]);
        }
        // Fully transparent means no font had the glyph.
        buf.chunks_exact(4).any(|p| p[3] != 0).then_some(buf)
    }
}

/// One-off render.
pub fn render(emoji: &str, side: u32) -> Option<Vec<u8>> {
    Renderer::new()?.render(emoji, side)
}

#[cfg(test)]
mod tests {
    #[test]
    fn renders_on_worker_threads_at_72() {
        let ok: Vec<bool> = (0..4).map(|i| std::thread::spawn(move || super::render(&char::from_u32(0x1F600 + i).unwrap().to_string(), 72).is_some()).join().unwrap()).collect();
        assert_eq!(ok, vec![true; 4]);
    }

    #[test]
    fn renders_a_color_emoji() {
        let px = super::render("\u{1F600}", 32).expect("rendered");
        assert_eq!(px.len(), 32 * 32 * 4);
        // Color: some pixel isn't grey.
        assert!(px.chunks_exact(4).any(|p| p[3] > 0 && (p[0] as i32 - p[2] as i32).abs() > 30));
    }
}
