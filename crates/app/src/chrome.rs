//! Our own window frame on Linux. `window_control_area` only hit-tests on Windows, so each title
//! bar area also gets the handler that does its job here.

use gpui_kit::{MouseButton, MouseDownEvent, StatefulInteractiveElement, WindowControlArea};

pub trait Control: StatefulInteractiveElement + Sized {
    /// Mark this as a title bar area (drag, minimize, maximize, close) and make it work.
    fn control(self, area: WindowControlArea) -> Self {
        let el = self.window_control_area(area);
        match area {
            // Drag moves the window; a double click maximizes or restores it.
            WindowControlArea::Drag => el.on_mouse_down(MouseButton::Left, |e: &MouseDownEvent, window, _| {
                if e.click_count == 2 {
                    window.zoom_window();
                } else {
                    window.start_window_move();
                }
            }),
            WindowControlArea::Min => el.on_click(|_, window, _| window.minimize_window()),
            WindowControlArea::Max => el.on_click(|_, window, _| window.zoom_window()),
            WindowControlArea::Close => el.on_click(|_, window, cx| {
                if crate::close_main(window, cx) {
                    window.remove_window();
                }
            }),
        }
    }
}

impl<T: StatefulInteractiveElement> Control for T {}

/// The caption button icons (svgs in `assets/icons`).
pub fn caption_icon(area: WindowControlArea, maximized: bool) -> &'static str {
    match area {
        WindowControlArea::Min => "minus",
        WindowControlArea::Max if maximized => "copy",
        WindowControlArea::Max => "square",
        _ => "x",
    }
}
