//! Design tokens (contrast-checked).

use gpui_kit::{App, BoxShadow, Global, Hsla, Pixels, px, rgb, rgba};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Dark,
    Light,
}

#[derive(Clone, Debug)]
pub struct Theme {
    pub mode: Mode,
    pub bg_window: Hsla,
    pub bg_app: Hsla,
    pub surface1: Hsla,
    pub surface2: Hsla,
    pub surface3: Hsla,
    /// Never a text background (skeletons, pressed fills only).
    pub surface4: Hsla,
    pub overlay_hover: Hsla,
    pub overlay_press: Hsla,
    pub scrim: Hsla,
    pub border_subtle: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    /// Inner top highlight for raised surfaces (bevel).
    pub highlight: Hsla,
    pub text: Hsla,
    pub text_secondary: Hsla,
    pub text_tertiary: Hsla,
    pub text_disabled: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub bubble_out: Hsla,
    pub bubble_out_press: Hsla,
    pub on_accent: Hsla,
    /// Saturated base for buttons, bubbles and switches; carries `on_accent_fill` (white, or ink on light neutrals).
    pub accent_fill: Hsla,
    pub accent_fill_hover: Hsla,
    pub on_accent_fill: Hsla,
    pub heart: Hsla,
    /// Red count badge fill: darker than `heart` so white text passes 4.5:1.
    pub badge: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    pub danger: Hsla,
    /// pastels: rose → peach → butter → lilac.
    pub ring_story: [Hsla; 4],
    pub ring_seen: Hsla,
    pub shadow_drop: [Hsla; 3],
}

impl Global for Theme {}

const WHITE: u32 = 0xffffff;
const BLACK: u32 = 0x000000;
/// Near-black text for bright accents.
const INK: u32 = 0x0f0f0f;
/// Contrast every accent pairing must reach (WCAG AA body text is 4.5; the rest is rounding margin).
const MIN: f32 = 4.6;

fn lin(v: u32) -> f32 {
    let v = v as f32 / 255.;
    if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}
fn lum(c: u32) -> f32 {
    0.2126 * lin(c >> 16 & 255) + 0.7152 * lin(c >> 8 & 255) + 0.0722 * lin(c & 255)
}
/// WCAG contrast ratio of two 0xRRGGBB colors.
pub fn contrast(a: u32, b: u32) -> f32 {
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}
fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |s: u32| ((a >> s & 255) as f32 * (1. - t) + (b >> s & 255) as f32 * t).round() as u32;
    ch(16) << 16 | ch(8) << 8 | ch(0)
}
/// `base`, nudged toward `target` just until it has `min` contrast against `bg`.
fn toward(base: u32, target: u32, bg: u32, min: f32) -> u32 {
    (0..=50).map(|i| mix(base, target, i as f32 / 50.)).find(|&c| contrast(c, bg) >= min).unwrap_or(target)
}

/// Light / dark choice: System follows Windows' app mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pref {
    System,
    Light,
    Dark,
}

