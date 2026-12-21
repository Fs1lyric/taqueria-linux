//! Debug aid: prints the key structure (names only, never values) of one operation's response.
//!
//!     cargo run --release -p net --example shape -- inbox

use std::sync::mpsc;

use net::{Event, Net, api::Client};
use serde_json::Value;

fn main() {
    let which = std::env::args().nth(1).unwrap_or_else(|| "inbox".into());
    let (tx, rx) = mpsc::channel();
    // LUMEN_PROFILE=WebView2-<id> probes another signed-in account.
    let dir = std::env::var_os("LUMEN_PROFILE").map_or_else(Net::default_profile_dir, |p| Net::default_profile_dir().with_file_name(p));
    let net = Net::start(dir, move |e| {
        let _ = tx.send(e);
    });
    let me = match rx.recv() {
        Ok(Event::Ready { user_id: Some(id) }) => id,
        _ => return println!("not signed in"),
    };
    let c = Client::new(net.clone());
    let v = match which.as_str() {
        "inbox" => c.inbox_raw(),
        "activity" => c.activity_raw(),
        "suggested" => c.suggested_raw(5),
        "explore" => c.explore(None).map(|p| { println!("explore: {} posts, more: {}", p.items.len(), p.next_cursor.is_some()); Value::Null }),
        // Every message kind in your recent chats: (content_type, content typename) → count. Types only.
        "message-kinds" => {
            let inbox = c.inbox().map_err(|e| e.to_string());
            let mut seen: std::collections::BTreeMap<(String, String), (usize, Vec<String>)> = Default::default();
            for t in inbox.iter().flat_map(|p| p.items.iter()).take(25) {
                let Ok(v) = c.call(net::api::THREAD_MESSAGES, &serde_json::json!({ "id": t.id, "first": 20, "__relay_internal__pv__IGDInitialMessagePageCountrelayprovider": 20 })) else { continue };
                fn walk(v: &Value, seen: &mut std::collections::BTreeMap<(String, String), (usize, Vec<String>)>) {
                    match v {
                        Value::Object(m) => {
                            if let (Some(ct), Some(c)) = (m.get("content_type").and_then(Value::as_str), m.get("content")) {
                                let tn = c["__typename"].as_str().unwrap_or("").to_owned();
                                let e = seen.entry((ct.to_owned(), tn)).or_default();
                                e.0 += 1;
                                if e.1.is_empty() {
                                    e.1 = c.as_object().map(|o| o.iter().filter(|(_, v)| !v.is_null()).map(|(k, _)| k.clone()).collect()).unwrap_or_default();
                                }
                            }
                            m.values().for_each(|x| walk(x, seen));
                        }
                        Value::Array(a) => a.iter().for_each(|x| walk(x, seen)),
                        _ => {}
                    }
                }
                walk(&v, &mut seen);
            }
            for ((ct, tn), (n, keys)) in seen {
                println!("{n:>4}  {ct:<40} {tn:<45} {keys:?}");
            }
            Ok(Value::Null)
        }
        // Your own Reposts tab: the raw shape, and what the parser makes of it.
        // Newest 4 message types per recent chat (content_type / content typename only).
        "recent-types" => {
            let inbox = c.inbox().map_err(|e| e.to_string());
            for (i, t) in inbox.iter().flat_map(|p| p.items.iter()).take(12).enumerate() {
                let page = c.call(net::api::THREAD_MESSAGES, &serde_json::json!({ "id": t.id, "first": 4, "__relay_internal__pv__IGDInitialMessagePageCountrelayprovider": 4 })).unwrap_or_default();
                fn types(v: &Value, out: &mut Vec<String>) {
                    match v {
                        Value::Object(m) => {
                            if let Some(ct) = m.get("content_type").and_then(Value::as_str) {
                                out.push(format!("{ct}/{}{}", m["content"]["__typename"].as_str().unwrap_or("-"), if m.get("replied_to_message").is_some_and(|r| !r.is_null()) { " (reply)" } else { "" }));
                                return;
                            }
                            m.values().for_each(|x| types(x, out));
                        }
                        Value::Array(a) => a.iter().for_each(|x| types(x, out)),
                        _ => {}
                    }
                }
                let mut out = Vec::new();
                types(&page, &mut out);
                println!("chat {i}: {out:?}");
            }
            return;
        }
        // The newest message of the newest chat: keys, and only type names / content types as values.
        "latest-msg" => {
            // The message whose text has the emoji given as argument (default 🥺), in recent chats.
            let want = std::env::args().nth(2).unwrap_or_else(|| "\u{1F97A}".into());
            let inbox = c.inbox().map_err(|e| e.to_string());
            let mut v = Value::Null;
            fn first_msg<'a>(v: &'a Value, want: &str) -> Option<&'a Value> {
                match v {
                    Value::Object(m) => {
                        if m.get("content_type").is_some_and(|t| if want == "inline-share" { t == "MESSAGE_INLINE_SHARE" } else { v.to_string().contains(want) }) {
                            return Some(v);
                        }
                        m.values().find_map(|x| first_msg(x, want))
                    }
                    Value::Array(a) => a.iter().find_map(|x| first_msg(x, want)),
                    _ => None,
                }
            }
            // LUMEN_CHAT=<username>: only that chat, searched across inbox pages (the name is never printed).
            let only = std::env::var("LUMEN_CHAT").ok();
            let first = c.inbox_raw_after(None).map(|v| net::api::parse_inbox(&v));
            let _ = &inbox;
            let mut threads: Vec<net::api::InboxThread> = first.iter().flat_map(|p| p.items.clone()).collect();
            let mut next = first.as_ref().ok().and_then(|p| p.next_cursor.clone());
            let hit = |t: &net::api::InboxThread, u: &String| t.usernames.iter().any(|x| x == u) || &t.title == u;
            while let Some(u) = only.as_ref().filter(|u| !threads.iter().any(|t| hit(t, u))) {
                let _ = u;
                let Some(cur) = next.take() else { break };
                let Ok(raw) = c.inbox_raw_after(Some(&cur)) else { break };
                let page = net::api::parse_inbox(&raw);
                next = page.next_cursor;
                threads.extend(page.items);
            }
            if let Some(u) = &only {
                println!("searched {} chats ({} with usernames)", threads.len(), threads.iter().filter(|t| !t.usernames.is_empty()).count());
                threads.retain(|t| hit(t, u));
                println!("matching chats: {}", threads.len());
            }
            for t in threads.iter().take(10) {
                let page = c.call(net::api::THREAD_MESSAGES, &serde_json::json!({ "id": t.id, "first": 20, "__relay_internal__pv__IGDInitialMessagePageCountrelayprovider": 20 })).unwrap_or_default();
                if first_msg(&page, &want).is_some() {
                    v = page;
                    break;
                }
            }
            let first_msg = |v: &Value| -> Option<Value> { first_msg(v, &want).cloned() };
            fn show(v: &Value, ind: usize, depth: usize) {
                if let Value::Object(m) = v {
                    for (k, x) in m {
                        let val = match x {
                            Value::String(s) if k == "__typename" || k.contains("content_type") || k.ends_with("_type") => format!(" = {s}"),
                            Value::String(s) if k.contains("text") || k == "snippet" => format!(" = {} chars, non-ascii {:?}", s.chars().count(), s.chars().filter(|c| !c.is_ascii()).collect::<String>()),
                            Value::Null => " null".into(),
                            Value::Bool(b) => format!(" = {b}"),
                            Value::Array(a) => format!(" [{}]", a.len()),
                            _ => String::new(),
                        };
                        println!("{}{k}{val}", "  ".repeat(ind));
                        if depth > 0 {
                            match x {
                                Value::Object(_) => show(x, ind + 1, depth - 1),
                                Value::Array(a) => if let Some(f) = a.first() { show(f, ind + 1, depth - 1) },
                                _ => {}
                            }
                        }
                    }
                }
            }
            match first_msg(&v) {
                Some(n) => show(&n, 0, 5),
                None => println!("no message found"),
            }
            return;
        }
        // Replies in recent chats: which keys replied_to_message has (keys only, no values).
        "reply-keys" => {
            let inbox = c.inbox().map_err(|e| e.to_string());
            for t in inbox.iter().flat_map(|p| p.items.iter()).take(15) {
                let v = match c.call(net::api::THREAD_MESSAGES, &serde_json::json!({ "id": t.id, "first": 20, "__relay_internal__pv__IGDInitialMessagePageCountrelayprovider": 20 })) {
                    Ok(v) => v,
                    Err(e) => {
                        println!("chat fetch failed: {e}");
                        continue;
                    }
                };
                fn keys(v: &Value, out: &mut std::collections::BTreeMap<String, std::collections::BTreeSet<&'static str>>) {
                    match v {
                        Value::Object(m) => {
                            for (k, x) in m {
                                if k.contains("repl") {
                                    out.entry(k.clone()).or_default().insert(match x { Value::Null => "null", Value::Object(_) => "object", Value::String(_) => "string", Value::Array(_) => "array", _ => "other" });
                                }
                                keys(x, out);
                            }
                        }
                        Value::Array(a) => a.iter().for_each(|x| keys(x, out)),
                        _ => {}
                    }
                }
                let mut found = Default::default();
                keys(&v, &mut found);
                println!("{found:?}");
                let txt = v.to_string();
                println!("chat: {} bytes, mentions replied_to_message: {}", txt.len(), txt.matches("replied_to_message").count());
                fn walk(v: &Value) -> Option<Value> {
                    match v {
                        Value::Object(m) => m.get("replied_to_message").filter(|r| r.is_object()).cloned().or_else(|| m.values().find_map(walk)),
                        Value::Array(a) => a.iter().find_map(walk),
                        _ => None,
                    }
                }
                if let Some(r) = walk(&v) {
                    print_shape(&r, 0, 2);
                    return;
                }
            }
            println!("no replies found");
            return;
        }
        // Your stories archive: structure only.
        // Which archived story frames are videos, and whether the story query hands their file.
        "story-video" => {
            let days = c.story_archive_days(6).unwrap_or_default();
            for d in &days {
                let t = c.story_reel(d);
                if let Ok(v) = c.story_reel_raw(d) {
                    for it in v["data"]["xdt_api__v1__feed__reels_media"]["reels_media"][0]["items"].as_array().into_iter().flatten() {
                        let keys: Vec<&String> = it.as_object().map(|o| o.keys().filter(|k| k.contains("video") || k.contains("media_type") || k.contains("audio")).collect()).unwrap_or_default();
                        println!("{d}: media_type {} video_versions {} keys {keys:?}", it["media_type"], it["video_versions"].to_string().chars().take(80).collect::<String>());
                    }
                }
                drop(t);
            }
            return;
        }
        // What a notification about a post carries to find that post (keys only, no values).
        "activity-media" => {
            if let Ok(v) = c.activity_raw() {
                for key in ["new_stories", "old_stories"] {
                    for n in v["data"]["xdt_activity_inbox"][key].as_array().into_iter().flatten().filter(|n| !n["args"]["media"].is_null()).take(4) {
                        let m = &n["args"]["media"][0];
                        let keys: Vec<&String> = m.as_object().map(|o| o.keys().collect()).unwrap_or_default();
                        let args: Vec<&String> = n["args"].as_object().map(|o| o.keys().collect()).unwrap_or_default();
                        let _ = (keys, args);
                        // Parameter names only, values masked to their shape.
                        let dest = n["args"]["destination"].as_str().unwrap_or("").to_owned();
                        let masked: String = dest.chars().map(|ch| if ch.is_ascii_digit() { '9' } else { ch }).collect();
                        println!("media {} | destination {masked}", n["args"]["media"].to_string().chars().map(|ch| if ch.is_ascii_digit() { '9' } else { ch }).take(200).collect::<String>());
                    }
                }
            }
            return;
        }
        // Where chats keep nicknames, and what the nickname's eimu_id matches (values masked).
        "nicknames" => {
            let mask = |v: &Value| v.to_string().chars().map(|ch| if ch.is_ascii_alphanumeric() { 'x' } else { ch }).collect::<String>();
            if let Ok(v) = c.inbox_raw() {
                let s = v.to_string();
                println!("inbox mentions nicknames: {}", s.contains("\"nicknames\""));
                fn find<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
                    match v {
                        Value::Object(o) => {
                            for (k, x) in o {
                                if k == key { out.push(x) } else { find(x, key, out) }
                            }
                        }
                        Value::Array(a) => a.iter().for_each(|x| find(x, key, out)),
                        _ => {}
                    }
                }
                let mut hits = Vec::new();
                find(&v, "nicknames", &mut hits);
                for h in hits.iter().filter(|h| h.as_array().is_some_and(|a| !a.is_empty())).take(3) {
                    println!("nicknames {}", mask(h).chars().take(200).collect::<String>());
                }
                // A thread object's keys, to see participants and their ids.
                let mut threads = Vec::new();
                find(&v, "thread_key", &mut threads);
                let mut users = Vec::new();
                find(&v, "users", &mut users);
                if let Some(u) = users.iter().find_map(|u| u.as_array().and_then(|a| a.first())) {
                    println!("user keys {:?}", u.as_object().map(|o| o.keys().collect::<Vec<_>>()));
                }
                let mut eimu = Vec::new();
                find(&v, "eimu_id", &mut eimu);
                println!("eimu_id occurrences {}", eimu.len());
                let mut iid = Vec::new();
                find(&v, "interop_messaging_user_fbid", &mut iid);
                println!("interop_messaging_user_fbid occurrences {}", iid.len());
                if let (Some(n), true) = (hits.iter().find_map(|h| h.as_array().and_then(|a| a.first())), true) {
                    let e = n["eimu_id"].to_string();
                    for key in ["interop_messaging_user_fbid", "id", "pk", "fbid", "igid", "user_id"] {
                        let mut f = Vec::new();
                        find(&v, key, &mut f);
                        println!("eimu matches {key}: {}", f.iter().filter(|x| x.to_string() == e).count());
                    }
                }
            }
            return;
        }
        // Does the liked-posts feed answer a web session? Status and keys only.
        "liked-shape" => {
            for path in ["/api/v1/feed/liked/", "/api/v1/feed/liked/?max_id="] {
                match net.api_get(path).recv().unwrap() {
                    Ok(r) => {
                        let v: Value = serde_json::from_str(&r.body).unwrap_or_default();
                        let keys: Vec<&String> = v.as_object().map(|o| o.keys().collect()).unwrap_or_default();
                        println!("{path}: {} len {} keys {keys:?} items {}", r.status, r.body.len(), v["items"].as_array().map_or(0, |a| a.len()));
                    }
                    Err(e) => println!("{path}: err {e}"),
                }
            }
            return;
        }
        // What the "Your activity → Likes" Bloks answer holds: media ids and image URLs, counted.
        "liked-bloks" => {
            match c.liked_raw() {
                Ok(v) => {
                    let s = v.to_string();
                    let ids: std::collections::BTreeSet<&str> = s.match_indices("_").filter_map(|(i, _)| {
                        let l = s[..i].rfind(|ch: char| !ch.is_ascii_digit()).map_or(0, |p| p + 1);
                        let r = s[i + 1..].find(|ch: char| !ch.is_ascii_digit()).map_or(s.len(), |p| i + 1 + p);
                        (i - l >= 15 && r - i - 1 >= 5).then(|| &s[l..r])
                    }).collect();
                    println!("bytes {} top keys {:?}", s.len(), v.as_object().map(|o| o.keys().collect::<Vec<_>>()));
                    if let Ok(path) = std::env::var("LUMEN_DUMP") {
                        let _ = std::fs::write(path, &s);
                    }
                    println!("media-like ids {} e.g. shape {:?}", ids.len(), ids.iter().next().map(|x| x.len()));
                    println!("cdn urls {}", s.matches("cdninstagram.com").count() + s.matches("fbcdn.net").count());
                    for k in ["media_id", "\\\"pk\\\"", "thumbnail", "image_url", "uri", "liked_next", "cursor", "comment"] {
                        println!("  {k}: {}", s.matches(k).count());
                    }
                }
                Err(e) => println!("error: {e}"),
            }
            return;
        }
        "comments-dump" => {
            match c.activity_screen_raw("comments_screen") {
                Ok(v) => {
                    let _ = std::fs::write(std::env::var("LUMEN_DUMP").unwrap_or("target/c.json".into()), v.to_string());
                    println!("ok {} bytes", v.to_string().len());
                }
                Err(e) => println!("error: {e}"),
            }
            return;
        }
        "archive-shape" => {
            match c.story_archive_raw(None) {
                Ok(v) => {
                    println!("max_id={} more={}", v["max_id"], v["more_available"]);
                    let id = v["items"][0]["id"].as_str().unwrap_or_default().to_owned();
                    match c.story_reel(&id) {
                        Ok(ps) => ps.iter().for_each(|p| println!("{id}: pk {} id {} img {}", p.pk, p.id, p.image.is_some())),
                        Err(e) => println!("reel error: {e}"),
                    }
                }
                Err(e) => println!("error: {e}"),
            }
            return;
        }
        // The reposts answer's structure only (keys, no values), to find its paging cursor.
        "reposts-shape" => {
            match c.reposts_raw(&me, None) {
                Ok(v) => print_shape(&v, 0, 7),
                Err(e) => println!("error: {e}"),
            }
            return;
        }
        // The next-page query answers (an empty cursor gives the first page again).
        "reposts-more" => {
            let v = c.call(net::api::REPOSTS_MORE, &serde_json::json!({ "id": me, "max_id": null, "__relay_internal__pv__PolarisSEOIsCrawlerrelayprovider": false, "__relay_internal__pv__PolarisShortDramaEnabledrelayprovider": false }));
            match v {
                Ok(v) => {
                    let tl = &v["data"]["fetch__XDTUserDict"]["user_reposts_timeline"];
                    println!("refetch ok: {} items, more {:?}, cursor present {}", tl["repost_grid_items"].as_array().map_or(0, |a| a.len()), tl["repost_more_available"], !tl["repost_next_max_id"].is_null());
                    if tl.is_null() { print_shape(&v, 0, 3) }
                }
                Err(e) => println!("error: {e}"),
            }
            return;
        }
        "reposts" => {
            let v = Ok(Value::Null);
            println!("parsed: {:?}", c.reposts(&me).map(|p| p.len()));
            v
        }
        // Reaction log entries in the inbox: their shape, plus only the emoji / non-letter parts of
        // any text (names and words stay hidden).
        "reaction-logs" => {
            let v = c.inbox_raw().unwrap_or(Value::Null);
            fn walk(v: &Value, n: &mut usize) {
                match v {
                    Value::Object(m) => {
                        if m.get("content_type").and_then(Value::as_str).is_some_and(|t| t.contains("LOG")) && *n < 4 {
                            *n += 1;
                            println!("--- {} ---", m["content_type"]);
                            print_shape(v, 0, 5);
                            let text = v.to_string();
                            let marks: String = text.chars().filter(|c| !c.is_ascii()).collect();
                            println!("non-ascii in node: {marks:?}");
                            const KEEP: [&str; 12] = ["reacted", "liked", "to", "your", "a", "message", "you", "their", "Reacted", "Liked", "You", "loved"];
                            let snip = m.get("igd_snippet").and_then(Value::as_str).unwrap_or("");
                            let masked: Vec<&str> = snip.split(' ').map(|w| if KEEP.contains(&w) { w } else { "*" }).collect();
                            println!("snippet: {}", masked.join(" "));
                        }
                        m.values().for_each(|x| walk(x, n));
                    }
                    Value::Array(a) => a.iter().for_each(|x| walk(x, n)),
                    _ => {}
                }
            }
            walk(&v, &mut 0);
            Ok(Value::Null)
        }
        // Which session markers the home page HTML still carries (presence only).
        "home-markers" => {
            let r = net.request(net::Method::Get, "/", None, &[("accept", "text/html")]).recv().unwrap().unwrap();
            println!("status {} len {}", r.status, r.body.len());
            if let Some(i) = r.body.find("PolarisViewer") { let seg: String = r.body[i..].chars().take(400).collect(); let shape: String = seg.chars().map(|c| if c.is_alphanumeric() { 'x' } else { c }).collect(); println!("SHAPE {shape}"); let keys: Vec<&str> = seg.split('"').skip(1).step_by(2).filter(|k| k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).take(12).collect(); println!("KEYS {keys:?}"); }
            println!("parsed username: {}", net::session::Tokens::parse(&r.body).is_some_and(|t| t.username.is_some()));
            for m in ["PolarisViewer", "\"username\":\"", "DTSGInitialData", "LSD", "USER_ID", "IGDMqttWebDeviceID", "profile_pic_url", "\"viewer\"", "XIGSharedData", "CurrentUserInitialData"] { println!("{m}: {}", r.body.matches(m).count()); }
            Ok(Value::Null)
        }
        // Feed paging: per page, edges / parsed posts / node kinds and whether a next page exists (no content).
        "feed-pages" => {
            let mut after: Option<String> = None;
            for i in 0..8 {
                let Ok(v) = c.feed_raw(after.as_deref()) else { println!("page {i}: error"); break };
                let conn = &v["data"]["xdt_api__v1__feed__timeline__connection"];
                let edges = conn["edges"].as_array().cloned().unwrap_or_default();
                let mut kinds: std::collections::BTreeMap<String, usize> = Default::default();
                for e in &edges { let n = &e["node"]; let k: Vec<&String> = n.as_object().map(|m| m.iter().filter(|(_, x)| !x.is_null()).map(|(k, _)| k).collect()).unwrap_or_default(); *kinds.entry(format!("{k:?}")).or_default() += 1; }
                let parsed = net::api::parse_feed(&v);
                if let Some(e) = edges.iter().find(|e| e["node"]["end_of_feed_demarcator"].is_object()) { println!("DEMARCATOR {}", serde_json::to_string(&e["node"]["end_of_feed_demarcator"]).unwrap_or_default().chars().take(3000).collect::<String>()); }
                println!("page {i}: {} edges, {} posts, next={} has_next={:?} kinds={kinds:?}", edges.len(), parsed.items.len(), parsed.next_cursor.is_some(), conn["page_info"]["has_next_page"]);
                after = parsed.next_cursor;
                if after.is_none() { break; }
            }
            Ok(Value::Null)
        }
        // Group chat senders: how many nodes carry sender details, and which sender/thread fields exist (names only).
        "group-senders" => c.inbox().map(|p| {
            let Some(t) = p.items.iter().find(|t| t.is_group) else { return Value::Null };
            let Ok(v) = c.call(net::api::THREAD_MESSAGES, &serde_json::json!({ "id": t.id, "first": 40, "__relay_internal__pv__IGDInitialMessagePageCountrelayprovider": 20 })) else { return Value::Null };
            fn find<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
                match v { Value::Object(m) => m.get(key).or_else(|| m.values().find_map(|x| find(x, key))), Value::Array(a) => a.iter().find_map(|x| find(x, key)), _ => None }
            }
            let edges = find(&v, "slide_messages").and_then(|c| c["edges"].as_array()).cloned().unwrap_or_default();
            let named = edges.iter().filter(|e| e["node"]["sender"]["user_dict"]["username"].as_str().is_some_and(|u| !u.is_empty())).count();
            println!("{} messages, {named} with sender.user_dict.username, members in inbox: {}", edges.len(), t.usernames.len());
            let mut ks = std::collections::BTreeSet::new();
            for e in &edges { if let Some(m) = e["node"]["sender"].as_object() { for (k, x) in m { ks.insert(format!("sender.{k}{}", if x.is_null() { "=null" } else { "" })); if let Some(mm) = x.as_object() { for kk in mm.keys() { ks.insert(format!("sender.{k}.{kk}")); } } } } }
            for k in &ks { println!("{k}"); }
            let fb = edges.iter().map(|e| e["node"]["sender_fbid"].as_str().unwrap_or("")).collect::<std::collections::BTreeSet<_>>().len();
            println!("distinct sender_fbid: {fb}");
            let un = edges.iter().map(|e| e["node"]["sender"]["user_dict"]["username"].as_str().unwrap_or("")).collect::<std::collections::BTreeSet<_>>().len();
            let nm = edges.iter().map(|e| e["node"]["sender"]["name"].as_str().unwrap_or("")).collect::<std::collections::BTreeSet<_>>().len();
            let mf = edges.iter().map(|e| e["node"]["sender"]["user_dict"]["interop_messaging_user_fbid"].as_str().unwrap_or("")).collect::<std::collections::BTreeSet<_>>().len();
            let same = edges.iter().filter(|e| e["node"]["sender_fbid"] == e["node"]["sender"]["user_dict"]["interop_messaging_user_fbid"]).count();
            for e in &edges { let n = &e["node"]; println!("  {} {:?} {:?} reply={}", n["timestamp_ms"], n["sender"]["name"].as_str(), n["sender"]["user_dict"]["username"].as_str(), n["replied_to_message"].is_object() || n["reply_to"].is_object()); }
            println!("distinct usernames {un}, names {nm}, user fbids {mf}, sender_fbid==user fbid in {same}; title={:?} first id={}", t.title.len(), t.id.len());
            if let Some(e) = edges.iter().find(|e| e["node"]["replied_to_message"].is_object()) { println!("replied_to_message:"); print_shape(&e["node"]["replied_to_message"], 2, 4); }
            if let Some(e) = edges.iter().find(|e| e["node"]["reply_to"].is_object()) { println!("reply_to:"); print_shape(&e["node"]["reply_to"], 2, 4); }
            for key in ["participants", "users", "members", "thread_participants", "igd_thread_participants", "slide_thread_participants"] { if let Some(x) = find(&v, key) { println!("found {key}"); print_shape(x, 2, 3); } }
            Value::Null
        }),
        // Field names / __typename values only (no content): which kinds of DM nodes exist.
        "msg-shape" => c.inbox().map(|p| {
            fn keys(v: &Value, path: &str, depth: usize, out: &mut std::collections::BTreeSet<String>) {
                if let Value::Object(m) = v {
                    for (k, x) in m {
                        if x.is_null() || x == &Value::Bool(false) || x.as_array().is_some_and(|a| a.is_empty()) { continue; }
                        let here = format!("{path}.{k}");
                        if k == "__typename" || k == "content_type" || k == "message_type" || k == "xma_layout_type" || k == "media_type" || k == "item_type" {
                            out.insert(format!("{here}={}", x.as_str().map(str::to_owned).unwrap_or_else(|| x.to_string())));
                        } else {
                            out.insert(here.clone());
                        }
                        if depth > 0 { keys(x, &here, depth - 1, out); }
                        if let Some(first) = x.as_array().and_then(|a| a.first()) { if depth > 0 { keys(first, &format!("{here}[]"), depth - 1, out); } }
                    }
                }
            }
            let mut kinds: std::collections::BTreeMap<String, usize> = Default::default();
            let mut all: std::collections::BTreeSet<String> = Default::default();
            for t in p.items.iter().take(15) {
                let Ok(v) = c.call(net::api::THREAD_MESSAGES, &serde_json::json!({ "id": t.id, "first": 40, "__relay_internal__pv__IGDInitialMessagePageCountrelayprovider": 20 })) else { continue };
                fn find<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
                    match v { Value::Object(m) => m.get(key).or_else(|| m.values().find_map(|x| find(x, key))), Value::Array(a) => a.iter().find_map(|x| find(x, key)), _ => None }
                }
                for e in find(&v, "slide_messages").and_then(|c| c["edges"].as_array()).into_iter().flatten() {
                    let mut k = std::collections::BTreeSet::new();
                    keys(&e["node"], "", 4, &mut k);
                    let sig: Vec<&String> = k.iter().filter(|x| x.contains('=')).collect();
                    *kinds.entry(format!("{sig:?}")).or_default() += 1;
                    all.extend(k);
                }
            }
            for (k, n) in &kinds { println!("{n:>4}  {k}"); }
            println!("--- all fields");
            for k in &all { println!("{k}"); }
            Value::Null
        }),
        // Counts only (no text): duplicate message ids / timestamps and sender matching, per thread.
        "msg-dups" => c.inbox().map(|p| {
            let rows: Vec<_> = p.items.iter().take(5).map(|t| {
                let m = c.messages(&t.id).unwrap_or_default();
                let ids: std::collections::HashSet<_> = m.iter().map(|x| x.id.clone()).collect();
                let keys: std::collections::HashSet<_> = m.iter().map(|x| (x.sender_fbid.clone(), x.timestamp_ms, x.text.clone())).collect();
                serde_json::json!({ "total": m.len(), "unique_ids": ids.len(), "unique_sender_time_text": keys.len(), "mine": m.iter().filter(|x| x.sender_fbid == t.viewer_fbid).count(), "viewer_set": !t.viewer_fbid.is_empty() })
            }).collect();
            println!("{}", serde_json::json!(rows)); Value::Null
        }),
        // Errors of each read path, to spot stale query ids (no values printed).
        "health" => c.feed(None).map(|p| {
            let post = p.items.iter().find(|x| x.comment_count > 0).or(p.items.first()).cloned();
            let comments = post.as_ref().map(|x| c.comments(&x.pk).map(|v| format!("{} (post says {})", v.len(), x.comment_count)));
            let author = post.as_ref().map(|x| x.username.clone()).unwrap_or_default();
            let report = serde_json::json!({
                "feed_posts": p.items.len(),
                "comments": format!("{comments:?}"),
                "user_posts": format!("{:?}", c.user_posts(&author, None).map(|pg| pg.items.len())),
                "profile": format!("{:?}", post.as_ref().map(|x| c.profile(&x.user_id).map(|pr| pr.posts))),
                "story_tray": format!("{:?}", c.story_tray().map(|t| t.len())),
                "suggested": format!("{:?}", c.suggested(5).map(|t| t.len())),
                "activity": format!("{:?}", c.activity().map(|t| t.len())),
            });
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
            serde_json::Value::Null
        }),
        // Which queries a page preloads (names + doc ids only).
        "preloads" => {
            let path = std::env::args().nth(2).unwrap_or_else(|| "/".into());
            match c.net().request(net::Method::Get, &path, None, &[("accept", "text/html")]).recv() {
                Ok(Ok(r)) => {
                    let mut seen = std::collections::BTreeSet::new();
                    for part in r.body.split("\"preloaderID\":\"adp_").skip(1) {
                        let name = part.split("RelayPreloader_").next().unwrap_or("");
                        let id = part.split("\"queryID\":\"").nth(1).and_then(|x| x.split('"').next()).unwrap_or("");
                        if seen.insert(name.to_owned()) {
                            println!("{name} {id}");
                        }
                    }
                    println!("HTTP {} ({} bytes)", r.status, r.body.len());
                    Ok(serde_json::Value::Null)
                }
                Ok(Err(e)) => Err(e),
                Err(_) => Err("network thread gone".into()),
            }
        }
        // Provided-variable names/booleans the live page preloads the feed with (no other values).
        "feed-flags" => c.tokens().map(|t| {
            if let Some((doc, v)) = t.preloaded("PolarisFeedTimelineRootV2Query") {
                println!("doc {doc}");
                for (k, x) in v.as_object().into_iter().flatten().filter(|(k, _)| k.starts_with("__relay")) {
                    println!("{k} = {x}");
                }
            }
            serde_json::Value::Null
        }),
        // Which provided-variable value makes 9mice's posts load (read-only, one request per flip).
        "flag-probe" => {
            let flags = ["PolarisMultiCaptionCarouselEnabled", "PolarisProductTagIndicatorEnabled", "PolarisReelsRecoDebugOverlayEnabled", "PolarisSEOIsCrawler", "PolarisShortDramaEnabled", "PolarisThreadsStyleCommentsEnabled"];
            let base = [true, false, false, false, true, false];
            let vars = |flip: Option<usize>| {
                let mut v = serde_json::json!({
                    "data": { "count": 12, "include_reel_media_seen_timestamp": true, "include_relationship_info": true, "latest_besties_reel_media": true, "latest_reel_media": true },
                    "username": "9mice",
                });
                for (i, f) in flags.iter().enumerate() {
                    v[format!("__relay_internal__pv__{f}relayprovider")] = (base[i] ^ (flip == Some(i))).into();
                }
                v
            };
            for flip in std::iter::once(None).chain((0..flags.len()).map(Some)) {
                let r = c.call(net::api::PROFILE_POSTS, &vars(flip));
                println!("{:<40} {}", flip.map_or("baseline", |i| flags[i]), match r { Ok(_) => "OK".to_owned(), Err(e) => e.chars().take(60).collect() });
            }
            Ok(serde_json::Value::Null)
        }
        // Find current doc ids for our operations in the JS bundles the live pages link to.
        // Which page's bundles carry an operation's $Parameters, and which provided variables it lists.
        // Args: <op> <page path>…  (Instagram's public JS only; prints variable names.)
        "find-params" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            let op = args[0].clone();
            for path in &args[1..] {
                let Ok(Ok(r)) = c.net().request(net::Method::Get, path, None, &[("accept", "text/html")]).recv() else { continue };
                let urls = net::docids::bundle_urls(&r.body);
                let mut hit = None;
                for u in &urls {
                    if let Ok(bytes) = net::cdn::get(u) {
                        let text = String::from_utf8_lossy(&bytes);
                        for (j, _) in text.match_indices(op.as_str()) {
                            let start = text[..j].rfind("__d(\"").unwrap_or(0);
                            let module: String = text[start + 5..].chars().take_while(|ch| *ch != '"').collect();
                            let end = text[j..].find("__d(\"").map_or(text.len(), |e| j + e);
                            let pv: std::collections::BTreeSet<&str> = text[start..end].split("__relay_internal__pv__").skip(1).filter_map(|x| x.split("relayprovider").next()).collect();
                            println!("  {module}  pv={pv:?}");
                        }
                        if let Some(i) = text.find(&format!("__d(\"{op}$Parameters\"")) {
                            let end = text[i + 4..].find("__d(\"").map_or(text.len(), |e| i + 4 + e);
                            let mut names: Vec<String> = text[i..end].split("__relay_internal__pv__").skip(1).filter_map(|x| x.split("relayprovider").next()).map(str::to_owned).collect();
                            names.dedup();
                            hit = Some(names);
                            break;
                        }
                    }
                }
                println!("{path}: {} bundles, params: {hit:?}", urls.len());
            }
            Ok(serde_json::Value::Null)
        }
        // Field names (and string-or-not) of the inbox's newest-message nodes; no values.
        "inbox-node" => c.inbox_raw().map(|v| {
            let e = &v["data"]["get_slide_mailbox_for_iris_subscription"]["threads_by_folder"]["edges"][0]["node"]["as_ig_direct_thread"]["slide_messages"]["edges"][0]["node"];
            for (k, x) in e.as_object().into_iter().flatten() {
                let kind = match x { Value::Null => "null", Value::String(_) => "str", Value::Number(_) => "num", Value::Bool(_) => "bool", Value::Array(_) => "arr", Value::Object(_) => "obj" };
                println!("{k}: {kind}");
            }
            Value::Null
        }),
        // Relay operations and REST paths in a page's bundles whose name contains any of the words.
        // Args: <page path> <word>…  (Instagram's public JS only.)
        "list-ops" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            let Ok(Ok(r)) = c.net().request(net::Method::Get, &args[0], None, &[("accept", "text/html")]).recv() else { return };
            let words: Vec<String> = args[1..].iter().map(|w| w.to_lowercase()).collect();
            let mut found = std::collections::BTreeSet::new();
            for u in net::docids::bundle_urls(&r.body) {
                let Ok(bytes) = net::cdn::get(&u) else { continue };
                let text = String::from_utf8_lossy(&bytes);
                for part in text.split("__d(\"").skip(1) {
                    let name: String = part.chars().take_while(|ch| *ch != '"').collect();
                    if let Some(op) = name.strip_suffix("_instagramRelayOperation") {
                        if words.iter().any(|w| op.to_lowercase().contains(w.as_str())) {
                            let id: String = part.split("exports=\"").nth(1).map(|x| x.chars().take_while(|ch| ch.is_ascii_digit()).collect()).unwrap_or_default();
                            found.insert(format!("op   {op} {id}"));
                        }
                    }
                }
                for part in text.split("\"/api/v1/").skip(1) {
                    let path: String = part.chars().take_while(|ch| *ch != '"').collect();
                    if path.len() < 120 && words.iter().any(|w| path.to_lowercase().contains(w.as_str())) {
                        found.insert(format!("rest /api/v1/{path}"));
                    }
                }
            }
            for f in &found { println!("{f}"); }
            Ok(serde_json::Value::Null)
        }
        // GET a read-only REST path; prints status and the response's shape (no values).
        "rest-shape" => {
            let path = std::env::args().nth(2).unwrap_or_default();
            match c.net().api_get(&path).recv() {
                Ok(Ok(r)) => {
                    println!("HTTP {}", r.status);
                    serde_json::from_str::<Value>(&r.body).map_err(|_| format!("non-JSON ({} bytes)", r.body.len()))
                }
                Ok(Err(e)) => Err(e),
                Err(_) => Err("network thread gone".into()),
            }
        }
        // Print an operation's `.graphql` module (Instagram's public JS), trimmed. Args: <page> <op>
        "op-module" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            let Ok(Ok(r)) = c.net().request(net::Method::Get, &args[0], None, &[("accept", "text/html")]).recv() else { return };
            for u in net::docids::bundle_urls(&r.body) {
                let Ok(bytes) = net::cdn::get(&u) else { continue };
                let text = String::from_utf8_lossy(&bytes);
                if let Some(i) = text.find(&format!("__d(\"{}.graphql\"", args[1])) {
                    let end = text[i + 4..].find("__d(\"").map_or(text.len(), |e| i + 4 + e);
                    println!("{}", &text[i..end.min(i + 3500)]);
                    break;
                }
            }
            Ok(serde_json::Value::Null)
        }
        // Notes tray probe: item counts and field names only.
        "notes-probe" => c.inbox().map(|p| {
            let op: net::api::Op = ("PolarisProfileNoteBubbleQuery", "29225111580494134", false);
            let partner = p.items.iter().find_map(|t| t.user_ids.first().cloned()).unwrap_or_default();
            for (label, uid) in [("null", Value::Null), ("me", Value::String("80949865098".into())), ("partner", Value::String(partner))] {
                match c.call(op, &serde_json::json!({ "user_id": uid })) {
                    Ok(v) => {
                        let items = v["data"]["xdt_get_inbox_tray_items"]["inbox_tray_items"].as_array().cloned().unwrap_or_default();
                        let with_note = items.iter().filter(|i| !i["note_dict"].is_null()).count();
                        println!("{label}: {} items, {with_note} with note_dict, errors={}", items.len(), v["errors"].is_array());
                        if let Some(i) = items.iter().find(|i| !i["note_dict"].is_null()) {
                            print_shape(&i["note_dict"], 2, 2);
                        }
                    }
                    Err(e) => println!("{label}: {e}"),
                }
            }
            Value::Null
        }),
        // Variables (LocalArgument names), provided variables and root fields of operations. Args: <page> <op>…
        "op-vars" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            let r = match c.net().request(net::Method::Get, &args[0], None, &[("accept", "text/html")]).recv() { Ok(Ok(r)) => r, e => { println!("page request failed: {e:?}"); return } };
            println!("page {} bytes, {} bundles", r.body.len(), net::docids::bundle_urls(&r.body).len());
            let mut left: Vec<String> = args[1..].to_vec();
            for u in net::docids::bundle_urls(&r.body) {
                if left.is_empty() { break; }
                let Ok(bytes) = net::cdn::get(&u) else { continue };
                let text = String::from_utf8_lossy(&bytes);
                left.retain(|op| {
                    let Some(i) = text.find(&format!("__d(\"{op}.graphql\"")) else { return true };
                    let end = text[i + 4..].find("__d(\"").map_or(text.len(), |e| i + 4 + e);
                    let m = &text[i..end];
                    let mut vars: Vec<&str> = m.split("kind:\"LocalArgument\",name:\"").skip(1).filter_map(|x| x.split('"').next()).collect();
                    vars.sort(); vars.dedup();
                    let pv: std::collections::BTreeSet<&str> = m.split("__relay_internal__pv__").skip(1).filter_map(|x| x.split("relayprovider").next()).collect();
                    let op_part = m.split("operation:{").nth(1).unwrap_or("");
                    let roots: Vec<&str> = op_part.split("kind:\"LinkedField\",name:\"").skip(1).filter_map(|x| x.split('"').next()).take(4).collect();
                    let doc: String = text.split(&format!("__d(\"{op}_instagramRelayOperation\"")).nth(1).and_then(|x| x.split("exports=\"").nth(1)).map(|x| x.chars().take_while(|c| c.is_ascii_digit()).collect()).unwrap_or_default();
                    println!("{op} doc={doc}
  vars={vars:?}
  pv={pv:?}
  roots={roots:?}");
                    false
                });
            }
            for op in left { println!("{op}: not in these bundles"); }
            Ok(serde_json::Value::Null)
        }
        // Print modules whose name is given (Instagram's public JS), each trimmed to 2500 chars. Args: <page> <module>…
        "module" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            let Ok(Ok(r)) = c.net().request(net::Method::Get, &args[0], None, &[("accept", "text/html")]).recv() else { return };
            let mut left: Vec<String> = args[1..].to_vec();
            for u in net::docids::bundle_urls(&r.body) {
                if left.is_empty() { break; }
                let Ok(bytes) = net::cdn::get(&u) else { continue };
                let text = String::from_utf8_lossy(&bytes);
                left.retain(|name| {
                    let Some(i) = text.find(&format!("__d(\"{name}\"")) else { return true };
                    let end = text[i + 4..].find("__d(\"").map_or(text.len(), |e| i + 4 + e);
                    let m: String = text[i..end].chars().take(std::env::var("MODLEN").ok().and_then(|v| v.parse().ok()).unwrap_or(2500)).collect();
                    println!("===== {name}
{m}
");
                    false
                });
            }
            for name in left { println!("===== {name}: not found"); }
            Ok(serde_json::Value::Null)
        }
        // Run one read-only query and print its shape. Args: <op name> <doc id> <variables JSON>
        "call-shape" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            let (name, doc): (&'static str, &'static str) = (Box::leak(args[0].clone().into_boxed_str()), Box::leak(args[1].clone().into_boxed_str()));
            assert!(name.ends_with("Query"), "queries only");
            let vars: Value = serde_json::from_str(&args[2]).expect("variables JSON");
            c.call((name, doc, false), &vars)
        }
        // Counts only: activity rows with a follow button, and how many carry a user id.
        "activity-ids" => c.activity().map(|rows| {
            let follow: Vec<_> = rows.iter().filter(|r| r.following.is_some()).collect();
            println!("rows {}  follow-rows {}  follow-rows-with-id {}", rows.len(), follow.len(), follow.iter().filter(|r| !r.user_id.is_empty()).count());
            Value::Null
        }),
        // Per non-text DM kind: field names of `content` (2 levels) and URL hosts. No values.
        "dm-kinds" => c.inbox().map(|p| {
            fn keys(v: &Value, path: &str, depth: usize, out: &mut std::collections::BTreeSet<String>) {
                if let Value::Object(m) = v {
                    for (k, x) in m {
                        if x.is_null() || x.as_array().is_some_and(|a| a.is_empty()) { continue; }
                        let here = format!("{path}.{k}");
                        if let Some(u) = x.as_str().filter(|u| u.starts_with("https://")) {
                            out.insert(format!("{here} host={}", u[8..].split('/').next().unwrap_or("")));
                        } else if k == "__typename" || k.ends_with("_type") || k.contains("view_mode") || k == "is_ephemeral" {
                            out.insert(format!("{here}={}", x.as_str().map(str::to_owned).unwrap_or_else(|| x.to_string())));
                        } else {
                            out.insert(here.clone());
                        }
                        if depth > 0 {
                            keys(x, &here, depth - 1, out);
                            if let Some(f) = x.as_array().and_then(|a| a.first()) { keys(f, &format!("{here}[]"), depth - 1, out); }
                        }
                    }
                }
            }
            let mut kinds: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> = Default::default();
            for t in &p.items {
                let v = match c.call(net::api::THREAD_MESSAGES, &serde_json::json!({ "id": t.id, "first": 60 })) { Ok(v) => v, Err(e) => { println!("err: {e}"); continue } };
                fn find<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
                    match v { Value::Object(m) => m.get(key).or_else(|| m.values().find_map(|x| find(x, key))), Value::Array(a) => a.iter().find_map(|x| find(x, key)), _ => None }
                }
                for e in find(&v, "slide_messages").and_then(|c| c["edges"].as_array()).into_iter().flatten() {
                    let n = &e["node"];
                    let kind = format!("{} / {}", n["content_type"].as_str().unwrap_or("?"), n["content"]["__typename"].as_str().unwrap_or("?"));
                    if kind.starts_with("TEXT") { continue; }
                    let mut k = std::collections::BTreeSet::new();
                    keys(&n["content"], "content", 3, &mut k);
                    kinds.entry(kind).or_default().extend(k);
                }
            }
            for (kind, k) in &kinds {
                println!("=== {kind}");
                for x in k { println!("  {x}"); }
            }
            Value::Null
        }),
        // Ask the bootloader where lazily loaded modules live, then print their `.graphql` arguments.
        // Args: <module>…   (Instagram's public JS only.)
        "lazy-vars" => {
            let mods: Vec<String> = std::env::args().skip(2).collect();
            let q = mods.iter().map(|m| format!("{m}.graphql")).collect::<Vec<_>>().join(",");
            let t = c.tokens().expect("tokens");
            let enc = |v: &str| v.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
            let path = format!("/ajax/bootloader-endpoint/?modules={}&__a=1&__d=www&__user=0&__comet_req=7&fb_dtsg={}&lsd={}&jazoest={}", enc(&q), enc(&t.fb_dtsg), enc(&t.lsd), t.jazoest());
            let r = c.net().request(net::Method::Get, &path, None, &[("x-ig-app-id", net::IG_APP_ID), ("x-fb-lsd", t.lsd.as_str())]).recv();
            let body = match r { Ok(Ok(r)) => { println!("HTTP {}", r.status); r.body } , _ => String::new() };
            if std::env::var("PEEK").is_ok() { println!("{}", body.chars().take(900).collect::<String>()); }
            let body = body.replace("\\/", "/");
            let mut urls: Vec<String> = body.split("https://static.cdninstagram.com/rsrc.php").skip(1).map(|t| format!("https://static.cdninstagram.com/rsrc.php{}", t.chars().take_while(|ch| *ch != '"' && *ch != '\\').collect::<String>())).filter(|u| u.ends_with(".js")).collect();
            urls.sort(); urls.dedup();
            println!("{} scripts", urls.len());
            for u in &urls {
                let Ok(bytes) = net::cdn::get(u) else { continue };
                let text = String::from_utf8_lossy(&bytes);
                for m in &mods {
                    if let Some(i) = text.find(&format!("__d(\"{m}.graphql\"")) {
                        let end = text[i + 4..].find("__d(\"").map_or(text.len(), |e| i + 4 + e);
                        let md = &text[i..end];
                        let mut vars: Vec<&str> = md.split("kind:\"LocalArgument\",name:\"").skip(1).filter_map(|x| x.split('"').next()).collect();
                        vars.sort(); vars.dedup();
                        let names: std::collections::BTreeSet<&str> = md.split("name:\"").skip(1).filter_map(|x| x.split('"').next()).filter(|n| n.len() < 40).collect();
                        println!("{m}
  vars={vars:?}
  fields={names:?}");
                    }
                }
            }
            Ok(serde_json::Value::Null)
        }
        // Field names (and URL hosts) of the first GIF result's `animated_info`.
        "gif-keys" => c.call(("IGDComposerRichContentGifsV2Query", "26614196041607789", false), &serde_json::json!({ "search_query": "cat" })).map(|v| {
            let n = &v["data"]["xig_igd_stickers_query"]["sections"]["edges"][0]["node"]["stickers"]["edges"][0]["node"];
            fn walk(v: &Value, p: &str) {
                if let Value::Object(m) = v { for (k, x) in m { let here = format!("{p}.{k}"); match x { Value::String(u) if u.starts_with("https://") => println!("{here} host={}", u[8..].split('/').next().unwrap_or("")), Value::Object(_) => walk(x, &here), _ => println!("{here} ({})", if x.is_number() { "num" } else if x.is_string() { "str" } else { "other" }) } } }
            }
            walk(n, "node");
            Value::Null
        }),
        // Upload only (nothing is sent to anyone): prints whether an attachment id came back.
        "upload-test" => {
            let path = std::env::args().nth(2).expect("image path");
            let bytes = std::fs::read(&path).expect("read image");
            c.upload_attachment(&bytes, "lumen-test.png", "image/png", None).map(|id| {
                println!("attachment id received: {} digits", id.len());
                Value::Null
            })
        }
        // GIF search + first-frame thumbnail of the first result (read-only).
        "gif-thumb" => c.gifs("cat", false).map(|g| {
            println!("{} gifs", g.len());
            if let Some(first) = g.first() {
                match net::capture::thumbnail(&first.mp4_url, 160) {
                    Ok(f) => println!("thumbnail {}x{}, {} bytes", f.width, f.height, f.bgra.len()),
                    Err(e) => println!("thumbnail failed: {e}"),
                }
            }
            Value::Null
        }),
        // Field names / hosts of the first sticker search result (read-only).
        "sticker-keys" => c.call(net::api::STICKERS, &serde_json::json!({ "search_query": std::env::args().nth(2).unwrap_or_else(|| "love".into()) })).map(|v| {
            let secs = v["data"]["xig_igd_stickers_query"]["sections"]["edges"].as_array().cloned().unwrap_or_default();
            println!("{} sections", secs.len());
            for (i, sec) in secs.iter().enumerate().take(4) {
                let st = sec["node"]["stickers"]["edges"].as_array().cloned().unwrap_or_default();
                println!("section {i}: type={} stickers={}", sec["node"]["type"], st.len());
                if let Some(n) = st.first() {
                    fn walk(v: &Value, p: &str) {
                        if let Value::Object(m) = v { for (k, x) in m { let here = format!("{p}.{k}"); match x { Value::String(u) if u.starts_with("https://") => println!("  {here} host={}", u[8..].split('/').next().unwrap_or("")), Value::Object(_) => walk(x, &here), Value::Null => {}, _ => println!("  {here}") } } }
                    }
                    walk(&n["node"], "node");
                }
            }
            Value::Null
        }),
        // Unique snippets after a token in a page's bundles (public JS). Args: <page> <token> <len>
        "grep-js" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            let Ok(Ok(r)) = c.net().request(net::Method::Get, &args[0], None, &[("accept", "text/html")]).recv() else { return };
            let len: usize = args.get(2).and_then(|x| x.parse().ok()).unwrap_or(40);
            let mut hits = std::collections::BTreeSet::new();
            for u in net::docids::bundle_urls(&r.body) {
                let Ok(bytes) = net::cdn::get(&u) else { continue };
                let text = String::from_utf8_lossy(&bytes);
                for (i, _) in text.match_indices(args[1].as_str()) {
                    hits.insert(text[i..].chars().take(len).collect::<String>());
                }
            }
            for h in hits { println!("{h}"); }
            Ok(serde_json::Value::Null)
        }
        // In-chat search shape (read-only) for the first inbox thread; both id kinds tried.
        "thread-search" => c.inbox().map(|p| {
            if let Some(t) = p.items.first() {
                for (label, id) in [("fbid", t.id.clone()), ("key", t.thread_key.clone())] {
                    let path = format!("/api/v1/direct_v2/in_thread_message_search/?id={id}&offset=0&query={}", std::env::var("Q").unwrap_or_else(|_| "e".into()));
                    if let Ok(Ok(r)) = c.net().api_get(&path).recv() {
                        let v: Value = serde_json::from_str(&r.body).unwrap_or(Value::Null);
                        println!("{label}: HTTP {} keys={:?}", r.status, v.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()));
                        println!("results {}", v["in_thread_content_results"].as_array().map_or(0, |a| a.len())); if let Some(first) = v["in_thread_content_results"].get(0) { print_shape(first, 1, 4); }
                    }
                }
            }
            Value::Null
        }),
        // Counts only (read-only).
        "pages" => {
            println!("reels: {:?}", c.reels(None).map(|p| (p.items.len(), p.items.iter().filter(|x| x.video_url.is_some()).count(), p.next_cursor.is_some())));
            println!("explore: {:?}", c.explore(None).map(|p| (p.items.len(), p.next_cursor.is_some())));
            println!("saved: {:?}", c.saved(None).map(|p| p.len()));
            println!("collections: {:?}", c.collections().map(|p| p.len()));
            println!("form keys: {:?}", c.profile_form().map(|v| v.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>())));
            Ok(Value::Null)
        }
        "bundle-ids" => {
            let names = ["PolarisProfilePostsQuery", "PolarisProfilePageContentQuery", "PolarisPostCommentsContainerQuery", "PolarisFeedTimelineRootV2Query", "PolarisStoriesV3ReelPageStandaloneQuery", "PolarisDirectInboxQuery", "IGDMessageListOffMsysQuery", "PolarisActivityFeedStoriesViewQuery", "PolarisSuggestedUserListQuery"];
            let mut urls = std::collections::BTreeSet::new();
            for path in std::env::args().skip(2).collect::<Vec<_>>() {
                let path = path.as_str();
                if let Ok(Ok(r)) = c.net().request(net::Method::Get, path, None, &[("accept", "text/html")]).recv() {
                    // Script URLs appear both plain and JSON-escaped (`https:\/\/…`) in the page.
                    let body = r.body.replace("\\/", "/");
                    for part in body.split("https://static.cdninstagram.com/rsrc.php").skip(1) {
                        let tail: String = part.chars().take_while(|ch| *ch != '"' && *ch != '\'' && *ch != ' ' && *ch != '\\').collect();
                        if tail.ends_with(".js") {
                            urls.insert(format!("https://static.cdninstagram.com/rsrc.php{tail}"));
                        }
                    }
                }
            }
            println!("{} bundle urls", urls.len());
            let mut found = std::collections::BTreeMap::new();
            for u in &urls {
                if let Ok(bytes) = net::cdn::get(u) {
                    let text = String::from_utf8_lossy(&bytes);
                    for n in names {
                        let key = format!("__d(\"{n}_instagramRelayOperation\"");
                        if let Some(i) = text.find(&key) {
                            if let Some(id) = text[i..].split("exports=\"").nth(1).and_then(|x| x.split('"').next()) {
                                found.insert(n, id.to_owned());
                            }
                        }
                    }
                }
            }
            for n in names {
                println!("{n:<44} {}", found.get(n).map(String::as_str).unwrap_or("-"));
            }
            Ok(serde_json::Value::Null)
        }
        // Wait (up to 90 s) for the background doc-id resolver to cache this build's ids.
        "resolve-ids" => c.tokens().map(|_| {
            let path = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Lumen").join("doc_ids.json");
            for _ in 0..90 {
                if path.exists() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            println!("cache written: {}", path.exists());
            serde_json::Value::Null
        }),
        "replies-debug" => c.user_posts("9mice", None).map(|pg| {
            for post in pg.items.iter().take(4) {
                let r = c.comments(&post.pk);
                println!("post comment_count {} -> {:?}", post.comment_count, r.map(|v| (v.len(), v.iter().map(|x| x.replies).sum::<u64>())));
            }
            serde_json::Value::Null
        }),
        // Count only: replies of the first comment that has some, on the first post with comments.
        "replies" => c.feed(None).and_then(|p| {
            let mut posts = p.items.clone();
            // A public account the signed-in user follows, whose posts are known to have threaded comments.
            posts.extend(c.user_posts("9mice", None).map(|pg| pg.items).unwrap_or_default());
            for u in p.items.iter().map(|x| x.username.clone()).collect::<std::collections::BTreeSet<_>>() {
                posts.extend(c.user_posts(&u, None).map(|pg| pg.items).unwrap_or_default());
            }
            for post in posts.iter().filter(|x| x.comment_count > 0) {
                if let Some(parent) = c.comments(&post.pk)?.into_iter().find(|x| x.replies > 0) {
                    let r = c.replies(&post.pk, &parent.id)?;
                    println!("expected {} loaded {} with_text {}", parent.replies, r.len(), r.iter().filter(|x| !x.text.is_empty()).count());
                    return Ok(serde_json::Value::Null);
                }
            }
            Err("no feed post has a comment with replies".into())
        }),
        // GIF / sticker comments: which hosts serve them and which giphy_media_info keys exist. Hosts only.
        "gif-comments" => {
            let mut posts = c.feed(None).map(|p| p.items).unwrap_or_default();
            posts.extend(c.explore(None).map(|p| p.items).unwrap_or_default());
            let mut found = 0;
            for post in posts.iter().filter(|x| x.comment_count > 0).take(40) {
                let Ok(v) = c.comments_raw(&post.pk) else { continue };
                fn gifs<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
                    match v {
                        Value::Object(m) => {
                            if m.get("giphy_media_info").is_some_and(Value::is_object) {
                                out.push(v);
                            }
                            m.values().for_each(|x| gifs(x, out));
                        }
                        Value::Array(a) => a.iter().for_each(|x| gifs(x, out)),
                        _ => {}
                    }
                }
                let mut hits = Vec::new();
                gifs(&v, &mut hits);
                for cm in hits {
                    let g = &cm["giphy_media_info"];
                    found += 1;
                    let keys = |o: &Value| o.as_object().map(|m| m.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
                    let host = |u: &Value| u.as_str().and_then(|u| u.split('/').nth(2)).unwrap_or("-").to_owned();
                    let fh = &g["first_party_cdn_proxied_images"]["fixed_height"];
                    if let Some(u) = cm["giphy_media_info"]["first_party_cdn_proxied_images"]["fixed_height"]["url"].as_str() {
                        let b = net::cdn::get(u).unwrap_or_default();
                        println!("  file: {} bytes, starts {:?}", b.len(), String::from_utf8_lossy(&b[..b.len().min(4)]));
                    }
                    println!("  text is {}", match &cm["text"] { Value::String(t) if t.is_empty() => "empty string", Value::String(_) => "a string", Value::Null => "null", _ => "missing/other" });
                    println!("gif comment: info keys {:?}\n  fixed_height keys {:?}\n  url host {}  webp host {}  parsed {:?}", keys(g), keys(fh), host(&fh["url"]), host(&fh["webp"]), net::api::parse_comments(&serde_json::json!({ "data": { "edges": [{ "node": cm }] } })).first().and_then(|x| x.gif.as_ref()).map(|(u, w, h)| (u.split('/').nth(2).unwrap_or("-").to_owned(), w, h)));
                    if found >= 3 {
                        return;
                    }
                }
            }
            println!("checked {} posts, {found} gif comments", posts.len().min(40));
            return;
        }
        // Comments of the first feed post that has any.
        "comments" => c.feed(None).and_then(|p| {
            let post = p.items.iter().find(|x| x.comment_count > 0).ok_or("no feed post has comments")?;
            c.comments_raw(&post.pk)
        }),
        "profile" => c.profile_raw(&std::env::args().nth(2).unwrap_or_default()),
        "highlights" => c.highlights_raw(&std::env::args().nth(2).unwrap_or_default()),
        // The first feed author, picked automatically so no name is ever typed or printed.
        "author-profile" => c.feed(None).and_then(|p| c.profile_raw(&p.items.first().map(|x| x.user_id.clone()).unwrap_or_default())),
        "author-highlights" => c.feed(None).and_then(|p| {
            let mut ids: Vec<String> = p.items.iter().map(|x| x.user_id.clone()).collect();
            ids.dedup();
            for id in ids {
                let v = c.highlights_raw(&id)?;
                if v["data"]["highlights"]["edges"].as_array().is_some_and(|e| !e.is_empty()) {
                    return Ok(v);
                }
            }
            Err("no feed author has highlights".into())
        }),
        "author-highlight-count" => c.feed(None).and_then(|p| {
            for x in &p.items {
                let hs = c.highlights(&x.user_id)?;
                if let Some(h) = hs.first() {
                    let frames = c.highlight_frames(&h.id)?;
                    let ratios: Vec<String> = frames.iter().filter_map(|f| f.image.as_ref()).map(|f| format!("{}x{}", f.width, f.height)).collect();
                    println!("highlights {}, id prefix {:?}, cover {}, frames {} sizes {:?}", hs.len(), h.id.split(':').next(), !h.cover_url.is_empty(), frames.len(), ratios);
                    return Ok(serde_json::Value::Null);
                }
            }
            Err("no feed author has highlights".into())
        }),
        // Field names of the first real post only.
        "post" => c.feed_raw(None).map(|v| {
            v["data"]["xdt_api__v1__feed__timeline__connection"]["edges"].as_array().into_iter().flatten().map(|e| e["node"]["media"].clone()).find(|m| m.is_object()).unwrap_or_default()
        }),
        // Read-only lookups. Names come from the feed / your own id, never typed or printed.
        "likers" => c.feed(None).and_then(|p| c.likers_raw(&p.items.iter().find(|x| x.like_count > 0).ok_or("no liked feed post")?.pk)),
        "followers" | "following" => c.tokens().and_then(|t| c.follow_list_raw(&t.user_pk.unwrap_or_default(), which == "followers")),
        "search" => c.search_raw(&std::env::args().nth(2).unwrap_or_else(|| "instagram".into())),
        "parsed-counts" => c.feed(None).and_then(|p| {
            let post = p.items.iter().find(|x| x.like_count > 0).ok_or("no liked feed post")?;
            let me = c.tokens()?.user_pk.unwrap_or_default();
            let carousel = p.items.iter().find(|x| x.media_type == 8);
            println!("likers {}, followers {}, following {}, search {}", c.likers(&post.pk)?.len(), c.follow_list(&me, true)?.len(), c.follow_list(&me, false)?.len(), c.search_users("instagram")?.len());
            println!("carousel slides {:?} (count {:?}), verified authors {}", carousel.map(|x| x.slides.len()), carousel.map(|x| x.carousel_count), p.items.iter().filter(|x| x.is_verified).count());
            if let Some(r) = c.story_tray()?.first() {
                let f = c.story_reel(&r.id)?;
                let ok = f.iter().filter(|x| !x.pk.is_empty() && x.user_id == r.id && x.taken_at > 0).count();
                println!("story frames {}, with pk + owner == reel id + taken_at {ok}", f.len());
            }
            Ok(Value::Null)
        }),
        // Which inbox id fields coincide (booleans only, no values).
        "inbox-ids" => c.inbox_raw().map(|v| {
            for e in v["data"]["get_slide_mailbox_for_iris_subscription"]["threads_by_folder"]["edges"].as_array().into_iter().flatten().take(3) {
                let (n, t) = (&e["node"], &e["node"]["as_ig_direct_thread"]);
                println!(
                    "id==thread_fbid {} id==thread_key {} thread_id==thread_key {} thread_id==id {} thread_id empty {}",
                    n["id"] == t["thread_fbid"], n["id"] == t["thread_key"], t["thread_id"] == t["thread_key"], t["thread_id"] == n["id"], t["thread_id"].is_null()
                );
            }
            Value::Null
        }),
        other => Err(format!("unknown operation {other}")),
    };
    match v {
        Ok(v) => print_shape(&v, 0, 9),
        Err(e) => println!("FAILED: {e}"),
    }
    net.shutdown();
    std::thread::sleep(std::time::Duration::from_millis(300));
}

fn print_shape(v: &Value, indent: usize, depth: usize) {
    match v {
        Value::Object(m) if depth > 0 => {
            for (k, x) in m {
                let kind = match x {
                    Value::Object(_) => "{}",
                    Value::Array(a) => if a.is_empty() { "[] (empty)" } else { "[…]" },
                    Value::Null => "null",
                    _ => "",
                };
                println!("{}{k} {kind}", "  ".repeat(indent));
                match x {
                    Value::Object(_) => print_shape(x, indent + 1, depth - 1),
                    Value::Array(a) => {
                        if let Some(first) = a.first() {
                            println!("{}[0] ({} items)", "  ".repeat(indent + 1), a.len());
                            print_shape(first, indent + 2, depth - 1);
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}
