//! Runs one notes music search and prints the result's field names (no values but titles).
//!
//!     cargo run --release -p net --example music_probe -- "daft punk"

use std::{sync::mpsc, time::Duration};

use net::{Event, Net, api};
use serde_json::{Value, json};

fn shape(v: &Value, depth: usize) -> String {
    match v {
        Value::Object(o) if depth < 6 => format!("{{{}}}", o.iter().map(|(k, x)| format!("{k}:{}", shape(x, depth + 1))).collect::<Vec<_>>().join(",")),
        Value::Array(a) => format!("[{}; {}]", a.len(), a.first().map(|x| shape(x, depth + 1)).unwrap_or_default()),
        Value::String(_) => "s".into(),
        Value::Number(_) => "n".into(),
        Value::Bool(_) => "b".into(),
        Value::Null => "null".into(),
        _ => "…".into(),
    }
}

fn main() {
    let q = std::env::args().nth(1).unwrap_or_else(|| "daft punk".into());
    let (tx, rx) = mpsc::channel();
    let net = Net::start(Net::default_profile_dir(), move |e| {
        let _ = tx.send(e);
    });
    while let Ok(event) = rx.recv_timeout(Duration::from_secs(30)) {
        if let Event::Ready { user_id: Some(_) } = event {
            let c = api::Client::new(net.clone());
            let vars = json!({"params": {"browse_session_id": "0b6a4b8e-1c2d-4e5f-8a9b-0c1d2e3f4a5b", "product": "music_notes", "q": q}});
            match c.call(api::NOTES_MUSIC_SEARCH, &vars) {
                Ok(v) => println!("{}", shape(&v, 0)),
                Err(e) => println!("error: {e}"),
            }
            break;
        }
    }
    net.shutdown();
    std::thread::sleep(Duration::from_millis(300));
}
