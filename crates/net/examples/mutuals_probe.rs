//! Prints the mutual-follower keys in a profile response (key names and sizes only).
//!
//!     cargo run --release -p net --example mutuals_probe

use std::{sync::mpsc, time::Duration};

use net::{Event, Net, api};
use serde_json::Value;

fn walk(v: &Value, path: &str, out: &mut Vec<String>) {
    match v {
        Value::Object(o) => {
            for (k, x) in o {
                let p = format!("{path}.{k}");
                if k.to_lowercase().contains("mutual") || k.contains("social_context") {
                    let size = match x { Value::Array(a) => format!("array[{}]", a.len()), Value::Object(o) => format!("object{{{}}}", o.len()), Value::Null => "null".into(), _ => "value".into() };
                    out.push(format!("{p} = {size}"));
                }
                walk(x, &p, out);
            }
        }
        Value::Array(a) => a.iter().take(3).enumerate().for_each(|(i, x)| walk(x, &format!("{path}[{i}]"), out)),
        _ => {}
    }
}

fn main() {
    let (tx, rx) = mpsc::channel();
    let net = Net::start(Net::default_profile_dir(), move |e| {
        let _ = tx.send(e);
    });
    while let Ok(event) = rx.recv_timeout(Duration::from_secs(30)) {
        if let Event::Ready { user_id: Some(me) } = event {
            let c = api::Client::new(net.clone());
            let tray = c.call(api::INBOX_TRAY, &serde_json::json!({})).unwrap_or_default();
            let ids: Vec<String> = tray.to_string().split("\"author_id\":\"").skip(1).filter_map(|s| s.split('"').next().map(str::to_owned)).filter(|id| *id != me).take(1).collect();
            for id in ids {
                for path in [format!("/api/v1/users/{id}/info/"), format!("/api/v1/friendships/{id}/mutual_followers/")] {
                    match net.api_get(&path).recv() {
                        Ok(Ok(r)) => {
                            let v: Value = serde_json::from_str(&r.body).unwrap_or_default();
                            let mut out = Vec::new();
                            walk(&v, "", &mut out);
                            let keys = v.as_object().map(|o| o.keys().take(8).cloned().collect::<Vec<_>>());
                            println!("{} -> {} ; {} mutual keys; top {:?}", path.replace(&id, "ID"), r.status, out.len(), keys);
                            out.iter().take(8).for_each(|l| println!("  {l}"));
                        }
                        other => println!("{path}: {:?}", other.map(|r| r.map(|r| r.status))),
                    }
                }
                match c.profile_raw(&id) {
                    Ok(v) => {
                        let mut out = Vec::new();
                        walk(&v, "", &mut out);
                        println!("profile: {} mutual keys", out.len());
                        out.iter().for_each(|l| println!("  {l}"));
                    }
                    Err(e) => println!("profile error: {e}"),
                }
            }
            break;
        }
    }
    net.shutdown();
    std::thread::sleep(Duration::from_millis(300));
}
