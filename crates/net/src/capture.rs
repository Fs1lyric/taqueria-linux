//! Media helpers for sending: a still frame from a video (GIF/sticker previews) and voice-note
//! recording (microphone → WAV → waveform + M4A for upload), both through GStreamer. All calls
//! block; run them off the UI thread.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;

use crate::media::Frame;

fn temp_dir() -> PathBuf {
    let d = std::env::temp_dir().join("taqueria");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Run `pipeline` until end of stream or error (or `limit`), then tear it down.
fn run_to_end(pipeline: &gst::Element, limit: Duration) -> Result<(), String> {
    pipeline.set_state(gst::State::Playing).map_err(|e| format!("start: {e}"))?;
    let bus = pipeline.bus().ok_or("no bus")?;
    let result = match bus.timed_pop_filtered(gst::ClockTime::from_mseconds(limit.as_millis() as u64), &[gst::MessageType::Eos, gst::MessageType::Error]) {
        Some(m) => match m.view() {
            gst::MessageView::Error(e) => Err(e.error().to_string()),
            _ => Ok(()),
        },
        None => Err("timed out".into()),
    };
    let _ = pipeline.set_state(gst::State::Null);
    result
}

/// First frame of an Instagram-CDN video, scaled to fit `max` px on its long side, as BGRA.
pub fn thumbnail(url: &str, max: u32) -> Result<Frame, String> {
    crate::media::init()?;
    let bytes = crate::cdn::get(url)?;
    // Unique per URL so parallel calls don't share a file.
    let name = format!("thumb-{:x}.mp4", {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        url.hash(&mut h);
        h.finish()
    });
    let path = temp_dir().join(name);
    std::fs::write(&path, &bytes).map_err(|x| x.to_string())?;
    let result = first_frame(&path).map(|(w, h, px)| {
        let scale = (max as f32 / w.max(h) as f32).min(1.);
        let (tw, th) = (((w as f32 * scale) as u32).max(1), ((h as f32 * scale) as u32).max(1));
        Frame { width: tw, height: th, bgra: downscale(&px, w, h, tw, th), seq: 1 }
    });
    let _ = std::fs::remove_file(&path);
    result
}

/// The first decoded frame of a local video file: (width, height, BGRA).
fn first_frame(path: &std::path::Path) -> Result<(u32, u32, Vec<u8>), String> {
    let uri = crate::media::glib_uri(path).ok_or("bad path")?;
    let desc = format!("uridecodebin uri=\"{uri}\" ! videoconvert ! video/x-raw,format=BGRA ! appsink name=sink max-buffers=1");
    let pipeline = gst::parse::launch(&desc).map_err(|e| e.to_string())?;
    let bin = pipeline.clone().downcast::<gst::Bin>().map_err(|_| "not a bin")?;
    let sink = bin.by_name("sink").and_then(|s| s.downcast::<gst_app::AppSink>().ok()).ok_or("no appsink")?;
    pipeline.set_state(gst::State::Paused).map_err(|e| format!("open: {e}"))?;
    let sample = sink.try_pull_preroll(gst::ClockTime::from_seconds(10));
    let _ = pipeline.set_state(gst::State::Null);
    let sample = sample.ok_or("no video frame")?;
    let info = gstreamer_video::VideoInfo::from_caps(sample.caps().ok_or("no caps")?).map_err(|e| e.to_string())?;
    let (w, h) = (info.width(), info.height());
    let map = sample.buffer().ok_or("no buffer")?.map_readable().map_err(|e| e.to_string())?;
    let stride = *info.stride().first().ok_or("no stride")? as usize;
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h as usize {
        px.extend_from_slice(map.as_slice().get(y * stride..y * stride + w as usize * 4).ok_or("short frame")?);
    }
    Ok((w, h, px))
}

/// Box-filter `src` (sw×sh BGRA) down to tw×th. Thumbnails only shrink.
fn downscale(src: &[u8], sw: u32, sh: u32, tw: u32, th: u32) -> Vec<u8> {
    if (sw, sh) == (tw, th) {
        return src.to_vec();
    }
    let mut out = Vec::with_capacity((tw * th * 4) as usize);
    for ty in 0..th {
        let (y0, y1) = (ty * sh / th, ((ty + 1) * sh / th).max(ty * sh / th + 1));
        for tx in 0..tw {
            let (x0, x1) = (tx * sw / tw, ((tx + 1) * sw / tw).max(tx * sw / tw + 1));
            let mut sum = [0u32; 4];
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = ((y * sw + x) * 4) as usize;
                    for c in 0..4 {
                        sum[c] += src[i + c] as u32;
                    }
                }
            }
            let n = (y1 - y0) * (x1 - x0);
            out.extend(sum.iter().map(|s| (s / n) as u8));
        }
    }
    out
}

/// A voice note being recorded.
pub struct Recorder {
    pipeline: gst::Element,
    wav: PathBuf,
    started: Instant,
}

/// A finished voice note, ready to upload.
pub struct VoiceClip {
    pub m4a: Vec<u8>,
    /// Loudness 0..1, `WAVE_RATE` values per second (Instagram's waveform).
    pub amplitudes: Vec<f32>,
    pub duration_ms: u64,
}

pub const WAVE_RATE: f32 = 10.0;

/// AAC encoders in order of preference; gst-libav's `avenc_aac` is the one most systems have.
const AAC_ENCODERS: [&str; 4] = ["fdkaacenc", "avenc_aac", "voaacenc", "faac"];

