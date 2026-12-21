//! Lists the public JS bundle URLs a logged-in Instagram page loads (to find Relay operation
//! names in them). Prints only static.cdninstagram.com URLs, never page content or cookies.
//!
//!     cargo run --release -p net --example bundles_probe -- /direct/requests/hidden/

use std::{sync::mpsc, time::Duration};

use net::{Event, Net};

fn main() {
    let path = std::env::args().nth(1).unwrap_or_else(|| "/direct/requests/hidden/".into());
    let (tx, rx) = mpsc::channel();
    let net = Net::start(Net::default_profile_dir(), move |e| {
        let _ = tx.send(e);
    });
    while let Ok(event) = rx.recv_timeout(Duration::from_secs(30)) {
        match event {
            Event::Ready { user_id: Some(_) } => {
                match net.api_get(&path).recv() {
                    Ok(Ok(r)) => {
                        eprintln!("GET {path} -> {}", r.status);
                        for u in net::docids::bundle_urls(&r.body) {
                            println!("{u}");
                        }
                    }
                    other => eprintln!("failed: {:?}", other.map(|r| r.map(|r| r.status))),
                }
                break;
            }
            Event::Ready { user_id: None } | Event::LoginClosed | Event::Failed(_) => {
                eprintln!("no session");
                break;
            }
            _ => {}
        }
    }
    net.shutdown();
    std::thread::sleep(Duration::from_millis(300));
}
