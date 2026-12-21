//! Wrapped text with Apple emoji drawn as inline images.
//!
//! GPUI's DirectWrite path only rasterizes COLR color glyphs, so each emoji is replaced by an
//! EM SPACE placeholder (1em wide, in DM Sans' latin subset) and the PNG is painted over the
//! placeholder's position once the text has been laid out. Wrapping and measuring stay native.

use std::{rc::Rc, sync::Arc};

use crate::zoom::px;
use gpui_kit::{
    App, Bounds, Corners, DispatchPhase, Element, ElementId, GlobalElementId, HighlightStyle, Hsla, InspectorElementId,
    LayoutId, MouseButton, MouseUpEvent, Pixels, RenderImage, SharedString, StyledText, Window, point, size,
};


const PLACEHOLDER: char = '\u{2003}';
/// Emoji are drawn slightly larger than 1em, like native color emoji.
const EMOJI_SCALE: f32 = 1.18;

pub struct EmojiText {
    text: StyledText,
    /// The laid-out string (emoji as placeholders), for finding mentions.
    out: SharedString,
    /// (byte index of placeholder, emoji key)
    emoji: Vec<(usize, String)>,
    /// (source byte index, bytes dropped there) from emoji substitution, to map source ranges.
    shifts: Vec<(usize, usize)>,
    /// Styled runs in output byte ranges; applied together at layout (StyledText keeps only one set).
    highlights: Vec<(std::ops::Range<usize>, HighlightStyle)>,
    /// `@username` spans (output byte ranges) and what a click on one does.
    links: Vec<(std::ops::Range<usize>, String)>,
    on_link: Option<Rc<dyn Fn(&str, &mut Window, &mut App)>>,
}

/// Prepare text for display: emoji become placeholders. Cheap enough to call per render.
pub fn emoji_text(source: impl AsRef<str>) -> EmojiText {
    let source = source.as_ref();
    let mut out = String::with_capacity(source.len());
    let mut emoji = Vec::new();
    let mut shifts = Vec::new();
    for (r, key) in crate::emoji::segments(source) {
        match key {
            // One placeholder per emoji, however many codepoints it is (👩‍💻, 🇬🇪, 👍🏽).
            Some(k) => {
                emoji.push((out.len(), k));
                shifts.push((r.start, r.len() - PLACEHOLDER.len_utf8()));
                out.push(PLACEHOLDER);
            }
            None => {
                for (i, ch) in source[r.clone()].char_indices() {
                    if ch == '\u{fe0f}' {
                        shifts.push((r.start + i, ch.len_utf8()));
                    } else {
                        out.push(ch);
                    }
                }
            }
        }
    }
    let out = SharedString::from(out);
    EmojiText { text: StyledText::new(out.clone()), out, emoji, shifts, highlights: Vec::new(), links: Vec::new(), on_link: None }
}

impl EmojiText {
    /// Semibold for the first `len` bytes (e.g. a username before a caption), wrapping as one run.
    /// The prefix must not contain emoji, so its byte range is unchanged by placeholder substitution.
    pub fn bold_prefix(mut self, len: usize) -> Self {
        self.highlights.push((0..len, HighlightStyle { font_weight: Some(gpui_kit::FontWeight::SEMIBOLD), ..Default::default() }));
        self
    }

    /// Colour a byte range of the source text (e.g. a trailing "… more" in secondary).
    /// Must not overlap other styled ranges.
    pub fn color_range(mut self, range: std::ops::Range<usize>, color: Hsla) -> Self {
        let map = |ix: usize| ix - self.shifts.iter().take_while(|(at, _)| *at < ix).map(|(_, n)| n).sum::<usize>();
        let range = map(range.start)..map(range.end);
        self.highlights.push((range, HighlightStyle { color: Some(color), ..Default::default() }));
        self
    }
}

