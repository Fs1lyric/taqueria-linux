//! Whole-app memory budget: taqueria and its WebView2
//! processes stay under 250 MB as Task Manager counts them. Every 10 s (2 s in the first minute) the total is read; past
//! `TRIM_AT` the caches drop what's off screen (it comes back from the disk cache) and unused pages
//! go back to Windows. Calls trim first too, so their start-up doesn't stack on full caches.

use std::time::{Duration, Instant};

use gpui_kit::App;

const TRIM_AT: u64 = 220 * 1024 * 1024;
/// Don't trim again within this: redecoding what's on screen every 10 s would cost more than it saves.
const COOLDOWN: Duration = Duration::from_secs(30);
const STARTUP: Duration = Duration::from_secs(60);
const BOOT_TRIM_AT: u64 = 180 * 1024 * 1024;
const BOOT_COOLDOWN: Duration = Duration::from_secs(5);

pub fn start(cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut last: Option<Instant> = None;
        let started = Instant::now();
        loop {
            // Start-up is the peak (Instagram's pages booting next to the first feed): look often
            // and trim early then, so the climb never reaches the cap between two looks.
            let boot = started.elapsed() < STARTUP;
            let (every, at, cooldown) = if boot { (2, BOOT_TRIM_AT, BOOT_COOLDOWN) } else { (10, TRIM_AT, COOLDOWN) };
            cx.background_executor().timer(Duration::from_secs(every)).await;
            let total = cx.background_executor().spawn(async { net::memory::total() }).await;
            if total > at && last.is_none_or(|t| t.elapsed() > cooldown) {
                last = Some(Instant::now());
                cx.update(|cx| trim(cx, "over budget"));
                let after = cx.background_executor().spawn(async { net::memory::total() }).await;
                eprintln!("[memory] {} MB → {} MB", total >> 20, after >> 20);
            }
        }
    })
    .detach();
}

/// Drop what the caches hold off screen and hand unused pages back to Windows. Outside render only.
pub fn trim(cx: &mut App, why: &str) {
    crate::images::trim(cx);
    crate::anim::trim(cx);
    net::memory::trim_all();
    eprintln!("[memory] trimmed ({why})");
    cx.refresh_windows();
}
