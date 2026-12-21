//! Animated GIFs and stickers in chats. Instagram sends them as animated WebP; the frames are
//! decoded once (scaled down, capped) into a multi-frame image, which GPUI's `img` plays itself.
//! At most two decodes run at a time so the shared thread pool stays free for everything else.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use gpui_kit::{App, Global, RenderImage};

const MAX_FRAMES: usize = 150;
const IN_FLIGHT: usize = 2;
/// Decoded animations kept (RGBA bytes, all frames); the least recently used go past this.
const BUDGET_BYTES: usize = 24 * 1024 * 1024;

#[derive(Default)]
struct Anims {
    /// `None`: tried and couldn't decode (fall back to the still).
    done: HashMap<String, Option<Arc<RenderImage>>>,
    pending: HashSet<String>,
    queue: Vec<(String, u32)>,
    /// Decoded ones, least recently used first, with their byte size.
    lru: Vec<(String, usize)>,
    bytes: usize,
}

fn bytes_of(img: &RenderImage) -> usize {
    let s = img.size(0);
    img.frame_count() * (s.width.0 as usize) * (s.height.0 as usize) * 4
}
impl Global for Anims {}

/// Free decoded animations (and their GPU frames) except the two shown last. Outside render only.
pub fn trim(cx: &mut App) {
    let a = cx.default_global::<Anims>();
    // Keep the two most recently shown (likely on screen): dropping them made stickers blink.
    let keep = a.lru.len().saturating_sub(2);
    let cold: Vec<(String, usize)> = a.lru.drain(..keep).collect();
    let mut freed = Vec::new();
    for (url, size) in cold {
        a.bytes = a.bytes.saturating_sub(size);
        if let Some(Some(img)) = a.done.remove(&url) {
            freed.push(img);
        }
    }
    for img in freed {
        cx.drop_image(img, None);
    }
}

/// The animation for `url` drawn about `side` px wide, once decoded; `None` meanwhile (show the
/// still) or if it isn't an animated WebP.
pub fn get(url: &str, side: u32, cx: &mut App) -> Option<Arc<RenderImage>> {
    let a = cx.default_global::<Anims>();
    if let Some(done) = a.done.get(url) {
        let done = done.clone();
        if let Some(i) = a.lru.iter().position(|(u, _)| u == url) {
            let e = a.lru.remove(i);
            a.lru.push(e);
        }
        return done;
    }
    if a.pending.insert(url.to_owned()) {
        a.queue.push((url.to_owned(), side));
        pump(cx);
    }
    None
}

fn pump(cx: &mut App) {
    let a = cx.default_global::<Anims>();
    let running = a.pending.len() - a.queue.len();
    if running >= IN_FLIGHT || a.queue.is_empty() {
        return;
    }
    let (url, side) = a.queue.remove(0);
    cx.spawn(async move |cx| {
        let u = url.clone();
        let image = cx.background_executor().spawn(async move { decode(&u, side) }).await;
        cx.update(|cx| {
            let a = cx.default_global::<Anims>();
            a.pending.remove(&url);
            let image = image.map(Arc::new);
            if let Some(img) = &image {
                let n = bytes_of(img);
                a.bytes += n;
                a.lru.push((url.clone(), n));
            }
            a.done.insert(url, image);
            // Outside render, so `drop_image` reaches every window's atlas.
            let mut evicted = Vec::new();
            while a.bytes > BUDGET_BYTES && a.lru.len() > 1 {
                let (u, n) = a.lru.remove(0);
                a.bytes -= n;
                if let Some(Some(img)) = a.done.remove(&u) {
                    evicted.push(img);
                }
            }
            for img in evicted {
                cx.drop_image(img, None);
            }
            pump(cx);
            cx.refresh_windows();
        });
    })
    .detach();
}

fn decode(url: &str, side: u32) -> Option<RenderImage> {
    use image::AnimationDecoder;
    let bytes = net::cdn::get(url).ok()?;
    // Animated WebP (stickers), else GIF (GIF comments without a WebP copy).
    let source = match image::codecs::webp::WebPDecoder::new(std::io::Cursor::new(bytes.clone())) {
        Ok(d) => d.into_frames(),
        Err(_) => image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)).ok()?.into_frames(),
    };
    let mut frames = smallvec::SmallVec::<[image::Frame; 1]>::new();
    for frame in source.take(MAX_FRAMES) {
        let frame = frame.ok()?;
        let delay = frame.delay();
        let mut buf = frame.into_buffer();
        let (w, h) = buf.dimensions();
        let scale = (side as f32 / w.max(h) as f32).min(1.0);
        if scale < 1.0 {
            buf = image::imageops::resize(&buf, ((w as f32 * scale) as u32).max(1), ((h as f32 * scale) as u32).max(1), image::imageops::FilterType::Triangle);
        }
        // GPUI images are BGRA.
        for px in buf.pixels_mut() {
            px.0.swap(0, 2);
        }
        frames.push(image::Frame::from_parts(buf, 0, 0, delay));
    }
    // A single frame isn't an animation: keep the still.
    (frames.len() > 1).then(|| RenderImage::new(frames))
}
