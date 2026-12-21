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

## What's left, in order

1. **Title bars.** These are in `crates/app/src/ink/mod.rs:760` (`title_bar`) and `crates/app/src/classic/shell.rs:1819`. `.window_control_area(..)` only works on Windows. On Linux:
   - Drag areas need `on_mouse_down(Left)` → `window.start_window_move()`.
   - The caption buttons need `on_click`: Min → `window.minimize_window()`, Max → `window.zoom_window()`, Close → the same close-to-tray logic as `on_window_should_close`.
   - Replace the "Segoe MDL2 Assets" glyphs with the svgs in `assets/icons`: `minus.svg`, `square.svg` (or `maximize-2.svg`) and `x.svg`. In ink use `ui::ink::glyph(name, 12.)`; in classic use `svg().path(...)`.
2. **Close to tray** in `crates/app/src/main.rs`. GPUI on Linux can't hide a window.
   - Call `cx.set_quit_mode(gpui_kit::QuitMode::Explicit)`.
   - Keep the `Entity<Root>` alive in a global so its polling and notifications keep running.
   - Move window opening into `open_main_window(cx)`. It should reuse that entity if one exists and reset `RootHandle` to the new window handle.
   - `on_window_should_close`: when tray is on, return `true` (close) and call `net::tray::set_main_window_visible(false)`; when it's off, call `cx.quit()`.
   - Handle `TrayEvent::Open` by calling `open_main_window`, or activating the window if it's already open.
   - Handle the new `TrayEvent::Hide` by calling `remove_window()` on the main window.
   - `--background`: open the window, then close it on the first frame, because Root needs a window to be built.
   - Set `app_id: Some("taqueria".into())` in `WindowOptions`.
3. **Build the whole app**: `cargo build -p app`. The UI crates have never been compiled on Linux yet, so fix whatever breaks. Check that `#![windows_subsystem]` in main.rs is harmless (it is ignored off Windows).
4. **Packaging.** Add `packaging/taqueria.desktop` with `Actions=` for home, messages, notifications and new-message (`Exec=taqueria --go <name>`), plus an icon from `assets/brand/logo.png`. Add `install.sh` that builds a release and copies the binary to `~/.local/bin`, the desktop file and the icon.
5. **CI.** Replace `.github/workflows/release.yml` (it builds the Windows installer) with an ubuntu workflow:
   - Install `libwebkit2gtk-4.1-dev libgtk-3-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev gstreamer1.0-plugins-good gstreamer1.0-libav libxkbcommon-dev libwayland-dev libvulkan-dev fonts-noto-color-emoji libssl-dev`.
   - Run `cargo test --workspace` and build a release.
   - Optionally take an xvfb screenshot.
6. **Repo.** Create the private GitHub repo `Fs1lyric/taqueria-linux` and push. Commit as `Fs1lyric <roohlyric57@gmail.com>`, already set in this repo's git config. No AI attribution lines.
7. **Live test (the user).** Sign in on Instagram's page. If the bridge never says `ready`, check that user scripts run on the plain-text `robots.txt` page and that `[net]` lines appear on stderr.

## Known gaps and risks

- **Calls** (`call.js` in WebKit WebRTC) are probably broken. Fixing them is out of scope for v1.
- **Push-to-talk key picking**: `hotkey::capture()` always returns `None` because Wayland can't grab keys. The compositor binds replace it.
- **Resource blocking**: Windows blocked images, fonts and CSS on the hidden pages. That isn't ported: webkit2gtk-rs has no `UserContentFilterStore` bindings. The pages use more memory as a result.
- **Login**: Instagram may refuse the login, or serve a reduced web app, to WebKitGTK even with the Safari user agent.
- Runtime needs `webkit2gtk-4.1`, `gst-plugins-good`, `gst-libav` and `noto-fonts-emoji`. All four are already installed on this PC.

## Testing rule

Builds and tests run in CI, or headless on this PC. Never launch the GUI on the live screen.
