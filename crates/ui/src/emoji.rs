//! Apple emoji: every one the font has (sequences too: skin tones, ZWJ families and professions,
//! flags, keycaps), from one embedded pack (`assets/emoji.pack`, built by
//! `assets/emoji-src/build_emoji.py`).
//!
//! Text is split into grapheme clusters; a cluster that's an emoji gets a key (its codepoints in
//! hex, FE0F dropped, like the pack's). Images are decoded on demand off the UI thread and kept in
//! a capped cache (each one also lives in GPUI's atlas, so evicted ones are dropped from it).
//! Emoji the pack doesn't have are drawn by Windows through [`EMOJI_REQUEST`].

use std::{
    collections::{HashMap, HashSet, VecDeque},
    ops::Range,
    sync::{Arc, OnceLock},
};

use gpui_kit::{App, Global, RenderImage};
use unicode_segmentation::UnicodeSegmentation;

static PACK: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/emoji.pack"));

/// Decoded images kept at once (64 px BGRA: ~16 KB each, so ~20 MB at most).
const CAP: usize = 1200;

/// key → (offset, length) of its PNG in the pack.
fn index() -> &'static HashMap<&'static str, (usize, usize)> {
    static INDEX: OnceLock<HashMap<&'static str, (usize, usize)>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut m = HashMap::new();
        let u16_at = |p: usize| u16::from_le_bytes([PACK[p], PACK[p + 1]]) as usize;
        let u32_at = |p: usize| u32::from_le_bytes([PACK[p], PACK[p + 1], PACK[p + 2], PACK[p + 3]]) as usize;
        if PACK.get(..4) != Some(b"EMJ1") {
            return m;
        }
        let n = u32_at(4);
        let mut p = 8;
        let mut entries = Vec::with_capacity(n);
        for _ in 0..n {
            let len = u16_at(p);
            let key = std::str::from_utf8(&PACK[p + 2..p + 2 + len]).unwrap_or("");
            p += 2 + len;
            entries.push((key, u32_at(p), u32_at(p + 4)));
            p += 8;
        }
        // Offsets count from the end of the index.
        for (key, off, len) in entries {
            m.insert(key, (p + off, len));
        }
        m
    })
}

/// The pack has an image for `key`.
pub fn in_pack(key: &str) -> bool {
    index().contains_key(key)
}

/// "1f44d-1f3fd" for 👍🏽 (FE0F dropped, as in the pack).
pub fn key_of(cluster: &str) -> String {
    let mut k = String::new();
    for c in cluster.chars().filter(|c| *c != '\u{FE0F}') {
        if !k.is_empty() {
            k.push('-');
        }
        k.push_str(&format!("{:x}", c as u32));
    }
    k
}

/// The emoji a key stands for, as text (FE0F after a lone text-style symbol, so it shows as emoji).
pub fn text_of(key: &str) -> String {
    let mut s: String = key.split('-').filter_map(|h| u32::from_str_radix(h, 16).ok().and_then(char::from_u32)).collect();
    if s.chars().count() == 1 && !default_emoji(s.chars().next().unwrap_or(' ')) {
        s.push('\u{FE0F}');
    }
    s
}

/// Pictographs that are emoji even without FE0F (Instagram sends ❤ bare, for one).
fn default_emoji(c: char) -> bool {
    let u = c as u32;
    u >= 0x1F000 || (0x2600..=0x27BF).contains(&u) || (0x2300..=0x23FF).contains(&u) || (0x2B00..=0x2BFF).contains(&u)
}

/// The key if this grapheme cluster is an emoji: in the pack, or a pictograph Windows can draw.
/// Digits, `#`, `©` and other text-first symbols count only in emoji form (FE0F, keycap).
pub fn emoji_key(cluster: &str) -> Option<String> {
    let mut chars = cluster.chars().filter(|c| *c != '\u{FE0F}');
    let first = chars.next()?;
    if cluster.contains('\u{FE0E}') {
        return None;
    }
    let single = chars.next().is_none();
    if single && !default_emoji(first) && !cluster.contains('\u{FE0F}') {
        return None;
    }
    let key = key_of(cluster);
    (in_pack(&key) || cluster.chars().any(default_emoji)).then_some(key)
}

