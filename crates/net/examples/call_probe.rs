//! Phase-0 research for calls. Close taqueria first: this
//! uses the same WebView2 profile.
//!
//!     cargo run --release -p net --example call_probe              # read-only: inbox call fields
//!     cargo run --release -p net --example call_probe -- listen    # print call events for 10 min
//!     cargo run --release -p net --example call_probe -- open URL  # show URL in a window, log it
//!
//! `inspect` never calls anyone. `open` with a call URL DOES ring the other person.
//! Prints only field names, counts and call-ish labels, never message text or names.

use std::{sync::mpsc, time::{Duration, Instant}};

use net::{Event, Net, api::Client};

fn main() {
    // Safety: set before any other thread starts.
    unsafe { std::env::set_var("LUMEN_CALL_PROBE", "1") };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (tx, rx) = mpsc::channel();
    // LUMEN_PROFILE=<folder name next to the default one> probes another signed-in account.
    let profile = std::env::var("LUMEN_PROFILE").map(|p| Net::default_profile_dir().with_file_name(p)).unwrap_or_else(|_| Net::default_profile_dir());
    let net = Net::start(profile, move |e| {
        let _ = tx.send(e);
    });
    match rx.recv_timeout(Duration::from_secs(60)) {
        Ok(Event::Ready { user_id: Some(_) }) => {}
        other => {
            println!("not signed in ({other:?}); run the probe example first");
            return net.shutdown();
        }
    }
    match args.first().map(String::as_str) {
        Some("open") => {
            let Some(url) = args.get(1) else { return println!("open needs a URL") };
            net.debug_open(url);
            print_events(&rx, Duration::from_secs(600));
        }
        Some("dm") => {
            // A chat whose newest message is yours, so opening it marks nothing as read. Then
            // call_probe.js reports bubble layout (numbers only) and typing/presence socket words.
            let c = Client::new(net.clone());
            let Some(t) = c.inbox().ok().and_then(|p| p.items.into_iter().find(|t| !t.is_group && t.last_message.as_ref().is_some_and(|m| m.sender_fbid == t.viewer_fbid))) else {
                return println!("no chat where your message is the newest");
            };
            net.debug_open(&format!("https://www.instagram.com/direct/t/{}/", t.thread_key));
            print_events(&rx, Duration::from_secs(args.get(1).and_then(|s| s.parse().ok()).unwrap_or(90)));
        }
        Some("listen") => {
            println!("listening for call events for 10 min (call this account from another one)…");
            print_events(&rx, Duration::from_secs(600));
        }
        Some("thread") => {
            // Ids of your 1:1 chat with one username (nothing else printed).
            let who = args.get(1).cloned().unwrap_or_default();
            // Pages through the inbox (also exercises the paging query).
            let c = Client::new(net.clone());
            let mut cursor: Option<String> = None;
            let mut seen = 0;
            for page in 1..=15 {
                let p = match c.inbox_raw_after(cursor.as_deref()) {
                    Ok(v) => {
                        let d = &v["data"];
                        let root = ["get_slide_mailbox_for_iris_subscription", "fetch__SlideMailbox"].iter().map(|k| &d[*k]).find(|r| r.is_object());
                        let keys: Vec<&String> = d.as_object().map(|o| o.keys().collect()).unwrap_or_default();
                        println!("data keys {keys:?}; page_info {}", root.map(|r| r["threads_by_folder"]["page_info"].to_string()).unwrap_or_default());
                        if let Some(e) = v.get("errors") {
                            println!("errors: {}", e.to_string().chars().take(300).collect::<String>());
                        }
                        net::api::parse_inbox(&v)
                    }
                    Err(e) => {
                        println!("page {page} failed: {e}");
                        break;
                    }
                };
                seen += p.items.len();
                if let Some(t) = p.items.iter().find(|t| t.usernames.iter().any(|u| u.eq_ignore_ascii_case(&who))) {
                    println!("thread_key={} fbid={} group={} (page {page})", t.thread_key, t.id, t.is_group);
                    break;
                }
                println!("page {page}: {} chats {:?}", p.items.len(), p.items.iter().map(|t| t.usernames.join("+")).collect::<Vec<_>>());
                match p.next_cursor {
                    Some(n) => cursor = Some(n),
                    None => {
                        println!("no chat with {who} in {seen} chats");
                        break;
                    }
                }
            }
        }
        Some("shape") => {
            // Field names and types of the newest messages in one chat (never text): finds call-log rows.
            let fbid = args.get(1).cloned().unwrap_or_default();
            fn shape(v: &serde_json::Value, depth: usize) -> String {
                match v {
                    serde_json::Value::Object(o) if depth > 0 => format!("{{{}}}", o.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| format!("{k}:{}", shape(v, depth - 1))).collect::<Vec<_>>().join(",")),
                    serde_json::Value::Object(_) => "{…}".into(),
                    serde_json::Value::Array(a) => format!("[{}]", a.first().map(|x| shape(x, depth.saturating_sub(1))).unwrap_or_default()),
                    serde_json::Value::String(s) if s.len() < 40 && s.chars().all(|c| c.is_ascii_uppercase() || c == '_') => format!("\"{s}\""),
                    serde_json::Value::String(_) => "str".into(),
                    serde_json::Value::Number(_) => "num".into(),
                    serde_json::Value::Bool(b) => b.to_string(),
                    serde_json::Value::Null => "null".into(),
                }
            }
            let c = Client::new(net.clone());
            let vars = serde_json::json!({ "id": fbid, "first": 12, "__relay_internal__pv__IGDInitialMessagePageCountrelayprovider": 20 });
            match c.call(net::api::THREAD_MESSAGES, &vars) {
                Ok(v) => {
                    let mut found = Vec::new();
                    fn walk<'a>(v: &'a serde_json::Value, out: &mut Vec<&'a serde_json::Value>) {
                        match v {
                            serde_json::Value::Object(o) if o.contains_key("message_id") || o.contains_key("igd_snippet") => out.push(v),
                            serde_json::Value::Object(o) => o.values().for_each(|x| walk(x, out)),
                            serde_json::Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
                            _ => {}
                        }
                    }
                    walk(&v, &mut found);
                    // Call-log rows only: their content is Instagram's own wording ("Audio call ended"), not user text.
                    for m in found.iter().filter(|m| m["content_type"] == "IG_VIDEO_CALL_XMAT").take(3) {
                        println!("{}\n", m["content"]);
                    }
                }
                Err(e) => println!("messages failed: {e}"),
            }
        }
        Some("findid") => {
            // Which inbox field holds this value (the call page's ig_thread_id)?
            let want = args.get(1).cloned().unwrap_or_default();
            fn walk(v: &serde_json::Value, path: String, want: &str, out: &mut Vec<String>) {
                match v {
                    serde_json::Value::Object(o) => o.iter().for_each(|(k, v)| walk(v, format!("{path}.{k}"), want, out)),
                    serde_json::Value::Array(a) => a.iter().enumerate().for_each(|(i, v)| walk(v, format!("{path}[{i}]"), want, out)),
                    v if v.as_str() == Some(want) || v.as_i64().map(|n| n.to_string()).as_deref() == Some(want) => out.push(path),
                    _ => {}
                }
            }
            let mut out = Vec::new();
            if let Ok(v) = Client::new(net.clone()).inbox_raw() {
                walk(&v, String::new(), &want, &mut out);
            }
            println!("found at: {out:?}");
        }
        _ => inspect(&Client::new(net.clone())),
    }
    net.shutdown();
}