impl Pref {
    pub const ALL: [Pref; 3] = [Pref::System, Pref::Light, Pref::Dark];
    pub fn key(self) -> &'static str {
        match self {
            Pref::System => "system",
            Pref::Light => "light",
            Pref::Dark => "dark",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Pref::System => "System",
            Pref::Light => "Light",
            Pref::Dark => "Dark",
        }
    }
    pub fn from_key(k: &str) -> Self {
        Self::ALL.into_iter().find(|p| p.key() == k).unwrap_or(Pref::System)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accent {
    Windows,
    Instagram,
    Rose,
    Sunset,
    Lime,
    Grape,
    Graphite,
}

impl Accent {
    pub const ALL: [Accent; 7] = [Accent::Windows, Accent::Instagram, Accent::Rose, Accent::Sunset, Accent::Lime, Accent::Grape, Accent::Graphite];
    pub fn key(self) -> &'static str {
        match self {
            Accent::Windows => "windows",
            Accent::Instagram => "instagram",
            Accent::Rose => "rose",
            Accent::Sunset => "sunset",
            Accent::Lime => "lime",
            Accent::Grape => "grape",
            Accent::Graphite => "graphite",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Accent::Windows => "Windows",
            Accent::Instagram => "Instagram",
            Accent::Rose => "Rose",
            Accent::Sunset => "Sunset",
            Accent::Lime => "Lime",
            Accent::Grape => "Grape",
            Accent::Graphite => "Graphite",
        }
    }
    pub fn from_key(k: &str) -> Self {
        Self::ALL.into_iter().find(|a| a.key() == k).unwrap_or(Accent::Windows)
    }
    /// The preset's base color; `windows` is the live Windows accent.
    pub fn base(self, mode: Mode, windows: u32) -> u32 {
        match self {
            Accent::Windows => windows,
            Accent::Instagram => 0x0095f6,
            Accent::Rose => 0xe8406c,
            Accent::Sunset => 0xf5762a,
            Accent::Lime => 0x3fb950,
            Accent::Grape => 0x8b5cf6,
            Accent::Graphite if mode == Mode::Dark => 0xe6e5e1,
            Accent::Graphite => 0x2b2a28,
        }
    }
}

/// What the user picked plus what Windows currently says; the theme is rebuilt from this.
#[derive(Clone, Copy, Debug)]
pub struct Appearance {
    pub pref: Pref,
    pub accent: Accent,
    pub system_dark: bool,
    pub windows_accent: u32,
}

impl Global for Appearance {}

impl Appearance {
    pub fn mode(&self) -> Mode {
        match self.pref {
            Pref::Dark => Mode::Dark,
            Pref::Light => Mode::Light,
            Pref::System if self.system_dark => Mode::Dark,
            Pref::System => Mode::Light,
        }
    }
    pub fn theme(&self) -> Theme {
        let m = self.mode();
        Theme::build(m, self.accent.base(m, self.windows_accent))
    }
}

/// Debug-build check that every preset passes in both modes, with a spread of Windows accents.
pub fn self_check() {
    if !cfg!(debug_assertions) {
        return;
    }
    for mode in [Mode::Dark, Mode::Light] {
        let bg = if mode == Mode::Dark { 0x121211 } else { 0xfbfaf9 };
        for accent in Accent::ALL {
            for win in [0x0078d4, 0xffb900, 0x767676, 0xffffff, 0x000000, 0xe81123] {
                let t = Theme::build(mode, accent.base(mode, win));
                let hex = |h: Hsla| u32::from(gpui_kit::Rgba::from(h)) >> 8;
                let (a, on, f, fh, onf, b) = (hex(t.accent), hex(t.on_accent), hex(t.accent_fill), hex(t.accent_fill_hover), hex(t.on_accent_fill), hex(t.bubble_out));
                debug_assert!(contrast(a, bg) >= 4.5 && contrast(on, a) >= 4.5 && contrast(onf, f) >= 4.5 && contrast(onf, fh) >= 4.5 && contrast(onf, b) >= 4.5, "{accent:?} {mode:?} {win:06x}");
            }
        }
    }
    debug_assert!(contrast(0xdc2c4c, WHITE) >= 4.5);
}

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}
fn ca(hex_rgba: u32) -> Hsla {
    rgba(hex_rgba).into()
}

impl Theme {
    fn dark_base() -> Self {
        Self {
            mode: Mode::Dark,
            bg_window: c(0x0e0e0d),
            bg_app: c(0x121211),
            surface1: c(0x181817),
            surface2: c(0x1f1f1d),
            surface3: c(0x272725),
            surface4: c(0x30302d),
            overlay_hover: ca(0xffffff0a),
            overlay_press: ca(0xffffff12),
            scrim: ca(0x000000b3),
            border_subtle: ca(0xffffff0d),
            border: ca(0xffffff17),
            border_strong: ca(0xffffff26),
            highlight: ca(0xffffff0d),
            text: c(0xf2f1ee),
            text_secondary: c(0xb3b1ab),
            text_tertiary: c(0x989790),
            text_disabled: c(0x4d4c48),
            accent: c(0x3d8bff),
            accent_hover: c(0x5a9cff),
            bubble_out: c(0x2563eb),
            bubble_out_press: c(0x1d4fd0),
            on_accent: c(0xffffff),
            accent_fill: c(0x2563eb),
            accent_fill_hover: c(0x1d4fd0),
            on_accent_fill: c(0xffffff),
            heart: c(0xff3b5c),
            badge: c(0xdc2c4c),
            success: c(0x2fcf7d),
            warning: c(0xffbe3d),
            danger: c(0xff5a4e),
            ring_story: [c(0xffd600), c(0xff7a00), c(0xff0169), c(0xd300c5)],
            ring_seen: c(0x2b3036),
            shadow_drop: [ca(0x00000052), ca(0x0000003d), ca(0x00000066)],
        }
    }

