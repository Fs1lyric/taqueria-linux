//! Calls the notes tray and prints what came back (counts and errors, not note text).
//!
//!     cargo run --release -p net --example notes_probe

use std::{sync::mpsc, time::Duration};

use net::{Event, Net, api};

fn main() {
    let (tx, rx) = mpsc::channel();
    let net = Net::start(Net::default_profile_dir(), move |e| {
        let _ = tx.send(e);
    });
    while let Ok(event) = rx.recv_timeout(Duration::from_secs(30)) {
        match event {
            Event::Ready { user_id: Some(_) } => {
                let client = api::Client::new(net.clone());
                match client.call(api::INBOX_TRAY, &serde_json::json!({})) {
                    Ok(v) => {
                        let s = v.to_string();
                        println!("raw tray: {} bytes; top keys: {:?}", s.len(), v.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()));
                        // println!("shape: {}", s.chars().take(600).collect::<String>());
                        println!("parsed notes: {}", api::parse_notes_tray(&v).len());
                        let mut kinds: Vec<String> = s.split("\"inbox_tray_item_type\":\"").skip(1).filter_map(|x| x.split('"').next().map(str::to_owned)).collect();
                        kinds.sort();
                        kinds.dedup();
                        println!("item types: {kinds:?}; mentions instant: {}", s.to_lowercase().contains("instant"));
                    }
                    Err(e) => println!("tray error: {e}"),
                }
                break;
            }
            Event::Ready { user_id: None } | Event::LoginClosed | Event::Failed(_) => {
                eprintln!("no session: {event:?}");
                break;
            }
            _ => {}
        }
    }
    net.shutdown();
    std::thread::sleep(Duration::from_millis(300));
}
