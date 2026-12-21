//! Color emoji as images. GPUI doesn't draw color font glyphs, so Lumen renders them itself with
//! DirectWrite + Direct2D (color fonts on) from Windows' Segoe UI Emoji into a BGRA bitmap.

use windows::{
    Win32::{
        Graphics::{
            Direct2D::{
                Common::{D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT},
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
                D2D1_RENDER_TARGET_USAGE_NONE, D2D1_FEATURE_LEVEL_DEFAULT, D2D1CreateFactory, ID2D1Factory,
            },
            DirectWrite::{
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_MEASURING_MODE_NATURAL,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWriteCreateFactory, IDWriteFactory,
            },
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Imaging::{CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapCacheOnLoad},
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    },
};
use windows_core::w;

/// Windows' text and imaging factories, made once and reused for every emoji. Not thread-safe:
/// keep one per thread.
pub struct Renderer {
    wic: IWICImagingFactory,
    d2d: ID2D1Factory,
    dw: IDWriteFactory,
}

impl Renderer {
    pub fn new() -> Option<Renderer> {
        crate::media::mta();
        unsafe {
            Some(Renderer {
                wic: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?,
                d2d: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?,
                dw: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?,
            })
        }
    }

    /// `emoji` drawn in a `side × side` px square, BGRA premultiplied. `None` if the font has no glyph.
    pub fn render(&self, emoji: &str, side: u32) -> Option<Vec<u8>> {
        let side = side.clamp(8, 256);
        unsafe {
            let bmp = self.wic.CreateBitmap(side, side, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad).ok()?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.,
                dpiY: 96.,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let rt = self.d2d.CreateWicBitmapRenderTarget(&bmp, &props).ok()?;
            let size = side as f32 * 0.78;
            let fmt = self.dw.CreateTextFormat(w!("Segoe UI Emoji"), None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us")).ok()?;
            fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER).ok()?;
            fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER).ok()?;
            let brush = rt.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0., g: 0., b: 0., a: 1. }, None).ok()?;
            let text: Vec<u16> = emoji.encode_utf16().collect();
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F { r: 0., g: 0., b: 0., a: 0. }));
            let rect = D2D_RECT_F { left: 0., top: 0., right: side as f32, bottom: side as f32 };
            rt.DrawText(&text, &fmt, &rect, &brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, DWRITE_MEASURING_MODE_NATURAL);
            rt.EndDraw(None, None).ok()?;
            let mut buf = vec![0u8; (side * side * 4) as usize];
            bmp.CopyPixels(std::ptr::null(), side * 4, &mut buf).ok()?;
            // Fully transparent means the font had no glyph.
            buf.chunks_exact(4).any(|p| p[3] != 0).then_some(buf)
        }
    }
}

/// One-off render (makes its own factories).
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
