//! Times what the app waits on at startup: session tokens, then feed, stories, inbox and notes in parallel.
//!
//!     cargo run --release -p net --example timing_probe

use std::{sync::mpsc, time::{Duration, Instant}};

use net::{Event, Net, api};

fn main() {
    let t0 = Instant::now();
    let (tx, rx) = mpsc::channel();
    let net = Net::start(Net::default_profile_dir(), move |e| {
        let _ = tx.send(e);
    });
    while let Ok(event) = rx.recv_timeout(Duration::from_secs(30)) {
        if let Event::Ready { user_id } = event {
            println!("ready {:>5} ms (session: {})", t0.elapsed().as_millis(), user_id.is_some());
            let c = api::Client::new(net.clone());
            if let Some(p) = std::env::var_os("TOKENS_PATH") {
                c.save_tokens_at(p.into());
            }
            let t = Instant::now();
            let ok = c.tokens().is_ok();
            println!("tokens {:>5} ms ok={ok}", t.elapsed().as_millis());
            std::thread::scope(|s| {
                let c = &c;
                let jobs: [(&str, Box<dyn Fn() -> bool + Send + Sync>); 4] = [
                    ("feed", Box::new(move || c.feed(None).is_ok())),
                    ("stories", Box::new(move || c.story_tray().is_ok())),
                    ("inbox", Box::new(move || c.inbox().is_ok())),
                    ("notes", Box::new(move || c.notes_tray().is_ok())),
                ];
                for (name, f) in jobs {
                    s.spawn(move || {
                        let t = Instant::now();
                        let ok = f();
                        println!("{name:<8} {:>5} ms ok={ok}", t.elapsed().as_millis());
                    });
                }
            });
            println!("total  {:>5} ms", t0.elapsed().as_millis());
            break;
        }
    }
    net.shutdown();
    std::thread::sleep(Duration::from_millis(300));
}
