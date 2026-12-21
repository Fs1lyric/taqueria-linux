//! Image cache: Instagram CDN photos, produced on workers at
//! display size and LRU-evicted under a byte budget. CDN downloads are kept as encoded bytes, in
//! memory and in `~/.local/share/taqueria/cache/images`, so a new display size or an evicted tile is a
//! re-decode, not a re-download, and a restart doesn't fetch the whole feed again.

use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock, RwLock},
    time::{Duration, Instant, SystemTime},
};

use gpui_kit::{App, AppContext as _, Context, Entity, Global, RenderImage};

/// Generated images are rounded up to this many device pixels so tiny resizes reuse entries.
const BUCKET: u32 = 32;
/// Texture/memory budget for generated images (4 bytes per pixel).
const BUDGET_BYTES: usize = 16 * 1024 * 1024;
/// At most this many generations in flight; extra requests wait for the next frame's ask.
const MAX_IN_FLIGHT: usize = 6;
/// Encoded (JPEG/WebP) bytes kept in memory in front of the disk cache (fast to re-read). Part of
/// the 250 MB whole-app budget.
const BLOB_BUDGET_BYTES: usize = 16 * 1024 * 1024;
/// The disk cache is trimmed back to 3/4 of this, oldest use first, when the app starts.
const DISK_BUDGET_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ImageKey {
    pub seed: u64,
    pub w: u32,
    pub h: u32,
}

impl ImageKey {
    /// Key for an image displayed at `w × h` logical px on a display with `scale` factor.
    pub fn new(seed: u64, w: f32, h: f32, scale: f32) -> Self {
        let q = |v: f32| (((v * scale).ceil() as u32).div_ceil(BUCKET) * BUCKET).max(BUCKET);
        Self { seed, w: q(w), h: q(h) }
    }
}

struct Entry {
    image: Arc<RenderImage>,
    last_used: u64,
    /// When it was last drawn: a memory trim keeps what's on screen.
    seen: Instant,
}

/// Drawn this recently counts as on screen for `trim`.
const ON_SCREEN: Duration = Duration::from_secs(3);
/// Drawn this recently is never evicted to make room (a few frames).
const DRAWN: Duration = Duration::from_millis(250);

pub struct ImageCache {
    entries: HashMap<ImageKey, Entry>,
    pending: HashMap<ImageKey, ()>,
    bytes: usize,
    clock: u64,
}

#[derive(Clone)]
pub struct Images(pub Entity<ImageCache>);
impl Global for Images {}

pub fn init(cx: &mut App) {
    let cache = cx.new(|_| ImageCache { entries: HashMap::new(), pending: HashMap::new(), bytes: 0, clock: 0 });
    cx.set_global(Images(cache));
    std::thread::Builder::new().name("image-cache-trim".into()).spawn(trim_disk).ok();
}

/// Remote images are addressed by a seed like procedural ones; this maps seeds to their URL.
fn urls() -> &'static RwLock<HashMap<u64, String>> {
    static URLS: OnceLock<RwLock<HashMap<u64, String>>> = OnceLock::new();
    URLS.get_or_init(Default::default)
}

/// Renditions of one remote image as `(width, height, url)`, smallest first, original last.
type Sizes = Vec<(u32, u32, String)>;

/// [`Sizes`] for seeds made by [`image_seed`].
fn variants() -> &'static RwLock<HashMap<u64, Sizes>> {
    static VARIANTS: OnceLock<RwLock<HashMap<u64, Sizes>>> = OnceLock::new();
    VARIANTS.get_or_init(Default::default)
}

/// Stable identity of a CDN file. Links re-sign (oh=, oe=, _nc_*) on every fetch: key on the path and
/// the size (`stp`) so a refresh keeps the same image instead of downloading it again.
fn blob_key(url: &str) -> u64 {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let stp = query.split('&').find(|kv| kv.starts_with("stp=")).unwrap_or("");
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (path, stp).hash(&mut h);
    h.finish()
}

/// Seed for a remote image. The top bit is set so it can never collide with a procedural seed.
pub fn url_seed(url: &str) -> u64 {
    let seed = blob_key(url) | 1 << 63;
    // The newest signature, for the next download.
    urls().write().unwrap().insert(seed, url.to_owned());
    seed
}

/// Seed for an API image that also lists smaller sizes: each display size downloads the smallest
/// rendition that still covers it (a 300 px grid tile no longer pulls the 1080 px original).
pub fn image_seed(img: &net::api::Image) -> u64 {
    let seed = url_seed(&img.url);
    if !img.smaller.is_empty() {
        let mut all = img.smaller.clone();
        all.push((img.width, img.height, img.url.clone()));
        variants().write().unwrap().insert(seed, all);
    }
    seed
}