/// Text cut into runs: `None` for plain text, `Some(key)` for one emoji.
pub fn segments(text: &str) -> Vec<(Range<usize>, Option<String>)> {
    let mut out: Vec<(Range<usize>, Option<String>)> = Vec::new();
    for (i, g) in text.grapheme_indices(true) {
        let r = i..i + g.len();
        match emoji_key(g) {
            Some(k) => out.push((r, Some(k))),
            None => match out.last_mut() {
                Some((last, None)) => last.end = r.end,
                _ => out.push((r, None)),
            },
        }
    }
    out
}

/// Any emoji in `text`?
pub fn has_any(text: &str) -> bool {
    text.grapheme_indices(true).any(|(_, g)| emoji_key(g).is_some())
}

/// Asks the app to have Windows draw an emoji the pack lacks (by key; the image comes back
/// through [`insert`]). Set once at startup.
pub static EMOJI_REQUEST: OnceLock<Box<dyn Fn(String) + Send + Sync>> = OnceLock::new();

/// Decoded emoji images.
#[derive(Default)]
pub struct EmojiImages {
    map: HashMap<String, Arc<RenderImage>>,
    order: VecDeque<String>,
    pending: HashSet<String>,
}
impl Global for EmojiImages {}

/// File a finished image (decoded here, or drawn by Windows), evicting the oldest past the cap.
pub fn insert(key: String, img: Arc<RenderImage>, cx: &mut App) {
    let cache = cx.default_global::<EmojiImages>();
    cache.pending.remove(&key);
    if cache.map.insert(key.clone(), img).is_none() {
        cache.order.push_back(key);
    }
    let mut evicted = Vec::new();
    while cache.order.len() > CAP {
        if let Some(old) = cache.order.pop_front()
            && let Some(img) = cache.map.remove(&old)
        {
            evicted.push(img);
        }
    }
    for img in evicted {
        cx.drop_image(img, None);
    }
}

/// The image for `key` if it's ready; otherwise starts getting it (a redraw follows) and gives
/// `None` for now.
pub fn image(key: &str, cx: &mut App) -> Option<Arc<RenderImage>> {
    let cache = cx.default_global::<EmojiImages>();
    if let Some(i) = cache.map.get(key) {
        return Some(i.clone());
    }
    if !cache.pending.insert(key.to_owned()) {
        return None;
    }
    let key = key.to_owned();
    match index().get(key.as_str()).copied() {
        Some((off, len)) => {
            let task = cx.background_executor().spawn(async move { crate::assets::decode_png(&PACK[off..off + len]) });
            cx.spawn(async move |cx| {
                let img = task.await;
                cx.update(|cx| match img {
                    Some(img) => {
                        insert(key, img, cx);
                        cx.refresh_windows();
                    }
                    None => drop(cx.default_global::<EmojiImages>().pending.remove(&key)),
                });
            })
            .detach();
        }
        None => {
            if let Some(request) = EMOJI_REQUEST.get() {
                request(key);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequences_are_one_emoji() {
        let s = segments("hi 👍🏽 👩‍💻🇬🇪 1 1️⃣ ❤ ©");
        let keys: Vec<String> = s.iter().filter_map(|(_, k)| k.clone()).collect();
        assert_eq!(keys, ["1f44d-1f3fd", "1f469-200d-1f4bb", "1f1ec-1f1ea", "31-20e3", "2764"]);
        assert!(in_pack("1f44d-1f3fd") && in_pack("1f469-200d-1f4bb"));
        assert_eq!(text_of("2764"), "❤");
        assert_eq!(text_of("a9"), "©\u{FE0F}");
    }
}
