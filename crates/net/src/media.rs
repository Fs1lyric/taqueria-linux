//! Video and audio playback through Windows' own `MediaPlayer` (download, decode, sound, A/V sync).
//! Video runs in frame-server mode: each new frame is scaled by Windows into a small Direct3D
//! texture of the size Lumen shows it at, read back to memory, and handed out as BGRA bytes.
//! Audio-only playback (voice notes, music notes) is the same player without frames.

use std::sync::{Arc, Mutex, OnceLock};

use windows::{
    Foundation::{TimeSpan, TypedEventHandler, Uri},
    Graphics::DirectX::Direct3D11::IDirect3DSurface,
    Media::{
        Core::MediaSource,
        Playback::{MediaPlaybackState, MediaPlayer},
    },
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::{
                D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
                D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device,
                ID3D11DeviceContext, ID3D11Texture2D,
            },
            Dxgi::{Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC}, IDXGISurface},
        },
        System::{Com::CoIncrementMTAUsage, WinRT::Direct3D11::CreateDirect3D11SurfaceFromDXGISurface},
    },
};
use windows_core::{HSTRING, IInspectable, Interface};

/// One decoded frame, BGRA, `width * 4` bytes per row.
#[derive(Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    /// Increments per frame, so the UI only rebuilds its image when it changed.
    pub seq: u64,
}

struct Gpu {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
}

// SAFETY: D3D11 devices are free-threaded; the immediate context is only used under the Mutex.
unsafe impl Send for Gpu {}

fn gpu() -> Option<&'static Mutex<Gpu>> {
    static GPU: OnceLock<Option<Mutex<Gpu>>> = OnceLock::new();
    GPU.get_or_init(|| unsafe {
        let (mut device, mut ctx) = (None, None);
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut ctx))
            .map_err(|e| eprintln!("[media] no Direct3D device: {e}"))
            .ok()?;
        Some(Mutex::new(Gpu { device: device?, ctx: ctx? }))
    })
    .as_ref()
}

pub(crate) fn mta() {
    static ONCE: OnceLock<()> = OnceLock::new();
    // WinRT objects need COM; the MTA usage cookie keeps it up for every thread (never released).
    ONCE.get_or_init(|| unsafe {
        let _ = CoIncrementMTAUsage();
    });
}

/// A playing (or paused) video or sound. Dropping it stops playback.
pub struct Player {
    player: MediaPlayer,
    /// The newest frame, until the UI takes it.
    frame: Arc<Mutex<Option<Frame>>>,
    /// Sequence number of the newest frame (0 before the first).
    seq: Arc<std::sync::atomic::AtomicU64>,
}

impl Player {
    /// Audio only (voice notes, music previews). Starts playing.
    pub fn audio(url: &str, looping: bool) -> Result<Player, String> {
        let p = Self::open(url, looping)?;
        p.player.Play().map_err(|e| e.to_string())?;
        Ok(p)
    }