fn print_events(rx: &mpsc::Receiver<Event>, for_: Duration) {
    let start = Instant::now();
    while start.elapsed() < for_ {
        match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(Event::Probe(line)) => println!("[{:>5.1}s] {line}", start.elapsed().as_secs_f32()),
            Ok(Event::Realtime) | Err(_) => {}
            Ok(other) => println!("[{:>5.1}s] event {other:?}", start.elapsed().as_secs_f32()),
        }
    }
}

/// Which call-related fields the inbox query returns per thread, and their values (no names).
fn inspect(c: &Client) {
    let v = match c.inbox_raw() {
        Ok(v) => v,
        Err(e) => return println!("inbox failed: {e}"),
    };
    let root = &v["data"]["get_slide_mailbox_for_iris_subscription"]["threads_by_folder"]["edges"];
    let Some(edges) = root.as_array() else { return println!("no threads in the inbox response") };
    println!("{} threads", edges.len());
    let mut keys = std::collections::BTreeSet::new();
    for (i, e) in edges.iter().enumerate() {
        let t = &e["node"]["as_ig_direct_thread"];
        if let Some(o) = t.as_object() {
            keys.extend(o.keys().filter(|k| ["call", "rtc", "madillo", "cutover", "e2ee", "igid", "secure", "armadillo"].iter().any(|w| k.to_lowercase().contains(w))).cloned());
        }
        let pick = |k: &str| t.get(k).map(|v| v.to_string()).unwrap_or_else(|| "-".into());
        println!(
            "thread {i:>2}: group={} instamadillo_cutover={} thread_igid={} has_fbid={}",
            pick("is_group"),
            pick("instamadillo_cutover"),
            if t.get("thread_igid").is_some() { "yes" } else { "-" },
            e["node"]["id"].is_string()
        );
    }
    println!("call-ish thread fields present: {keys:?}");
}