/// `@username` spans in `text` (byte ranges including the `@`, and the username): an `@` at the
/// start or after a non-word character, then Instagram's username characters.
pub fn mention_spans(text: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
    let mut out = Vec::new();
    let mut prev: Option<char> = None;
    for (i, ch) in text.char_indices() {
        if ch == '@' && prev.is_none_or(|p| !word(p)) {
            let name: String = text[i + 1..].chars().take_while(|c| word(*c)).collect();
            let name = name.trim_end_matches('.').to_owned();
            if !name.is_empty() {
                out.push((i..i + 1 + name.len(), name));
            }
        }
        prev = Some(ch);
    }
    out
}

impl EmojiText {
    /// `@username`s drawn in `color`, and `on_click(username)` when one is clicked.
    pub fn mentions(mut self, color: Hsla, on_click: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        for (range, name) in mention_spans(&self.out.clone()) {
            self.highlights.push((range.clone(), HighlightStyle { color: Some(color), font_weight: Some(gpui_kit::FontWeight::SEMIBOLD), ..Default::default() }));
            self.links.push((range, name));
        }
        if !self.links.is_empty() {
            self.on_link = Some(Rc::new(on_click));
        }
        self
    }
}

/// Up to three emoji and nothing else (rendered big): their keys.
pub fn emoji_only(source: &str) -> Option<Vec<String>> {
    let mut keys = Vec::new();
    for (r, key) in crate::emoji::segments(source) {
        match key {
            Some(k) => keys.push(k),
            None if source[r].trim().is_empty() => {}
            None => return None,
        }
    }
    (!keys.is_empty() && keys.len() <= 3).then_some(keys)
}

impl Element for EmojiText {
    type RequestLayoutState = ();
    type PrepaintState = Vec<(Bounds<Pixels>, Arc<RenderImage>)>;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        if !self.highlights.is_empty() {
            let mut runs = std::mem::take(&mut self.highlights);
            runs.sort_by_key(|(r, _)| r.start);
            self.text = std::mem::replace(&mut self.text, StyledText::new("")).with_highlights(runs);
        }
        self.text.request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.text.prepaint(id, inspector_id, bounds, state, window, cx);
        if self.emoji.is_empty() {
            return Vec::new();
        }
        let layout = self.text.layout().clone();
        let line_height = layout.line_height();
        let em = window.text_style().font_size.to_pixels(window.rem_size());
        let side = em * EMOJI_SCALE;
        self.emoji
            .iter()
            .filter_map(|(ix, key)| {
                let pos = layout.position_for_index(*ix)?;
                let img = crate::emoji::image(key, cx)?;
                let origin = point(pos.x + (em - side) / 2., pos.y + (line_height - side) / 2.);
                Some((Bounds::new(origin, size(side, side)), img))
            })
            .collect()
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut (),
        images: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.text.paint(id, inspector_id, bounds, state, &mut (), window, cx);
        if let Some(on_link) = self.on_link.clone() {
            let (layout, links) = (self.text.layout().clone(), self.links.clone());
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || e.button != MouseButton::Left || !bounds.contains(&e.position) {
                    return;
                }
                let Ok(ix) = layout.index_for_position(e.position) else { return };
                if let Some((_, name)) = links.iter().find(|(r, _)| r.contains(&ix)) {
                    on_link(name, window, cx);
                    cx.stop_propagation();
                }
            });
        }
        for (b, img) in images.drain(..) {
            window.paint_image(b, b, Corners::all(px(0.)), img, 0, false).ok();
        }
    }
}

#[test]
fn mentions_found() {
    let s = "hi @alex.b, mail a@b.com @x_1 @";
    let m: Vec<String> = mention_spans(s).into_iter().map(|(r, n)| format!("{}={n}", &s[r])).collect();
    assert_eq!(m, ["@alex.b=alex.b", "@x_1=x_1"]);
}

#[test]
fn color_range_maps_past_emoji() {
    // No emoji table in tests, so only variation selectors shift: "a\u{fe0f}b more" drops 3 bytes.
    let t = emoji_text("a\u{fe0f}b more").color_range(5..10, gpui_kit::black());
    assert_eq!(t.highlights[0].0, 2..7);
}