    fn light_base() -> Self {
        Self {
            mode: Mode::Light,
            bg_window: c(0xf3f2ef),
            bg_app: c(0xfbfaf9),
            surface1: c(0xf6f5f2),
            surface2: c(0xffffff),
            surface3: c(0xffffff),
            surface4: c(0xefeeea),
            overlay_hover: ca(0x0000000a),
            overlay_press: ca(0x00000012),
            scrim: ca(0x00000066),
            border_subtle: ca(0x0000000d),
            border: ca(0x00000017),
            border_strong: ca(0x00000029),
            highlight: ca(0xffffff99),
            text: c(0x1c1b1a),
            text_secondary: c(0x4f4c48),
            text_tertiary: c(0x6e6b66),
            text_disabled: c(0xc2c0bb),
            accent: c(0x1d5fd6),
            accent_hover: c(0x1f6fe5),
            bubble_out: c(0x2563eb),
            bubble_out_press: c(0x1d4fd0),
            on_accent: c(0xffffff),
            accent_fill: c(0x2563eb),
            accent_fill_hover: c(0x1d4fd0),
            on_accent_fill: c(0xffffff),
            heart: c(0xf0284a),
            badge: c(0xdc2c4c),
            success: c(0x1f9d5c),
            warning: c(0xb7791f),
            danger: c(0xd93a2f),
            ring_story: [c(0xffd600), c(0xff7a00), c(0xff0169), c(0xd300c5)],
            ring_seen: c(0xdbdfe4),
            shadow_drop: [ca(0x0000000f), ca(0x0000000a), ca(0x0000000f)],
        }
    }

    pub fn dark() -> Self {
        Self::build(Mode::Dark, Accent::Instagram.base(Mode::Dark, 0))
    }

    pub fn light() -> Self {
        Self::build(Mode::Light, Accent::Instagram.base(Mode::Light, 0))
    }

    /// The whole theme from a mode and one base accent color (0xRRGGBB).
    pub fn build(mode: Mode, base: u32) -> Self {
        let mut t = if mode == Mode::Dark { Self::dark_base() } else { Self::light_base() };
        // Accent text must read on the app bg and the raised surfaces; light mode ends on the
        // darkest of them.
        let (bg, target, step) = if mode == Mode::Dark { (0x1f1f1d, WHITE, WHITE) } else { (0xf6f5f2, BLACK, BLACK) };
        let accent = toward(base, target, bg, MIN);
        let on = if contrast(WHITE, accent) >= contrast(INK, accent) { WHITE } else { INK };
        // Fill: the saturated base, darkened only until WHITE text passes. Near-neutral bases
        // (Graphite) keep their color and take white or ink, whichever reads better.
        let ch = [16, 8, 0].map(|s| base >> s & 255);
        let neutral = ch.iter().max().unwrap() - ch.iter().min().unwrap() < 24 && contrast(WHITE, base).max(contrast(INK, base)) >= MIN;
        let (fill, on_fill) = if neutral {
            (base, if contrast(WHITE, base) >= contrast(INK, base) { WHITE } else { INK })
        } else {
            (toward(base, BLACK, WHITE, MIN), WHITE)
        };
        let against = if on_fill == WHITE { BLACK } else { WHITE };
        t.accent = c(accent);
        t.accent_hover = c(mix(accent, step, 0.14));
        t.on_accent = c(on);
        t.accent_fill = c(fill);
        // Hover/press move away from the text color, so contrast only goes up.
        t.accent_fill_hover = c(mix(fill, against, 0.1));
        t.on_accent_fill = c(on_fill);
        t.bubble_out = c(fill);
        t.bubble_out_press = c(mix(fill, against, 0.18));
        t
    }

