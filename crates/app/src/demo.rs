//! `--demo`: made-up people, posts and chats for screenshots and screen recordings. No network.
//! Pictures come from `LUMEN_SAMPLE_DIR` (`faces/` and `photos/`, any JPEG/PNG); without it,
//! images stay grey. Nothing here runs unless taqueria is started with `--demo`.

use std::sync::OnceLock;

use mock::{Aspect, Message, MessageBody, Post, Story, Thread, User};

use crate::data::{ActivityItem, CommentData, DataSource, HighlightData, ProfileData, Suggestion};

pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::args().any(|a| a == "--demo"))
}

/// A sample picture for an image without a URL: small squares (avatars) get a face, the rest a
/// photo, picked by seed so a person always has the same face.
pub fn sample(seed: u64, w: u32, h: u32) -> Option<image::DynamicImage> {
    static DIRS: OnceLock<(Vec<std::path::PathBuf>, Vec<std::path::PathBuf>)> = OnceLock::new();
    if !on() {
        return None;
    }
    let (faces, photos) = DIRS.get_or_init(|| {
        let root = std::path::PathBuf::from(std::env::var_os("LUMEN_SAMPLE_DIR").unwrap_or_else(|| "target/sample".into()));
        let list = |sub: &str| {
            let mut v: Vec<_> = std::fs::read_dir(root.join(sub)).into_iter().flatten().flatten().map(|e| e.path()).collect();
            v.sort();
            v
        };
        (list("faces"), list("photos"))
    });
    let pool = if w == h && w <= 320 && !faces.is_empty() { faces } else { photos };
    let path = pool.get((seed % pool.len().max(1) as u64) as usize)?;
    image::open(path).ok()
}

const PEOPLE: [(&str, &str); 24] = [
    ("taqueria", "taqueria"),
    ("mila.renz", "Mila Renz"),
    ("kai.okoro", "Kai Okoro"),
    ("noa_frames", "Noa Lind"),
    ("theo.vance", "Theo Vance"),
    ("lena.parks", "Lena Parks"),
    ("dario.wav", "Dario Costa"),
    ("yuki.trails", "Yuki Mori"),
    ("sam.ortiz", "Sam Ortiz"),
    ("ivy.kline", "Ivy Kline"),
    ("omar.haddad", "Omar Haddad"),
    ("june.alvarez", "June Alvarez"),
    ("finn.shots", "Finn Becker"),
    ("ava.laurent", "Ava Laurent"),
    ("rio.nakamura", "Rio Nakamura"),
    ("zoe.marsh", "Zoe Marsh"),
    ("leo.brandt", "Leo Brandt"),
    ("nina.vos", "Nina Vos"),
    ("eli.carter", "Eli Carter"),
    ("maya.sol", "Maya Sol"),
    ("hugo.weiss", "Hugo Weiss"),
    ("sara.dune", "Sara Dune"),
    ("max.ferro", "Max Ferro"),
    ("lia.north", "Lia North"),
];

const CAPTIONS: [&str; 12] = [
    "golden hour hit different today",
    "found this spot by accident and stayed for two hours",
    "new setup finally done. cable management took longer than the build",
    "sunday reset",
    "city lights from the 14th floor",
    "the coffee here is worth the walk",
    "first snow of the year",
    "weekend trip, no plans, best plan",
    "rain all week so here's some sun from last month",
    "this view never gets old",
    "film roll #12 came back",
    "late night drive, empty roads",
];

/// (from you, text); one chat per entry, newest last.
const CHATS: [&[(bool, &str)]; 8] = [
    &[
        (false, "u on tonight?"),
        (true, "ye after dinner"),
        (false, "ranked or chill"),
        (true, "ranked. we're getting out of gold this week"),
        (false, "lmaooo said that last week"),
        (true, "this time i have a new mouse"),
        (false, "oh well then it's over for them"),
        (true, "hop in call at 9"),
        (false, "bet 🔥"),
    ],
    &[(false, "did u see the trailer"), (true, "the one from last night??"), (false, "YES"), (true, "release date when"), (false, "march apparently")],
    &[(true, "sending u the pics from saturday"), (false, "finally"), (false, "these are so good"), (true, "the second one is my favorite")],
    &[(false, "coffee tomorrow?"), (true, "10 at the usual place"), (false, "see u there")],
    &[(false, "happy birthday!! 🎉"), (true, "thank youu")],
    &[(true, "how was the trip"), (false, "too short honestly"), (false, "already planning the next one")],
    &[(false, "can u send me that playlist"), (true, "done, check spotify")],
    &[(false, "gg last night"), (true, "that last round was insane"), (false, "we need a rematch")],
];

