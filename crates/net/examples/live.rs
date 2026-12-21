//! Read-only smoke test of the typed calls against your signed-in account:
//!
//!     cargo run --release -p net --example live
//!     cargo run --release -p net --example live -- --watch   # also run the DM poller for 45 s
//!
//! Prints counts, timings and which fields came back filled. Never prints message text, captions or
//! other people's names, and never sends, likes or marks anything as seen.

use std::{sync::mpsc, time::Instant};

use net::{Event, Net, api::Client};

fn main() {
    let (tx, rx) = mpsc::channel();
    let net = Net::start(Net::default_profile_dir(), move |e| {
        let _ = tx.send(e);
    });
    match rx.recv() {
        Ok(Event::Ready { user_id: Some(_) }) => {}
        other => {
            println!("not signed in ({other:?}); run the probe example first");
            return;
        }
    }
    let c = Client::new(net.clone());

    let t = Instant::now();
    match c.tokens() {
        Ok(tok) => println!("tokens        {:>5} ms  {tok:?}", t.elapsed().as_millis()),
        Err(e) => {
            println!("tokens        FAILED: {e}");
            net.shutdown();
            return;
        }
    }

    let t = Instant::now();
    match c.feed(None) {
        Ok(p) => {
            let filled = p.items.iter().filter(|x| x.image.is_some() && !x.username.is_empty()).count();
            println!("feed          {:>5} ms  {} posts ({filled} with image+author), more: {}", t.elapsed().as_millis(), p.items.len(), p.next_cursor.is_some());
            if let Some(cur) = p.next_cursor {
                let t = Instant::now();
                match c.feed(Some(&cur)) {
                    Ok(p2) => println!("feed page 2   {:>5} ms  {} posts", t.elapsed().as_millis(), p2.items.len()),
                    Err(e) => println!("feed page 2   FAILED: {e}"),
                }
            }
        }
        Err(e) => println!("feed          FAILED: {e}"),
    }

    let t = Instant::now();
    match c.story_tray() {
        Ok(r) => println!("story tray    {:>5} ms  {} reels, {} unseen", t.elapsed().as_millis(), r.len(), r.iter().filter(|x| !x.seen).count()),
        Err(e) => println!("story tray    FAILED: {e}"),
    }

    let t = Instant::now();
    match c.inbox() {
        Ok(p) => {
            println!("inbox         {:>5} ms  {} threads ({} unread, {} muted), more: {}", t.elapsed().as_millis(), p.items.len(), p.items.iter().filter(|x| x.unread).count(), p.items.iter().filter(|x| x.muted).count(), p.next_cursor.is_some());
            if let Some(first) = p.items.first() {
                let t = Instant::now();
                match c.messages(&first.id) {
                    Ok(m) => println!("thread msgs   {:>5} ms  {} messages ({} with text)", t.elapsed().as_millis(), m.len(), m.iter().filter(|x| x.text.is_some()).count()),
                    Err(e) => println!("thread msgs   FAILED: {e}"),
                }
            }
        }
        Err(e) => println!("inbox         FAILED: {e}"),
    }

    let t = Instant::now();
    match c.my_posts(None) {
        Ok(p) => println!("my posts      {:>5} ms  {} posts, more: {}", t.elapsed().as_millis(), p.items.len(), p.next_cursor.is_some()),
        Err(e) => println!("my posts      FAILED: {e}"),
    }
    if std::env::args().any(|a| a == "--watch") {
        use std::sync::Arc;
        use net::watch::{Timing, Update, Watch};
        let c = Arc::new(c);
        let started = Instant::now();
        let (c1, c2) = (c.clone(), c.clone());
        let w = Watch::start(Timing::default(), move || c1.inbox(), move |id| c2.messages(id), move |u| {
            let at = started.elapsed().as_secs();
            match u {
                Update::Inbox(p) => println!("watch {at:>3}s  inbox changed: {} threads", p.items.len()),
                Update::Thread { messages, .. } => println!("watch {at:>3}s  thread changed: {} messages", messages.len()),
                Update::Error(e) => println!("watch {at:>3}s  error: {e}"),
            }
        });
        w.set_focused(true);
        std::thread::sleep(std::time::Duration::from_secs(45));
        drop(w);
        println!("watch done; unchanged polls print nothing");
    }
    net.shutdown();
    std::thread::sleep(std::time::Duration::from_millis(300));
}