    /// Card: 1px ring + tight drop.
    pub fn e1(&self) -> Vec<BoxShadow> {
        vec![ring(self.border), drop(0., 1., 2., 0., self.shadow_drop[0])]
    }
    /// Popover / menu / toast.
    pub fn e2(&self) -> Vec<BoxShadow> {
        vec![
            ring(self.border),
            inner_top(self.highlight),
            drop(0., 4., 8., -4., self.shadow_drop[1]),
            drop(0., 16., 24., -8., self.shadow_drop[2]),
        ]
    }
    /// Palette / story chrome.
    pub fn e3(&self) -> Vec<BoxShadow> {
        vec![
            ring(self.border_strong),
            inner_top(self.highlight),
            drop(0., 8., 16., -4., self.shadow_drop[1]),
            drop(0., 24., 32., -8., self.shadow_drop[2]),
        ]
    }
}

fn drop(x: f32, y: f32, blur: f32, spread: f32, color: Hsla) -> BoxShadow {
    BoxShadow::new(px(x), px(y), color).blur_radius(px(blur)).spread_radius(px(spread))
}
fn ring(color: Hsla) -> BoxShadow {
    drop(0., 0., 0., 1., color)
}
fn inner_top(color: Hsla) -> BoxShadow {
    drop(0., 1., 0., 0., color).inset()
}

pub fn theme(cx: &App) -> &Theme {
    cx.global::<Theme>()
}

/// Radii.
pub mod radius {
    use super::*;
    pub const HAIR: Pixels = px(2.);
    pub const XS: Pixels = px(4.);
    pub const SM: Pixels = px(6.);
    pub const MD: Pixels = px(8.);
    pub const LG: Pixels = px(12.);
    pub const XL: Pixels = px(16.);
    pub const XL2: Pixels = px(20.);
    pub const XXL: Pixels = px(24.);
    pub const BUBBLE: Pixels = px(18.);
    pub const BUBBLE_INNER: Pixels = px(6.);
    pub const FULL: Pixels = px(9999.);
}

/// Black overlay strength for text/controls over photos and video.
#[derive(Clone, Copy)]
pub enum Scrim {
    /// 40%: play badge, dimmed story label.
    Subtle,
    /// 60%: pills, round media buttons, modal backdrops.
    Medium,
    /// 70%: hover overlays on grid tiles, seen-story label.
    Strong,
    /// 92%: lightbox / viewer backdrop.
    Full,
}

impl Scrim {
    /// Overlay colour at this level.
    pub fn color(self) -> Hsla {
        self.at(match self { Scrim::Subtle => 0.4, Scrim::Medium => 0.6, Scrim::Strong => 0.7, Scrim::Full => 0.92 })
    }
    /// Black at an explicit alpha, for animated fades (e.g. `Scrim::Full.at(0.92 * open)`).
    pub fn at(self, a: f32) -> Hsla {
        gpui_kit::hsla(0., 0., 0., a)
    }
}

/// Bottom-anchored fade: transparent at the top to `level` at the bottom (captions, seek bars).
pub fn scrim_bottom(level: Scrim) -> gpui_kit::Background {
    gpui_kit::linear_gradient(180., gpui_kit::linear_color_stop(Scrim::Subtle.at(0.), 0.), gpui_kit::linear_color_stop(level.color(), 1.))
}

/// Top-anchored fade: `level` at the top to transparent at the bottom (story header, top controls).
pub fn scrim_top(level: Scrim) -> gpui_kit::Background {
    gpui_kit::linear_gradient(180., gpui_kit::linear_color_stop(level.color(), 0.), gpui_kit::linear_color_stop(Scrim::Subtle.at(0.), 1.))
}