const COMMENTS: [&str; 6] = ["this is so clean", "where is this??", "need this as a wallpaper", "the colors 😍", "okay this goes hard", "saving this"];

pub struct DemoSource;

fn ago(secs: i64) -> i64 {
    mock::now() - secs
}

impl DataSource for DemoSource {
    fn users(&self) -> Vec<User> {
        PEOPLE
            .iter()
            .enumerate()
            .map(|(i, (username, name))| User { id: i as u64, name: (*name).into(), username: (*username).into(), avatar_seed: i as u64, hue: i as f32 / 24., verified: i == 13, you_follow: Some(i % 3 != 0) })
            .collect()
    }

    fn threads(&self) -> Vec<Thread> {
        CHATS
            .iter()
            .enumerate()
            .map(|(i, msgs)| {
                let (mine, last) = msgs[msgs.len() - 1];
                let id = i as u64;
                Thread {
                    id,
                    user: 1 + id,
                    members: vec![1 + id],
                    title: None,
                    last_from_me: mine,
                    seen_at: None,
                    preview: if mine { format!("You: {last}") } else { last.into() },
                    last_at: ago(120 + 3_000 * id as i64 * id as i64),
                    unread: i == 0 || i == 3,
                    message_count: msgs.len(),
                    muted: false,
                    active_ago: Some(if i < 3 { 0 } else { 30 * id as i64 }),
                    unread_count: if i == 0 || i == 3 { 1 } else { 0 },
                    note: [(0, "ranked tonight 🎮"), (2, "back from lisbon"), (5, "new music friday")].iter().find(|(n, _)| *n == i).map(|(_, t)| (*t).into()),
                    note_audio: None,
                    pinned: false,
                    icon: None,
                    read_at: None,
                    nicknames: Vec::new(),
                }
            })
            .collect()
    }

    fn messages(&self, thread: &Thread) -> Vec<Message> {
        let msgs = CHATS.get(thread.id as usize).copied().unwrap_or_default();
        let n = msgs.len() as i64;
        let mut out: Vec<Message> = msgs
            .iter()
            .enumerate()
            .map(|(i, (mine, text))| Message {
                id: thread.id << 20 | i as u64,
                thread: thread.id,
                from_me: *mine,
                sender: if *mine { 0 } else { thread.user },
                sent_at: thread.last_at - (n - 1 - i as i64) * 50,
                body: MessageBody::Text((*text).into()),
                reactions: if i == 6 && thread.id == 0 { vec!['😂'] } else { Vec::new() },
                reactors: if i == 6 && thread.id == 0 { vec![0] } else { Vec::new() },
                nickname: None,
                reply: None,
                reply_id: None,
                quote: None,
            })
            .collect();
        // The photo chat has a photo in it.
        if thread.id == 2 {
            out.insert(1, Message { id: thread.id << 20 | 99, thread: thread.id, from_me: true, sender: 0, sent_at: thread.last_at - 160, body: MessageBody::Image { seed: 1010, aspect: Aspect::Portrait }, reactions: vec!['❤'], reactors: vec![thread.user], nickname: None, reply: None, reply_id: None, quote: None });
        }
        out
    }

    fn feed(&self) -> Vec<Post> {
        (0..24u64)
            .map(|i| Post {
                id: i,
                user: 1 + (i * 7) % 23,
                image_seed: 1000 + i,
                aspect: if i % 3 == 1 { Aspect::Portrait } else { Aspect::Square },
                caption: CAPTIONS[i as usize % CAPTIONS.len()].into(),
                likes: 180 + ((i * 3779) % 9000) as u32,
                liked: i % 5 == 2,
                comments: 4 + (i * 13 % 90) as u32,
                reposts: (i * 7 % 40) as u32,
                shares: (i * 11 % 120) as u32,
                posted_at: ago(1_800 + 5_400 * i as i64),
                slides: if i == 2 { vec![1100, 1101, 1102] } else { Vec::new() },
                video: None,
            })
            .collect()
    }

