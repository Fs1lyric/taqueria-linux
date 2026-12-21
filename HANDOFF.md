# taqueria-linux: hand-off

A Linux port of [3otxe/taqueria](https://github.com/3otxe/taqueria) (MIT, by saba), an Instagram
desktop client built with Rust and GPUI. It was imported from upstream 0.3.3.

## Status (2026-12-21)

**Done.** The `net` crate is ported. `cargo test -p net` passes all 74 tests, with 0 warnings.

| Module | Windows used | Linux now uses |
|---|---|---|
| `host.rs` | WebView2 (hidden bridge, login, realtime and call pages) | WebKitGTK 4.1 (`webkit2gtk` 2.0, GTK3) on its own thread running `gtk::main()`. `SHIM_JS` maps `window.chrome.webview.postMessage` onto `webkit.messageHandlers.lumen`, so the injected JS is unchanged. The realtime and call pages run in `gtk::OffscreenWindow`s so WebKit doesn't throttle them. The user agent is Safari's |
| `cdn.rs` | WinHTTP | ureq |
| `media.rs` | MediaPlayer + D3D | GStreamer `playbin` + appsink (BGRA) |
| `capture.rs` | MediaCapture | GStreamer: `autoaudiosrc` → WAV → AAC/`mp4mux` (encoder from gst-libav); thumbnails through `uridecodebin` |
| `toast.rs` | WinRT toasts | `org.freedesktop.Notifications` over zbus, with `inline-reply` and call actions |
| `tray.rs` | Shell_NotifyIcon, mutex | ksni tray, single instance on a Unix socket (`$XDG_RUNTIME_DIR/taqueria.sock`), XDG autostart |
| `hotkey.rs` | RegisterHotKey | The compositor binds `taqueria --mute` and `taqueria --talk down/up`, which reach the app through the socket |
| `taskbar.rs` | badge, jump list | Unity LauncherEntry badge plus the tray's attention state. Game mode asks Hyprland's socket whether the active window is fullscreen |
| `accent.rs` | registry, UISettings | XDG portal `org.freedesktop.appearance`. Defaults to dark |
| `memory.rs` | ToolHelp | `/proc` RssAnon, `malloc_trim` |
| `emoji.rs` | DirectWrite | Pango + cairo with Noto Color Emoji |
| `update.rs` | setup.exe self-update | `check()` returns `Ok(None)` on Linux |

Also done:
- Data now lives in `~/.local/share/taqueria` (`net::data_dir()`).
- The `crates/setup` installer and `vendor/gpui-pre-windows` are deleted.
- The binary is named `taqueria`.
- GPUI's Wayland backend is turned on by a direct `gpui-pre-platform` dependency in `crates/app/Cargo.toml`.

## Done 2026-12-21 (session 2)

Title bars (`crates/app/src/chrome.rs`), close to tray (`main.rs`: `open_main_window`, `close_main`,
`hide_main_window`, `KeptRoot`), full `cargo build -p app` with 0 warnings, `packaging/taqueria.desktop`,
`install.sh`, Linux CI (`.github/workflows/ci.yml`), pushed to private `Fs1lyric/taqueria-linux`.

## What's left

1. Check the CI screenshot artifact.
2. Live test (the user): run `./install.sh`, sign in on Instagram's page. If the bridge never says `ready`,
   check that user scripts run on the plain-text `robots.txt` page and that `[net]` lines appear on stderr.

## Known gaps and risks

- **Calls** (`call.js` in WebKit WebRTC) are probably broken. Fixing them is out of scope for v1.
- **Push-to-talk key picking**: `hotkey::capture()` always returns `None` because Wayland can't grab keys. The compositor binds replace it.
- **Resource blocking**: Windows blocked images, fonts and CSS on the hidden pages. That isn't ported: webkit2gtk-rs has no `UserContentFilterStore` bindings. The pages use more memory as a result.
- **Login** happens in the default browser (`xdg-open`), not an embedded window: the embedded WebKit login page painted blank on Hyprland. `browser_login.rs` reads Instagram's cookies from the Firefox profile (installs.ini default first) and copies them into WebKit's store. Only Firefox-family profiles are read. Needs `sqlite3`.
- Runtime needs `sqlite3`, `webkit2gtk-4.1`, `gst-plugins-good`, `gst-libav` and `noto-fonts-emoji`. All five are already installed on this PC.

## Testing rule

Builds and tests run in CI, or headless on this PC. Never launch the GUI on the live screen.

## Next (asked for 2026-12-21)

1. **Songs on notes.** Posting is text only (`api.rs` `create_note`: `note_style=0&text=`). Music notes
   already play (tray and popup). Needed: find what instagram.com sends when you add music to a note
   (music search + the create call's music fields), then a song picker in the note composer.
2. **Mutual followers on profiles.** Never built. The profile query returns only
   `data.user.mutual_followers_count` (checked with `examples/mutuals_probe.rs`); names and avatars for
   "Followed by a, b + N more" need the query Instagram's profile header uses. Show the count first.
3. Group chat pictures were reported blank; check after the post-login reload fix.

Speed tools: `examples/timing_probe.rs` (set TOKENS_PATH to test the saved home page), `notes_probe.rs`.
