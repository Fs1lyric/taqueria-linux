//! Video and audio playback through GStreamer's `playbin` (download, decode, sound, A/V sync).
//! Video goes to an `appsink`: GStreamer scales each frame to the size Lumen shows it at,
//! converts it to BGRA and hands it over as bytes. Audio-only playback (voice notes, music notes)
//! is the same player with video switched off.

use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;

/// One decoded frame, BGRA, `width * 4` bytes per row.
#[derive(Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    /// Increments per frame, so the UI only rebuilds its image when it changed.
    pub seq: u64,
}

/// GStreamer is set up once per process. `Err` when its libraries or plugins are missing.
pub(crate) fn init() -> Result<(), String> {
    static INIT: OnceLock<Result<(), String>> = OnceLock::new();
    INIT.get_or_init(|| gst::init().map_err(|e| format!("GStreamer: {e}"))).clone()
}

/// Only Instagram's CDN: the URL comes from Instagram data and GStreamer fetches it directly.
pub(crate) fn cdn_host_ok(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split('/').next().unwrap_or("");
    // Voice notes come from cdn.fbsbx.com.
    !host.contains([':', '@']) && (host.ends_with(".cdninstagram.com") || host.ends_with(".fbcdn.net") || host == "cdn.fbsbx.com")
}

/// State shared with the bus-watching thread.
struct Shared {
    looping: bool,
    ended: AtomicBool,
    /// Cleared on drop: the bus thread exits.
    alive: AtomicBool,
}

/// A playing (or paused) video or sound. Dropping it stops playback.
pub struct Player {
    playbin: gst::Element,
    shared: Arc<Shared>,
    /// The newest frame, until the UI takes it.
    frame: Arc<Mutex<Option<Frame>>>,
    /// Sequence number of the newest frame (0 before the first).
    seq: Arc<AtomicU64>,
}

impl Player {
    /// Audio only (voice notes, music previews). Starts playing.
    pub fn audio(url: &str, looping: bool) -> Result<Player, String> {
        if !cdn_host_ok(url) {
            return Err(format!("refusing media from {url:?}"));
        }
        let p = Self::open(url, looping, None)?;
        p.play();
        Ok(p)
    }

    /// Video drawn at `width × height` px (the frame is scaled into it). `on_frame` runs on a
    /// GStreamer streaming thread after each new frame; forward it, don't block.
    pub fn video(url: &str, width: u32, height: u32, looping: bool, on_frame: impl Fn() + Send + Sync + 'static) -> Result<Player, String> {
        if !cdn_host_ok(url) {
            return Err(format!("refusing media from {url:?}"));
        }
        let (width, height) = (width.clamp(16, 1920), height.clamp(16, 1920));
        let p = Self::open(url, looping, Some((width, height, Arc::new(on_frame))))?;
        p.play();
        Ok(p)
    }

    /// A sound compiled into the app (the outgoing call's ringback). Written to the temp folder
    /// once, since the player wants a file or a URL.
    pub fn bundled(name: &str, bytes: &[u8], looping: bool) -> Result<Player, String> {
        let path = std::env::temp_dir().join(format!("taqueria-{name}"));
        if std::fs::metadata(&path).map(|m| m.len()).ok() != Some(bytes.len() as u64) {
            std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        }
        let uri = glib_uri(&path).ok_or("bad temp path")?;
        let p = Self::open(&uri, looping, None)?;
        p.play();
        Ok(p)
    }