/// The smallest rendition at least `w × h` device px, else the original.
fn pick(sizes: &[(u32, u32, String)], w: u32, h: u32) -> Option<&str> {
    sizes.iter().find(|(cw, ch, _)| *cw >= w && *ch >= h).or(sizes.last()).map(|(_, _, u)| u.as_str())
}

/// URL to download for a remote seed shown at `w × h`, or None for a procedural seed.
fn source(seed: u64, w: u32, h: u32) -> Option<String> {
    if let Some(url) = variants().read().unwrap().get(&seed).and_then(|v| pick(v, w, h)) {
        return Some(url.to_owned());
    }
    urls().read().unwrap().get(&seed).cloned()
}

/// The original (largest) file of a remote seed; None for a procedural one.
pub fn original(seed: u64) -> Option<String> {
    source(seed, u32::MAX, u32::MAX)
}

/// A profile picture as a small PNG file (Windows notifications want a file to show it). Made
/// once per picture in the temp folder; blocking (a download on a miss): call off the UI thread.
pub fn avatar_file(seed: u64) -> Option<PathBuf> {
    let url = source(seed, 96, 96)?;
    let path = std::env::temp_dir().join("taqueria-avatars").join(format!("{:016x}.png", blob_key(&url)));
    if path.exists() {
        return Some(path);
    }
    let img = image::load_from_memory(&fetch(&url)?).ok()?.thumbnail(96, 96);
    std::fs::create_dir_all(path.parent()?).ok()?;
    img.save_with_format(&path, image::ImageFormat::Png).ok()?;
    Some(path)
}

/// In-memory LRU of encoded image bytes, keyed by [`blob_key`].
#[derive(Default)]
struct Blobs {
    map: HashMap<u64, (Arc<[u8]>, u64)>,
    bytes: usize,
    clock: u64,
    budget: usize,
}

impl Blobs {
    fn get(&mut self, key: u64) -> Option<Arc<[u8]>> {
        self.clock += 1;
        let e = self.map.get_mut(&key)?;
        e.1 = self.clock;
        Some(e.0.clone())
    }

    fn insert(&mut self, key: u64, bytes: Arc<[u8]>) {
        self.clock += 1;
        self.bytes += bytes.len();
        if let Some((old, _)) = self.map.insert(key, (bytes, self.clock)) {
            self.bytes -= old.len();
        }
        while self.bytes > self.budget {
            let Some((&k, _)) = self.map.iter().min_by_key(|(_, e)| e.1) else { break };
            let (b, _) = self.map.remove(&k).expect("key from iter");
            self.bytes -= b.len();
        }
    }

    fn remove(&mut self, key: u64) {
        if let Some((b, _)) = self.map.remove(&key) {
            self.bytes -= b.len();
        }
    }
}

fn blobs() -> &'static Mutex<Blobs> {
    static BLOBS: OnceLock<Mutex<Blobs>> = OnceLock::new();
    BLOBS.get_or_init(|| Mutex::new(Blobs { budget: BLOB_BUDGET_BYTES, ..Default::default() }))
}

static DISK_DIR: Mutex<Option<Option<PathBuf>>> = Mutex::new(None);

/// `<cache>\images` (see `settings::cache_dir`), created on first use; None if it can't be created.
fn disk_dir() -> Option<PathBuf> {
    DISK_DIR
        .lock()
        .unwrap()
        .get_or_insert_with(|| {
            let dir = crate::settings::cache_dir().join("images");
            std::fs::create_dir_all(&dir).ok().map(|_| dir)
        })
        .clone()
}

/// The cache moved: look it up again on the next read or write.
pub fn reset_disk_dir() {
    *DISK_DIR.lock().unwrap() = None;
}

/// Encoded bytes of a CDN image: memory, then disk, then the network (which fills both).
pub fn fetch(url: &str) -> Option<Arc<[u8]>> {
    let key = blob_key(url);
    if let Some(b) = blobs().lock().unwrap().get(key) {
        return Some(b);
    }
    let path = disk_dir().map(|d| d.join(format!("{key:016x}")));
    let on_disk = path.as_ref().and_then(|p| std::fs::read(p).ok()).filter(|b| !b.is_empty());
    let bytes: Arc<[u8]> = match on_disk {
        Some(b) => {
            // Mark it recently used so the startup trim keeps it.
            if let Some(f) = path.as_ref().and_then(|p| std::fs::File::options().write(true).open(p).ok()) {
                let _ = f.set_modified(SystemTime::now());
            }
            b.into()
        }
        None => {
            let b: Arc<[u8]> = net::cdn::get(url).ok()?.into();
            // Write then rename, so a crash never leaves a half file under the real name.
            if let Some(p) = &path {
                let part = p.with_extension("part");
                if std::fs::write(&part, &b).is_ok() && std::fs::rename(&part, p).is_err() {
                    let _ = std::fs::remove_file(&part);
                }
            }
            b
        }
    };
    blobs().lock().unwrap().insert(key, bytes.clone());
    Some(bytes)
}