    fn stories(&self) -> Vec<Story> {
        (0..10u64).map(|i| Story { user: 1 + i * 2 % 23, seen: i > 6, segments: vec![1200 + i * 3, 1201 + i * 3], videos: Vec::new(), liked: Vec::new(), close: i == 1 }).collect()
    }

    fn profile(&self, user: u64) -> Option<ProfileData> {
        let own = user == 0;
        let grid: Vec<Post> = self.feed().into_iter().filter(|p| own || p.user == user).map(|p| Post { user, ..p }).collect();
        Some(ProfileData {
            mutuals: Vec::new(),
            mutual_count: 0,
            bio: if own { "rust · native desktop apps · building taqueria".into() } else { CAPTIONS[user as usize % CAPTIONS.len()].into() },
            posts: grid.len() as u64,
            followers: if own { 1_284 } else { 300 + user * 211 },
            following: if own { 318 } else { 120 + user * 17 },
            is_private: false,
            verified: user == 13,
            you_follow: user % 3 != 0,
            requested: false,
            grid,
            grid_next: None,
            highlights: [("Trips", 1300), ("Setup", 1301), ("Food", 1302)].into_iter().map(|(t, s)| HighlightData { key: format!("demo:{s}"), title: t.into(), cover: s }).collect(),
        })
    }

    fn highlight_frames(&self, key: &str) -> Vec<(u64, Option<String>)> {
        let s: u64 = key.trim_start_matches("demo:").parse().unwrap_or(1300);
        vec![(s, None), (s + 7, None), (s + 14, None)]
    }

    fn comments(&self, post: &Post) -> Vec<CommentData> {
        (0..4u64)
            .map(|i| CommentData { key: format!("{}.{i}", post.id), user: 1 + (post.id + i * 5) % 23, text: COMMENTS[((post.id + i) % 6) as usize].into(), at: post.posted_at + 300 * (i as i64 + 1), likes: i * 3, replies: 0, gif: None })
            .collect()
    }

    fn suggested(&self, count: u32) -> Vec<Suggestion> {
        (0..count as u64).map(|i| Suggestion { user: 14 + i, context: "Suggested for you".into(), facepile: vec![2 + i, 5 + i] }).collect()
    }

    fn activity(&self) -> Vec<ActivityItem> {
        vec![
            ActivityItem { user: 1, text: "mila.renz liked your photo.".into(), at: ago(600), thumb: Some(1000), following: None, post: None, story: None },
            ActivityItem { user: 4, text: "theo.vance started following you.".into(), at: ago(3_600), thumb: None, following: Some(false), post: None, story: None },
        ]
    }

    fn search_users(&self, query: &str) -> Vec<u64> {
        let q = query.to_lowercase();
        PEOPLE.iter().enumerate().skip(1).filter(|(_, (u, n))| u.contains(&q) || n.to_lowercase().contains(&q)).map(|(i, _)| i as u64).collect()
    }

    fn thread_for_user(&self, user: u64) -> Option<u64> {
        (1..=8).contains(&user).then(|| user - 1)
    }

    fn send_message(&self, _thread: &Thread, _text: &str) -> Result<(), String> {
        Ok(())
    }

    fn set_like(&self, _post: &Post, _on: bool) -> Result<(), String> {
        Ok(())
    }

    fn set_saved(&self, _post: &Post, _on: bool) -> Result<(), String> {
        Ok(())
    }

    /// A pretend call: rings, connects, then the other side talks now and then.
    fn call_start(&self, _thread: &Thread, _video: bool) -> Result<(), String> {
        std::thread::spawn(|| {
            use net::CallEvent::*;
            crate::call::push(State("connecting".into()));
            std::thread::sleep(std::time::Duration::from_millis(1_800));
            crate::call::push(Peers(vec![("demo-peer".into(), String::new())]));
            crate::call::push(State("connected".into()));
            for i in 0..60 {
                std::thread::sleep(std::time::Duration::from_millis(700));
                let them = i % 5 < 3;
                crate::call::push(Speaking { me: i % 7 == 4, peers: if them { vec!["demo-peer".into()] } else { Vec::new() } });
            }
        });
        Ok(())
    }
}