    #[allow(clippy::type_complexity)]
    fn open(uri: &str, looping: bool, video: Option<(u32, u32, Arc<dyn Fn() + Send + Sync>)>) -> Result<Player, String> {
        init()?;
        let playbin = gst::ElementFactory::make("playbin").property("uri", uri).build().map_err(|_| "GStreamer's playbin is missing (install gst-plugins-base)".to_owned())?;
        let frame: Arc<Mutex<Option<Frame>>> = Arc::default();
        let seq: Arc<AtomicU64> = Arc::default();
        match video {
            None => {
                // No video branch at all: nothing decoded that nobody sees.
                let sink = gst::ElementFactory::make("fakesink").build().map_err(|e| e.to_string())?;
                playbin.set_property("video-sink", &sink);
            }
            Some((width, height, on_frame)) => {
                let desc = format!("videoconvert ! videoscale add-borders=false ! video/x-raw,format=BGRA,width={width},height={height},pixel-aspect-ratio=1/1 ! appsink name=sink max-buffers=1 drop=true");
                let bin = gst::parse::bin_from_description(&desc, true).map_err(|e| format!("video pipeline: {e}"))?;
                let sink = bin.by_name("sink").and_then(|s| s.downcast::<gst_app::AppSink>().ok()).ok_or("no appsink")?;
                let (frame, seq) = (frame.clone(), seq.clone());
                sink.set_callbacks(
                    gst_app::AppSinkCallbacks::builder()
                        .new_sample(move |sink| {
                            let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                            if let Some(bgra) = sample_bgra(&sample, width, height) {
                                // Store first, then publish the number, so a reader that sees it finds the frame.
                                let next = seq.load(Ordering::Relaxed) + 1;
                                *frame.lock().unwrap() = Some(Frame { width, height, bgra, seq: next });
                                seq.store(next, Ordering::Release);
                                on_frame();
                            }
                            Ok(gst::FlowSuccess::Ok)
                        })
                        .build(),
                );
                playbin.set_property("video-sink", &bin);
            }
        }
        let shared = Arc::new(Shared { looping, ended: AtomicBool::new(false), alive: AtomicBool::new(true) });
        watch_bus(&playbin, shared.clone());
        Ok(Player { playbin, shared, frame, seq })
    }

    /// Take the newest frame (videos only); None until a newer one arrives. Moves the pixels out
    /// instead of copying them.
    pub fn take_frame(&self) -> Option<Frame> {
        self.frame.lock().unwrap().take()
    }

    /// Sequence number of the newest frame (0 before the first), without touching the pixels.
    pub fn frame_seq(&self) -> u64 {
        self.seq.load(Ordering::Acquire)
    }

    pub fn play(&self) {
        if self.shared.ended.swap(false, Ordering::SeqCst) {
            self.seek(0);
        }
        let _ = self.playbin.set_state(gst::State::Playing);
    }

    pub fn pause(&self) {
        let _ = self.playbin.set_state(gst::State::Paused);
    }

    pub fn is_playing(&self) -> bool {
        let (_, current, pending) = self.playbin.state(gst::ClockTime::ZERO);
        // Opening or buffering on the way to Playing counts, like Windows' Opening/Buffering.
        !self.shared.ended.load(Ordering::SeqCst) && (current == gst::State::Playing || pending == gst::State::Playing)
    }

    pub fn set_muted(&self, muted: bool) {
        self.playbin.set_property("mute", muted);
    }

    /// 0.0 – 1.0.
    pub fn set_volume(&self, v: f32) {
        self.playbin.set_property("volume", v.clamp(0., 1.) as f64);
    }

    pub fn is_muted(&self) -> bool {
        self.playbin.property::<bool>("mute")
    }

    /// Jump to `ms` from the start.
    pub fn seek(&self, ms: u64) {
        self.shared.ended.store(false, Ordering::SeqCst);
        let _ = self.playbin.seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT, gst::ClockTime::from_mseconds(ms));
    }

    /// (position, duration) in ms; duration 0 until known.
    pub fn progress(&self) -> (u64, u64) {
        let pos = self.playbin.query_position::<gst::ClockTime>().map_or(0, |t| t.mseconds());
        let dur = self.playbin.query_duration::<gst::ClockTime>().map_or(0, |t| t.mseconds());
        (pos, dur)
    }

    /// Played to the end (non-looping).
    pub fn ended(&self) -> bool {
        self.shared.ended.load(Ordering::SeqCst)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.alive.store(false, Ordering::SeqCst);
        let _ = self.playbin.set_state(gst::State::Null);
    }
}