/// Drop a cached file that didn't decode, so the next ask downloads it again.
fn forget(url: &str) {
    let key = blob_key(url);
    blobs().lock().unwrap().remove(key);
    if let Some(d) = disk_dir() {
        let _ = std::fs::remove_file(d.join(format!("{key:016x}")));
    }
}

/// Keep the disk cache under its budget: delete leftover partial files, then the least recently
/// used files until it is back to 3/4 of the budget.
fn trim_disk() {
    let Some(dir) = disk_dir() else { return };
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    let mut total = 0u64;
    for e in rd.flatten() {
        let path = e.path();
        if path.extension().is_some_and(|x| x == "part") {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        let Ok(m) = e.metadata() else { continue };
        if m.is_file() {
            total += m.len();
            files.push((m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len(), path));
        }
    }
    if total <= DISK_BUDGET_BYTES {
        return;
    }
    files.sort_by_key(|(t, _, _)| *t);
    for (_, len, path) in files {
        if total <= DISK_BUDGET_BYTES / 4 * 3 {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
}

/// Decode and cover-crop a CDN photo to exactly `w × h`; neutral grey on failure.
fn remote(url: &str, w: u32, h: u32) -> Vec<u8> {
    let decoded = fetch(url).and_then(|bytes| {
        let img = image::load_from_memory(&bytes).ok();
        if img.is_none() {
            forget(url);
        }
        img
    });
    match decoded {
        Some(img) => fit(img, w, h).into_raw(),
        None => [38u8, 38, 38, 255].repeat((w * h) as usize),
    }
}

/// Fill `w × h`. Cover-cropped, like Instagram's grids and tiles; only in a story-shaped frame (taller
/// than 1.6:1) is a clearly different shape (a square photo) shown whole over a dimmed, blurred copy.
fn fit(img: image::DynamicImage, w: u32, h: u32) -> image::RgbaImage {
    use image::imageops::{FilterType, overlay};
    let (iw, ih) = (img.width().max(1) as f32, img.height().max(1) as f32);
    let off = (iw / ih) / (w as f32 / h as f32);
    if (0.85..=1.0 / 0.85).contains(&off) || (h as f32) < 1.6 * w as f32 {
        return img.resize_to_fill(w, h, FilterType::Triangle).into_rgba8();
    }
    // Cheap blur: shrink to a few dozen pixels, then scale back up.
    let mut bg = img.resize_to_fill((w / 24).max(2), (h / 24).max(2), FilterType::Triangle).resize_exact(w, h, FilterType::Triangle).into_rgba8();
    for px in bg.pixels_mut() {
        for c in &mut px.0[..3] {
            *c = (*c as f32 * 0.55) as u8;
        }
    }
    let fg = img.resize(w, h, FilterType::Triangle).into_rgba8();
    overlay(&mut bg, &fg, ((w - fg.width()) / 2) as i64, ((h - fg.height()) / 2) as i64);
    bg
}

#[cfg(test)]
mod tests {
    use super::{Blobs, fit, pick};
    use std::sync::Arc;

    #[test]
    fn picks_the_smallest_size_that_covers() {
        let sizes = [(320, 400, "s".to_owned()), (640, 800, "m".to_owned()), (1080, 1350, "l".to_owned())];
        assert_eq!(pick(&sizes, 288, 352), Some("s"));
        assert_eq!(pick(&sizes, 352, 416), Some("m"));
        assert_eq!(pick(&sizes, 640, 800), Some("m"));
        // Bigger than every rendition: the original.
        assert_eq!(pick(&sizes, 1440, 1800), Some("l"));
        assert_eq!(pick(&[], 10, 10), None);
    }

    #[test]
    fn blob_lru_stays_under_budget() {
        let mut b = Blobs { budget: 10, ..Default::default() };
        b.insert(1, Arc::from(vec![0u8; 4]));
        b.insert(2, Arc::from(vec![0u8; 4]));
        assert!(b.get(1).is_some(), "touch 1 so 2 is the oldest");
        b.insert(3, Arc::from(vec![0u8; 4]));
        assert!(b.get(2).is_none() && b.get(1).is_some() && b.get(3).is_some());
        assert_eq!(b.bytes, 8);
        b.insert(3, Arc::from(vec![0u8; 2]));
        assert_eq!(b.bytes, 6, "replacing an entry counts only the new bytes");
        b.remove(1);
        assert_eq!(b.bytes, 2);
    }

    #[test]
    fn square_in_story_is_contained_not_cropped() {
        // A white square with a black 1 px border: a cover crop would cut the left/right borders off.
        let mut sq = image::RgbaImage::from_pixel(100, 100, image::Rgba([255, 255, 255, 255]));
        for i in 0..100 {
            for (x, y) in [(0, i), (99, i), (i, 0), (i, 99)] {
                sq.put_pixel(x, y, image::Rgba([0, 0, 0, 255]));
            }
        }
        let out = fit(image::DynamicImage::ImageRgba8(sq.clone()), 90, 160);
        assert_eq!((out.width(), out.height()), (90, 160));
        // Whole square scaled to 90×90, centred vertically: rows 35..125, full width visible.
        assert_eq!(out.get_pixel(45, 80).0, [255, 255, 255, 255], "centre is the photo");
        assert!(out.get_pixel(45, 10).0[0] < 200, "top band is the dimmed background, not the photo");
        // A close ratio (4:5 into 3:4) still cover-crops edge to edge.
        let close = fit(image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(80, 100, image::Rgba([255, 255, 255, 255]))), 75, 100);
        assert_eq!(close.get_pixel(37, 2).0, [255, 255, 255, 255]);
    }
}

/// Free every decoded image (and its GPU tile) and the in-memory encoded bytes; what's on screen is
/// redecoded from the disk cache on the next frame. Call outside render (the memory watchdog does).
pub fn trim(cx: &mut App) {
    let cache = cx.global::<Images>().0.clone();
    cache.update(cx, |c, cx| {
        // Only what's off screen: dropping visible images blanked them and they faded back in.
        let cold: Vec<ImageKey> = c.entries.iter().filter(|(_, e)| e.seen.elapsed() > ON_SCREEN).map(|(k, _)| *k).collect();
        for k in cold {
            if let Some(e) = c.entries.remove(&k) {
                c.bytes = c.bytes.saturating_sub((k.w * k.h * 4) as usize);
                cx.drop_image(e.image, None);
            }
        }
    });
    let mut b = blobs().lock().unwrap();
    b.map = HashMap::new();
    b.bytes = 0;
}

/// Returns the image if ready, otherwise schedules generation on a worker (never decodes on the UI thread).
pub fn get(key: ImageKey, cx: &mut App) -> Option<Arc<RenderImage>> {
    let cache = cx.global::<Images>().0.clone();
    cache.update(cx, |c, cx| c.get(key, cx))
}

impl ImageCache {
    fn get(&mut self, key: ImageKey, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        self.clock += 1;
        if let Some(e) = self.entries.get_mut(&key) {
            e.last_used = self.clock;
            e.seen = Instant::now();
            return Some(e.image.clone());
        }
        // Same picture at another size (a resize, zoom, or a list re-measuring): show that while
        // this size decodes, instead of a blank that fades back in.
        let stand_in = self.entries.iter().find(|(k, _)| k.seed == key.seed).map(|(_, e)| e.image.clone());
        if self.pending.contains_key(&key) || self.pending.len() >= MAX_IN_FLIGHT {
            return stand_in;
        }
        self.pending.insert(key, ());
        let url = source(key.seed, key.w, key.h);
        let job = cx.background_executor().spawn(async move {
            let rgba = match url {
                Some(url) => remote(&url, key.w, key.h),
                None => crate::demo::sample(key.seed, key.w, key.h).map(|img| fit(img, key.w, key.h).into_raw()).unwrap_or_else(|| [38u8, 38, 38, 255].repeat((key.w * key.h) as usize)),
            };
            let buf = ui::assets::RgbaImage::from_raw(key.w, key.h, rgba).expect("buffer size matches");
            ui::assets::rgba_to_render_image(buf)
        });
        cx.spawn(async move |this, cx| {
            let image = job.await;
            this.update(cx, |c, cx| {
                c.pending.remove(&key);
                c.bytes += (key.w * key.h * 4) as usize;
                c.entries.insert(key, Entry { image, last_used: c.clock, seen: Instant::now() });
                c.evict(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        stand_in
    }

    fn evict(&mut self, cx: &mut Context<Self>) {
        while self.bytes > BUDGET_BYTES {
            // Never what was just drawn: evicting the visible picture (the story viewer asks for it
            // before the frames it preloads, so it was the least recent) blanked it, it decoded again,
            // pushed a preload out, and so on: flicker. Over budget for a moment beats that.
            let Some((&key, _)) = self.entries.iter().filter(|(_, e)| e.seen.elapsed() > DRAWN).min_by_key(|(_, e)| e.last_used) else { break };
            let e = self.entries.remove(&key).expect("key from iter");
            self.bytes -= (key.w * key.h * 4) as usize;
            // Frees the GPU atlas tile too.
            cx.drop_image(e.image, None);
        }
    }
}