impl Recorder {
    /// Start recording from the default microphone (PipeWire / PulseAudio via `autoaudiosrc`).
    pub fn start() -> Result<Recorder, String> {
        crate::media::init()?;
        let wav = temp_dir().join("voice.wav");
        let loc = wav.to_str().ok_or("bad temp path")?.replace('"', "");
        let desc = format!("autoaudiosrc ! audioconvert ! audioresample ! audio/x-raw,format=S16LE,channels=1,rate=44100 ! wavenc ! filesink location=\"{loc}\"");
        let pipeline = gst::parse::launch(&desc).map_err(|e| format!("microphone: {e}"))?;
        pipeline.set_state(gst::State::Playing).map_err(|_| "couldn't open the microphone".to_owned())?;
        Ok(Recorder { pipeline, wav, started: Instant::now() })
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Stop, then build the waveform and the M4A file.
    pub fn finish(self) -> Result<VoiceClip, String> {
        // EOS lets wavenc write its header sizes before the file closes.
        self.pipeline.send_event(gst::event::Eos::new());
        let bus = self.pipeline.bus().ok_or("no bus")?;
        let _ = bus.timed_pop_filtered(gst::ClockTime::from_seconds(5), &[gst::MessageType::Eos, gst::MessageType::Error]);
        let _ = self.pipeline.set_state(gst::State::Null);
        let wav = std::fs::read(&self.wav).map_err(|x| x.to_string())?;
        let (amplitudes, duration_ms) = waveform(&wav).ok_or("couldn't read the recording")?;
        let m4a_path = self.wav.with_extension("m4a");
        let enc = AAC_ENCODERS.iter().find(|e| gst::ElementFactory::find(e).is_some()).ok_or("no AAC encoder (install gst-libav)")?;
        let (src, dst) = (self.wav.to_str().ok_or("bad path")?.replace('"', ""), m4a_path.to_str().ok_or("bad path")?.replace('"', ""));
        let desc = format!("filesrc location=\"{src}\" ! wavparse ! audioconvert ! audioresample ! {enc} ! mp4mux ! filesink location=\"{dst}\"");
        let pipeline = gst::parse::launch(&desc).map_err(|e| e.to_string())?;
        run_to_end(&pipeline, Duration::from_secs(60)).map_err(|e| format!("can't convert the recording: {e}"))?;
        let m4a = std::fs::read(&m4a_path).map_err(|x| x.to_string())?;
        let _ = std::fs::remove_file(&self.wav);
        let _ = std::fs::remove_file(&m4a_path);
        Ok(VoiceClip { m4a, amplitudes, duration_ms })
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

/// From a 16-bit PCM WAV: RMS loudness per 1/`WAVE_RATE` s, normalized so the loudest is 1, and
/// the duration.
pub fn waveform(wav: &[u8]) -> Option<(Vec<f32>, u64)> {
    let mut i = 12;
    let (mut channels, mut rate, mut bits, mut data) = (1u16, 0u32, 16u16, None);
    while i + 8 <= wav.len() {
        let id = &wav[i..i + 4];
        let len = u32::from_le_bytes(wav[i + 4..i + 8].try_into().ok()?) as usize;
        let body = &wav[i + 8..(i + 8 + len).min(wav.len())];
        match id {
            b"fmt " if body.len() >= 16 => {
                channels = u16::from_le_bytes([body[2], body[3]]).max(1);
                rate = u32::from_le_bytes(body[4..8].try_into().ok()?);
                bits = u16::from_le_bytes([body[14], body[15]]);
            }
            b"data" => data = Some(body),
            _ => {}
        }
        i += 8 + len + (len & 1);
    }
    let data = data?;
    if bits != 16 || rate == 0 {
        return None;
    }
    let frame = 2 * channels as usize;
    let frames = data.len() / frame;
    let per = ((rate as f32 / WAVE_RATE) as usize).max(1);
    let mut amps: Vec<f32> = data
        .chunks(per * frame)
        .map(|c| {
            let n = c.len() / 2;
            let sum: f64 = c.chunks_exact(2).map(|s| (i16::from_le_bytes([s[0], s[1]]) as f64 / 32768.).powi(2)).sum();
            (sum / n.max(1) as f64).sqrt() as f32
        })
        .collect();
    let peak = amps.iter().cloned().fold(0f32, f32::max);
    if peak > 0. {
        amps.iter_mut().for_each(|a| *a = (*a / peak).clamp(0., 1.));
    }
    Some((amps, frames as u64 * 1000 / rate as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(samples: &[i16], rate: u32) -> Vec<u8> {
        let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut v = b"RIFF\0\0\0\0WAVE".to_vec();
        v.extend(b"fmt ");
        v.extend(16u32.to_le_bytes());
        v.extend(1u16.to_le_bytes()); // PCM
        v.extend(1u16.to_le_bytes()); // mono
        v.extend(rate.to_le_bytes());
        v.extend((rate * 2).to_le_bytes());
        v.extend(2u16.to_le_bytes());
        v.extend(16u16.to_le_bytes());
        v.extend(b"data");
        v.extend((data.len() as u32).to_le_bytes());
        v.extend(data);
        v
    }

    #[test]
    fn downscale_averages_blocks() {
        // 2×1 → 1×1: the two pixels average.
        assert_eq!(downscale(&[0, 0, 0, 255, 200, 100, 50, 255], 2, 1, 1, 1), vec![100, 50, 25, 255]);
        let same = [1, 2, 3, 4];
        assert_eq!(downscale(&same, 1, 1, 1, 1), same.to_vec());
    }

    #[test]
    fn waveform_buckets_and_duration() {
        // 1 s at 1000 Hz: first half silent, second half loud → 10 buckets, last ones at 1.
        let mut s = vec![0i16; 500];
        s.extend(std::iter::repeat_n(16000i16, 500));
        let (a, ms) = waveform(&wav(&s, 1000)).unwrap();
        assert_eq!((a.len(), ms), (10, 1000));
        assert_eq!((a[0], a[9]), (0.0, 1.0));
    }
}