    /// Video drawn at `width × height` px (the frame is scaled into it). `on_frame` runs on a
    /// Windows worker thread after each new frame; forward it, don't block.
    pub fn video(url: &str, width: u32, height: u32, looping: bool, on_frame: impl Fn() + Send + Sync + 'static) -> Result<Player, String> {
        let gpu = gpu().ok_or("no Direct3D device")?;
        let p = Self::open(url, looping)?;
        p.player.SetIsVideoFrameServerEnabled(true).map_err(|e| e.to_string())?;
        let (width, height) = (width.clamp(16, 1920), height.clamp(16, 1920));
        let tex = unsafe { textures(gpu, width, height)? };
        let frame = p.frame.clone();
        let seq = p.seq.clone();
        let state = Mutex::new(());
        p.player
            .VideoFrameAvailable(&TypedEventHandler::<MediaPlayer, IInspectable>::new(move |sender, _| {
                // Whole-struct capture (not per field): `Textures` is what's marked thread-safe.
                let tex = &tex;
                let _serial = state.lock().unwrap();
                let Some(player) = sender.as_ref() else { return Ok(()) };
                player.CopyFrameToVideoSurface(&tex.surface)?;
                let g = gpu.lock().unwrap();
                unsafe {
                    g.ctx.CopyResource(&tex.staging, &tex.target);
                    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                    g.ctx.Map(&tex.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
                    let row = (width * 4) as usize;
                    let len = row * height as usize;
                    let base = mapped.pData as *const u8;
                    let bgra = if mapped.RowPitch as usize == row {
                        // Tightly packed: one copy of the whole frame.
                        std::slice::from_raw_parts(base, len).to_vec()
                    } else {
                        let mut bgra = Vec::with_capacity(len);
                        for y in 0..height as usize {
                            bgra.extend_from_slice(std::slice::from_raw_parts(base.add(y * mapped.RowPitch as usize), row));
                        }
                        bgra
                    };
                    g.ctx.Unmap(&tex.staging, 0);
                    // Store first, then publish the number, so a reader that sees it finds the frame.
                    let next = seq.load(std::sync::atomic::Ordering::Relaxed) + 1;
                    *frame.lock().unwrap() = Some(Frame { width, height, bgra, seq: next });
                    seq.store(next, std::sync::atomic::Ordering::Release);
                }
                drop(g);
                on_frame();
                Ok(())
            }))
            .map_err(|e| e.to_string())?;
        p.player.Play().map_err(|e| e.to_string())?;
        Ok(p)
    }

    /// A sound compiled into the app (the outgoing call's ringback). Written to the temp folder
    /// once, since Windows' player wants a file or a URL.
    pub fn bundled(name: &str, bytes: &[u8], looping: bool) -> Result<Player, String> {
        let path = std::env::temp_dir().join(format!("taqueria-{name}"));
        if std::fs::metadata(&path).map(|m| m.len()).ok() != Some(bytes.len() as u64) {
            std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        }
        mta();
        let player = MediaPlayer::new().map_err(|e| e.to_string())?;
        let url = format!("file:///{}", path.to_string_lossy().replace('\\', "/").replace(' ', "%20"));
        let uri = Uri::CreateUri(&HSTRING::from(url)).map_err(|e| e.to_string())?;
        player.SetSource(&MediaSource::CreateFromUri(&uri).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        player.SetIsLoopingEnabled(looping).map_err(|e| e.to_string())?;
        player.Play().map_err(|e| e.to_string())?;
        Ok(Player { player, frame: Arc::default(), seq: Arc::default() })
    }

    fn open(url: &str, looping: bool) -> Result<Player, String> {
        // Only Instagram's CDN: the URL comes from Instagram data, Windows fetches it directly.
        let host = url.strip_prefix("https://").and_then(|r| r.split('/').next()).unwrap_or("");
        // Voice notes come from cdn.fbsbx.com.
        if !(host.ends_with(".cdninstagram.com") || host.ends_with(".fbcdn.net") || host == "cdn.fbsbx.com") {
            return Err(format!("refusing media from {host:?}"));
        }
        mta();
        let player = MediaPlayer::new().map_err(|e| e.to_string())?;
        let uri = Uri::CreateUri(&HSTRING::from(url)).map_err(|e| e.to_string())?;
        player.SetSource(&MediaSource::CreateFromUri(&uri).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        player.SetIsLoopingEnabled(looping).map_err(|e| e.to_string())?;
        Ok(Player { player, frame: Arc::default(), seq: Arc::default() })
    }

    /// Take the newest frame (videos only); None until a newer one arrives. Moves the pixels out
    /// instead of copying them.
    pub fn take_frame(&self) -> Option<Frame> {
        self.frame.lock().unwrap().take()
    }

    /// Sequence number of the newest frame (0 before the first), without touching the pixels.
    pub fn frame_seq(&self) -> u64 {
        self.seq.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn play(&self) {
        let _ = self.player.Play();
    }

    pub fn pause(&self) {
        let _ = self.player.Pause();
    }

    pub fn is_playing(&self) -> bool {
        self.player.PlaybackSession().and_then(|s| s.PlaybackState()).is_ok_and(|s| s == MediaPlaybackState::Playing || s == MediaPlaybackState::Opening || s == MediaPlaybackState::Buffering)
    }

    pub fn set_muted(&self, muted: bool) {
        let _ = self.player.SetIsMuted(muted);
    }

    /// 0.0 – 1.0.
    pub fn set_volume(&self, v: f32) {
        let _ = self.player.SetVolume(v.clamp(0., 1.) as f64);
    }

    pub fn is_muted(&self) -> bool {
        self.player.IsMuted().unwrap_or(false)
    }

    /// Jump to `ms` from the start.
    pub fn seek(&self, ms: u64) {
        if let Ok(s) = self.player.PlaybackSession() {
            let _ = s.SetPosition(TimeSpan { Duration: ms as i64 * 10_000 });
        }
    }

    /// (position, duration) in ms; duration 0 until known.
    pub fn progress(&self) -> (u64, u64) {
        let ms = |t: TimeSpan| (t.Duration.max(0) / 10_000) as u64;
        let Ok(s) = self.player.PlaybackSession() else { return (0, 0) };
        (s.Position().map(ms).unwrap_or(0), s.NaturalDuration().map(ms).unwrap_or(0))
    }

    /// Played to the end (non-looping).
    pub fn ended(&self) -> bool {
        let (pos, dur) = self.progress();
        dur > 0 && pos + 150 >= dur && !self.is_playing()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.player.Pause();
        let _ = self.player.Close();
    }
}

/// Render-target texture Windows draws frames into, a CPU-readable copy, and the WinRT view of the
/// first that `CopyFrameToVideoSurface` takes.
struct Textures {
    target: ID3D11Texture2D,
    staging: ID3D11Texture2D,
    surface: IDirect3DSurface,
}

// SAFETY: D3D11 resources are free-threaded; the WinRT surface is agile. Frame callbacks for one
// player are serialized, and the shared device context is only touched under `Gpu`'s Mutex.
unsafe impl Send for Textures {}
unsafe impl Sync for Textures {}

unsafe fn textures(gpu: &Mutex<Gpu>, width: u32, height: u32) -> Result<Textures, String> {
    let g = gpu.lock().unwrap();
    let mut desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut target = None;
    unsafe { g.device.CreateTexture2D(&desc, None, Some(&mut target)) }.map_err(|e| e.to_string())?;
    let target = target.ok_or("no texture")?;
    desc.Usage = D3D11_USAGE_STAGING;
    desc.BindFlags = 0;
    desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    let mut staging = None;
    unsafe { g.device.CreateTexture2D(&desc, None, Some(&mut staging)) }.map_err(|e| e.to_string())?;
    let dxgi: IDXGISurface = target.cast().map_err(|e| e.to_string())?;
    let surface: IDirect3DSurface = unsafe { CreateDirect3D11SurfaceFromDXGISurface(&dxgi) }.map_err(|e| e.to_string())?.cast().map_err(|e| e.to_string())?;
    Ok(Textures { target, staging: staging.ok_or("no staging texture")?, surface })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_instagram_cdn_urls_play() {
        for bad in ["http://scontent.cdninstagram.com/v.mp4", "https://evil.com/x.mp4", "https://cdninstagram.com.evil.com/x", "file:///c:/x.mp4"] {
            assert!(Player::audio(bad, false).is_err(), "{bad}");
        }
    }
}