/// End of stream (loop or mark ended) and errors, on a small thread per player; no GLib main
/// loop needed. Exits soon after the player is dropped.
fn watch_bus(playbin: &gst::Element, shared: Arc<Shared>) {
    let Some(bus) = playbin.bus() else { return };
    let weak = playbin.downgrade();
    let _ = std::thread::Builder::new().name("media-bus".into()).spawn(move || {
        while shared.alive.load(Ordering::SeqCst) {
            let Some(msg) = bus.timed_pop(gst::ClockTime::from_mseconds(200)) else { continue };
            match msg.view() {
                gst::MessageView::Eos(_) => {
                    let Some(p) = weak.upgrade() else { return };
                    if shared.looping {
                        let _ = p.seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT, gst::ClockTime::ZERO);
                    } else {
                        shared.ended.store(true, Ordering::SeqCst);
                        let _ = p.set_state(gst::State::Paused);
                    }
                }
                gst::MessageView::Error(e) => {
                    eprintln!("[media] {}", e.error());
                    shared.ended.store(true, Ordering::SeqCst);
                }
                _ => {}
            }
        }
    });
}

/// The sample's pixels as tightly packed BGRA rows (GStreamer may pad each row).
fn sample_bgra(sample: &gst::Sample, width: u32, height: u32) -> Option<Vec<u8>> {
    let buffer = sample.buffer()?;
    let info = gst_video::VideoInfo::from_caps(sample.caps()?).ok()?;
    let map = buffer.map_readable().ok()?;
    let stride = *info.stride().first()? as usize;
    pack_rows(map.as_slice(), stride, width as usize * 4, height as usize)
}

/// Copy `height` rows of `row` bytes out of a buffer whose rows are `stride` apart.
fn pack_rows(data: &[u8], stride: usize, row: usize, height: usize) -> Option<Vec<u8>> {
    if stride < row || data.len() < stride * (height.max(1) - 1) + row {
        return None;
    }
    if stride == row {
        return Some(data[..row * height].to_vec());
    }
    let mut out = Vec::with_capacity(row * height);
    for y in 0..height {
        out.extend_from_slice(&data[y * stride..y * stride + row]);
    }
    Some(out)
}

/// `file://` URI for a local path, percent-encoding what URIs can't hold.
pub(crate) fn glib_uri(path: &std::path::Path) -> Option<String> {
    let s = path.to_str()?;
    let mut out = String::from("file://");
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_instagram_cdn_urls_play() {
        for bad in ["http://scontent.cdninstagram.com/v.mp4", "https://evil.com/x.mp4", "https://cdninstagram.com.evil.com/x", "file:///c:/x.mp4", "https://a@x.fbcdn.net/v"] {
            assert!(Player::audio(bad, false).is_err(), "{bad}");
        }
        assert!(cdn_host_ok("https://scontent-ams2-1.cdninstagram.com/v.mp4"));
        assert!(cdn_host_ok("https://cdn.fbsbx.com/v/voice.mp4"));
    }

    #[test]
    fn rows_are_unpadded() {
        // 2×2 BGRA frame with 4 bytes of padding per row.
        let data = [1, 1, 1, 1, 2, 2, 2, 2, 0, 0, 0, 0, 3, 3, 3, 3, 4, 4, 4, 4, 0, 0, 0, 0];
        assert_eq!(pack_rows(&data, 12, 8, 2).unwrap(), [1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4]);
        assert_eq!(pack_rows(&data[..16], 12, 8, 2), None);
        assert_eq!(pack_rows(&data, 4, 8, 2), None);
    }

    #[test]
    fn file_uris_are_escaped() {
        assert_eq!(glib_uri(std::path::Path::new("/tmp/a b#.ogg")).unwrap(), "file:///tmp/a%20b%23.ogg");
    }
}
