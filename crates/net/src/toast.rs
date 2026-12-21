//! Desktop notifications for new messages (freedesktop `org.freedesktop.Notifications` over
//! D-Bus), with an inline "Reply" box where the notification daemon supports one (KDE, swaync,
//! GNOME's `inline-reply`); elsewhere clicking opens the chat.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        mpsc::{self, Sender},
    },
};

use zbus::{
    blocking::{Connection, MessageIterator},
    zvariant::Value,
};

/// Kept for the app's API: the desktop file name notifications point at.
pub const AUMID: &str = "taqueria";

const DEST: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// The notification body was clicked: bring Lumen up on this conversation.
    Open { tag: String },
    /// Text typed into the Reply box and sent.
    Reply { tag: String, text: String },
    /// Join (`true`) or Decline on an incoming-call notification.
    Call { join: bool },
    /// Stop ringing here without answering; the caller still hears it ring.
    CallIgnore,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Plain,
    Reply,
    /// Incoming call: stays up (critical urgency), Join / Ignore / Decline.
    Call,
}

enum Cmd {
    /// `icon`: a picture file shown beside the text (the sender's profile picture).
    Show { tag: String, title: String, body: String, kind: Kind, icon: Option<String> },
    /// Take a notification down (a ring that ended).
    Hide { tag: String },
}

/// Which of our notifications is which: id → tag, and tag → id to replace instead of stacking.
#[derive(Default)]
struct Shown {
    by_id: HashMap<u32, String>,
    by_tag: HashMap<String, u32>,
}

/// Handle to the notification thread. Cheap to clone.
#[derive(Clone)]
pub struct Toasts {
    tx: Sender<Cmd>,
}

impl Toasts {
    /// `on_action` runs on a background thread; forward it, don't block.
    pub fn start(on_action: impl Fn(Action) + Send + Sync + 'static) -> Toasts {
        let (tx, rx) = mpsc::channel::<Cmd>();
        let on_action: Arc<dyn Fn(Action) + Send + Sync> = Arc::new(on_action);
        std::thread::Builder::new()
            .name("toasts".into())
            .spawn(move || {
                let conn = match Connection::session() {
                    Ok(c) => c,
                    Err(e) => return eprintln!("[toast] no session bus: {e}"),
                };
                let shown: Arc<Mutex<Shown>> = Arc::default();
                listen(&conn, shown.clone(), on_action);
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        Cmd::Hide { tag } => {
                            let id = shown.lock().unwrap().by_tag.remove(&tag);
                            if let Some(id) = id {
                                shown.lock().unwrap().by_id.remove(&id);
                                let _ = conn.call_method(Some(DEST), PATH, Some(DEST), "CloseNotification", &(id,));
                            }
                        }
                        Cmd::Show { tag, title, body, kind, icon } => {
                            let replaces = shown.lock().unwrap().by_tag.get(&tag).copied().unwrap_or(0);
                            let (actions, hints) = notification_parts(kind, icon.as_deref());
                            let timeout: i32 = if kind == Kind::Call { 0 } else { -1 };
                            let reply = conn.call_method(Some(DEST), PATH, Some(DEST), "Notify", &(crate::APP_NAME, replaces, "taqueria", title.as_str(), escape(&body).as_str(), actions, hints, timeout));
                            match reply.and_then(|m| m.body().deserialize::<u32>()) {
                                Ok(id) => {
                                    let mut s = shown.lock().unwrap();
                                    if let Some(old) = s.by_tag.insert(tag.clone(), id) {
                                        s.by_id.remove(&old);
                                    }
                                    s.by_id.insert(id, tag);
                                    // Daemons keep their own history; we only need recent ids.
                                    if s.by_id.len() > 64 {
                                        let oldest = *s.by_id.keys().min().unwrap();
                                        if let Some(t) = s.by_id.remove(&oldest) {
                                            s.by_tag.remove(&t);
                                        }
                                    }
                                }
                                Err(e) => eprintln!("[toast] show: {e}"),
                            }
                        }
                    }
                }
            })
            .expect("spawn toasts thread");
        Toasts { tx }
    }

    /// Show (or replace, per `tag`) a message notification with a Reply box. `icon`: a picture
    /// file (the sender's profile picture).
    pub fn show(&self, tag: &str, title: &str, body: &str, icon: Option<&std::path::Path>) {
        let _ = self.tx.send(Cmd::Show { tag: tag.into(), title: title.into(), body: body.into(), kind: Kind::Reply, icon: icon.map(|p| p.to_string_lossy().into_owned()) });
    }

    /// A notification without a Reply box (likes, follows, comments).
    pub fn show_plain(&self, tag: &str, title: &str, body: &str, icon: Option<&std::path::Path>) {
        let _ = self.tx.send(Cmd::Show { tag: tag.into(), title: title.into(), body: body.into(), kind: Kind::Plain, icon: icon.map(|p| p.to_string_lossy().into_owned()) });
    }

    /// Ringing notification for an incoming call (tag "call"); `hide_call` takes it down.
    pub fn show_call(&self, caller: &str, video: bool) {
        let body = if video { "Incoming video call" } else { "Incoming audio call" };
        let _ = self.tx.send(Cmd::Show { tag: "call".into(), title: caller.into(), body: body.into(), kind: Kind::Call, icon: None });
    }

    pub fn hide_call(&self) {
        let _ = self.tx.send(Cmd::Hide { tag: "call".into() });
    }
}

