//! End-to-end check of the network layer:
//!
//!     cargo run -p net --example probe              # opens Instagram's login once if needed
//!     cargo run -p net --example probe -- --no-login # never shows a window
//!     … -- --hold                                   # stay up 10 s afterwards to measure memory
//!
//! Starts the hidden WebView2, then fetches your own profile form data (a read-only endpoint
//! Instagram's web app calls) and prints only the HTTP status and whether the session is valid.

use std::{sync::mpsc, time::{Duration, Instant}};

use net::{Event, Net};

fn main() {
    let allow_login = !std::env::args().any(|a| a == "--no-login");
    let started = Instant::now();
    let (tx, rx) = mpsc::channel();
    let net = Net::start(Net::default_profile_dir(), move |e| {
        let _ = tx.send(e);
    });

    let deadline = Duration::from_secs(if allow_login { 600 } else { 30 });
    loop {
        let Ok(event) = rx.recv_timeout(deadline) else {
            eprintln!("timed out waiting for WebView2");
            break;
        };
        println!("[{:>6} ms] {event:?}", started.elapsed().as_millis());
        match event {
            Event::Ready { user_id: None } if allow_login => net.show_login(),
            Event::Ready { user_id: None } => {
                println!("no Instagram session in this profile; run without --no-login to sign in");
                break;
            }
            Event::Ready { user_id: Some(_) } => {
                let t = Instant::now();
                match net.api_get("/api/v1/accounts/edit/web_form_data/").recv() {
                    Ok(Ok(r)) => {
                        // This endpoint no longer carries the username; a form_data object means the session works.
                        let ok = serde_json::from_str::<serde_json::Value>(&r.body).is_ok_and(|v| v["form_data"].is_object());
                        println!("GET web_form_data -> {} in {} ms, session {}", r.status, t.elapsed().as_millis(), if ok { "valid" } else { "NOT valid" });
                        if !ok {
                            // Field names only (never values) to see the response shape.
                            match serde_json::from_str::<serde_json::Value>(&r.body) {
                                Ok(v) => println!("response shape: {}", shape(&v, 2)),
                                Err(_) => println!("non-JSON body, {} bytes, starts with {:?}", r.body.len(), r.body.chars().take(15).collect::<String>()),
                            }
                        }
                    }
                    Ok(Err(e)) => println!("request failed: {e}"),
                    Err(_) => println!("request dropped (WebView2 thread gone)"),
                }
                break;
            }
            Event::LoginClosed | Event::Failed(_) => break,
            Event::LoginShown | Event::LoggedIn { .. } | Event::Realtime | Event::NewMessage { .. } | Event::Probe(_) | Event::Call(_) | Event::Typing { .. } | Event::Presence(_) => {}
        }
    }
    if std::env::args().any(|a| a == "--hold") {
        std::thread::sleep(Duration::from_secs(10));
    }
    net.shutdown();
    std::thread::sleep(Duration::from_millis(300));
}

/// `{a, b: {c, d}}`: key names to `depth`, values omitted.
fn shape(v: &serde_json::Value, depth: usize) -> String {
    match v {
        serde_json::Value::Object(m) if depth > 0 => {
            let inner: Vec<String> = m.iter().map(|(k, v)| match v {
                serde_json::Value::Object(_) if depth > 1 => format!("{k}: {}", shape(v, depth - 1)),
                _ => k.clone(),
            }).collect();
            format!("{{{}}}", inner.join(", "))
        }
        _ => String::new(),
    }
}
