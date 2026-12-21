//! The classic interface: taqueria's screens as they were before the redesign (0.2.22), kept
//! switchable (Settings > Appearance, More, Ctrl K). Bug fixes and data-level changes only; no new
//! visual features. Paths inside read `crate::classic::*`, so shared modules are re-exported here.

pub mod archive;
pub mod call_ui;
pub mod ctxmenu;
pub mod edit_profile;
pub mod emoji_picker;
pub mod feed;
pub mod media_view;
pub mod messages;
pub mod onboarding;
pub mod overlays;
pub mod panels;
pub mod post_view;
pub mod profile;
pub mod reels;
pub mod shell;
pub mod smooth_scroll;
pub mod widgets;

pub(crate) use crate::{anim, data, images, media, presence, set_appearance, settings};

/// Call state (shared) and the classic call UI under one path, as before the split.
pub mod call {
    pub use super::call_ui::*;
    pub use crate::call::*;
}

use gpui_kit::{App, KeyBinding};

/// Classic's keys. They're bound app-wide (no context) like before; the new interface binds its
/// own under a deeper context, and an action nobody handles falls through to the next binding.
pub fn bind_keys(cx: &mut App) {
    use shell::*;
    cx.bind_keys([
        KeyBinding::new("ctrl-k", TogglePalette, None),
        KeyBinding::new("ctrl-=", ZoomIn, None),
        KeyBinding::new("ctrl-+", ZoomIn, None),
        KeyBinding::new("ctrl-shift-=", ZoomIn, None),
        KeyBinding::new("ctrl--", ZoomOut, None),
        KeyBinding::new("ctrl-0", ZoomReset, None),
        KeyBinding::new("f11", ToggleSlowMotion, None),
        KeyBinding::new("f12", ToggleFrameOverlay, None),
        KeyBinding::new("ctrl-shift-l", ToggleTheme, None),
        KeyBinding::new("escape", Dismiss, None),
        // Registered after gpui-base's ctrl-v → Paste, so it wins in the DM composer's text box.
        KeyBinding::new("ctrl-v", messages::PasteMedia, Some("Composer > Input")),
        // Only while no text input has focus, so typing "/" or "n" in the composer still works.
        KeyBinding::new("/", OpenSearch, Some("Lumen && !Input")),
        KeyBinding::new("n", OpenNotifications, Some("Lumen && !Input")),
        KeyBinding::new("shift-?", ShowShortcuts, Some("Lumen && !Input")),
        KeyBinding::new("f1", ShowShortcuts, None),
        KeyBinding::new("ctrl-r", RefreshFeed, None),
        KeyBinding::new("f5", RefreshFeed, None),
        // Feed / profile grid / post dialog navigation (the shell routes them; unhandled ones fall through).
        KeyBinding::new("j", NavNext, Some("Lumen && !Input")),
        KeyBinding::new("k", NavPrev, Some("Lumen && !Input")),
        KeyBinding::new("up", NavUp, Some("Lumen && !Input && !Button && !CtxMenu")),
        KeyBinding::new("down", NavDown, Some("Lumen && !Input && !Button && !CtxMenu")),
        KeyBinding::new("left", NavLeft, Some("Lumen && !Input && !Button && !CtxMenu")),
        KeyBinding::new("right", NavRight, Some("Lumen && !Input && !Button && !CtxMenu")),
        KeyBinding::new("l", NavLike, Some("Lumen && !Input")),
        KeyBinding::new("s", NavSave, Some("Lumen && !Input")),
        KeyBinding::new("c", NavOpen, Some("Lumen && !Input")),
        KeyBinding::new("enter", NavOpen, Some("Lumen && !Input && !Button && !CtxMenu")),
        KeyBinding::new("m", NavMute, Some("Lumen && !Input")),
        KeyBinding::new("space", NavPlay, Some("Lumen && !Input && !Button && !CtxMenu")),
    ]);
}