/// Action buttons (key, label pairs flattened) and hints for one notification.
fn notification_parts(kind: Kind, icon: Option<&str>) -> (Vec<&'static str>, HashMap<&'static str, Value<'static>>) {
    let mut hints: HashMap<&'static str, Value<'static>> = HashMap::new();
    hints.insert("desktop-entry", Value::from("taqueria"));
    if let Some(p) = icon {
        hints.insert("image-path", Value::from(p.to_owned()));
    }
    let actions = match kind {
        Kind::Reply => {
            hints.insert("category", Value::from("im.received"));
            hints.insert("x-kde-reply-placeholder-text", Value::from("Reply…"));
            vec!["default", "Open", "inline-reply", "Reply"]
        }
        Kind::Plain => vec!["default", "Open"],
        Kind::Call => {
            hints.insert("category", Value::from("call.incoming"));
            hints.insert("urgency", Value::U8(2));
            hints.insert("sound-name", Value::from("phone-incoming-call"));
            hints.insert("resident", Value::from(true));
            vec!["default", "Open", "call-decline", "Decline", "call-ignore", "Ignore", "call-join", "Join"]
        }
    };
    (actions, hints)
}

/// What a clicked button (or a typed reply) on notification `tag` means.
fn action_for(tag: &str, key: &str, reply: Option<&str>) -> Action {
    match (key, reply) {
        (_, Some(text)) if !text.trim().is_empty() => Action::Reply { tag: tag.into(), text: text.trim().into() },
        ("call-ignore", _) => Action::CallIgnore,
        ("call-join", _) => Action::Call { join: true },
        ("call-decline", _) => Action::Call { join: false },
        _ => Action::Open { tag: tag.into() },
    }
}

/// Clicks and replies on our own notifications, from the daemon's signals.
fn listen(conn: &Connection, shown: Arc<Mutex<Shown>>, on_action: Arc<dyn Fn(Action) + Send + Sync>) {
    let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).interface(DEST).map(|b| b.build());
    let Ok(rule) = rule else { return };
    let Ok(signals) = MessageIterator::for_match_rule(rule, conn, None) else { return };
    let _ = std::thread::Builder::new().name("toast-signals".into()).spawn(move || {
        for msg in signals.flatten() {
            let header = msg.header();
            let member = header.member().map(|m| m.as_str().to_owned()).unwrap_or_default();
            let (id, key, reply) = match member.as_str() {
                "ActionInvoked" => match msg.body().deserialize::<(u32, String)>() {
                    Ok((id, key)) => (id, key, None),
                    Err(_) => continue,
                },
                "NotificationReplied" => match msg.body().deserialize::<(u32, String)>() {
                    Ok((id, text)) => (id, String::new(), Some(text)),
                    Err(_) => continue,
                },
                "NotificationClosed" => {
                    if let Ok((id, _)) = msg.body().deserialize::<(u32, u32)>() {
                        let mut s = shown.lock().unwrap();
                        if let Some(tag) = s.by_id.remove(&id) {
                            s.by_tag.remove(&tag);
                        }
                    }
                    continue;
                }
                _ => continue,
            };
            // Only our own notifications: another app (or another Toasts) may share the daemon.
            let Some(tag) = shown.lock().unwrap().by_id.get(&id).cloned() else { continue };
            on_action(action_for(&tag, &key, reply.as_deref()));
        }
    });
}

/// Notification servers may read the body as markup; the text comes from other people.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if (c as u32) < 0x20 && !matches!(c, '\n' | '\t') => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_is_escaped() {
        assert_eq!(escape("a<b>&c\u{1}"), "a&lt;b&gt;&amp;c");
    }

    #[test]
    fn only_messages_get_a_reply_box() {
        assert!(notification_parts(Kind::Reply, None).0.contains(&"inline-reply"));
        assert!(!notification_parts(Kind::Plain, None).0.contains(&"inline-reply"));
        let (call, hints) = notification_parts(Kind::Call, Some("/x.png"));
        assert!(call.contains(&"call-join") && call.contains(&"call-decline"));
        assert_eq!(hints["urgency"], Value::U8(2));
        assert_eq!(hints["image-path"], Value::from("/x.png"));
    }

    #[test]
    fn actions_map_back() {
        assert_eq!(action_for("t", "default", None), Action::Open { tag: "t".into() });
        assert_eq!(action_for("t", "", Some("  hi ")), Action::Reply { tag: "t".into(), text: "hi".into() });
        assert_eq!(action_for("t", "", Some("  ")), Action::Open { tag: "t".into() });
        assert_eq!(action_for("call", "call-join", None), Action::Call { join: true });
        assert_eq!(action_for("call", "call-decline", None), Action::Call { join: false });
        assert_eq!(action_for("call", "call-ignore", None), Action::CallIgnore);
    }
}
