//! Windows notifications for new messages, with an inline "Reply" box.
//!
//! Lumen isn't a packaged app, so its notification identity (AUMID) is registered under
//! `HKCU\Software\Classes\AppUserModelId\Lumen.Desktop` — no Start-menu shortcut needed.
//! Clicks and replies arrive through the in-process `Activated` event.
//! shortcut: no COM activator, so a notification clicked from Action Center after Lumen has
//! quit does nothing; register a `CustomActivator` CLSID if that's ever needed.

use std::sync::{
    Arc,
    mpsc::{self, Sender},
};

use windows::{
    Data::Xml::Dom::XmlDocument,
    Foundation::{IPropertyValue, TypedEventHandler},
    UI::Notifications::{ToastActivatedEventArgs, ToastNotification, ToastNotificationManager},
    Win32::{
        Foundation::ERROR_SUCCESS,
        System::{
            Com::{COINIT_MULTITHREADED, CoInitializeEx},
            Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW},
        },
    },
};
use windows_core::{HSTRING, IInspectable, Interface};

pub const AUMID: &str = "Lumen.Desktop";

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// The notification body was clicked: bring Lumen up on this conversation.
    Open { tag: String },
    /// Text typed into the Reply box and sent.
    Reply { tag: String, text: String },
    /// Join (`true`) or Decline on an incoming-call notification.
    Call { join: bool },
    /// "Sicnorp": stop ringing here without answering; the caller still hears it ring.
    CallIgnore,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Plain,
    Reply,
    /// Windows' incoming-call toast: stays up, rings in a loop, Join / Decline.
    Call,
}

enum Cmd {
    /// `icon`: a picture file shown round beside the text (the sender's profile picture).
    Show { tag: String, title: String, body: String, kind: Kind, icon: Option<String> },
    /// Take a notification down (a ring that ended).
    Hide { tag: String },
}

/// Handle to the notification thread. Cheap to clone.
#[derive(Clone)]
pub struct Toasts {
    tx: Sender<Cmd>,
}

impl Toasts {
    /// `on_action` runs on a Windows worker thread; forward it, don't block.
    pub fn start(on_action: impl Fn(Action) + Send + Sync + 'static) -> Toasts {
        let (tx, rx) = mpsc::channel::<Cmd>();
        let on_action: Arc<dyn Fn(Action) + Send + Sync> = Arc::new(on_action);
        std::thread::Builder::new()
            .name("toasts".into())
            .spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                register_aumid();
                let notifier = match ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID)) {
                    Ok(n) => n,
                    Err(e) => return eprintln!("[toast] no notifier: {e}"),
                };
                // Activated only fires while the ToastNotification object is alive; keep recent ones.
                let mut alive: Vec<ToastNotification> = Vec::new();
                while let Ok(cmd) = rx.recv() {
                    let (tag, title, body, kind, icon) = match cmd {
                        Cmd::Show { tag, title, body, kind, icon } => (tag, title, body, kind, icon),
                        Cmd::Hide { tag } => {
                            let tag = HSTRING::from(tag.chars().take(64).collect::<String>());
                            alive.retain(|t| {
                                let same = t.Tag().is_ok_and(|x| x == tag);
                                if same {
                                    let _ = notifier.Hide(t);
                                }
                                !same
                            });
                            continue;
                        }
                    };
                    let shown = (|| -> windows_core::Result<ToastNotification> {
                        let doc = XmlDocument::new()?;
                        doc.LoadXml(&HSTRING::from(toast_xml(&title, &body, kind, icon.as_deref())))?;
                        let toast = ToastNotification::CreateToastNotification(&doc)?;
                        // Same conversation: replace the previous notification instead of stacking.
                        toast.SetTag(&HSTRING::from(tag.chars().take(64).collect::<String>()))?;
                        let (cb, tag2) = (on_action.clone(), tag.clone());
                        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, args| {
                            if let Some(a) = args.as_ref().and_then(|a| a.cast::<ToastActivatedEventArgs>().ok()) {
                                cb(activation(&a, &tag2));
                            }
                            Ok(())
                        }))?;
                        notifier.Show(&toast)?;
                        Ok(toast)
                    })();
                    match shown {
                        Ok(t) => {
                            alive.push(t);
                            if alive.len() > 32 {
                                alive.remove(0);
                            }
                        }
                        Err(e) => eprintln!("[toast] show: {e}"),
                    }
                }
            })
            .expect("spawn toasts thread");
        Toasts { tx }
    }

    /// Show (or replace, per `tag`) a message notification with a Reply box. `icon`: a picture
    /// file (the sender's profile picture), shown round.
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

fn activation(a: &ToastActivatedEventArgs, tag: &str) -> Action {
    let reply = (|| -> windows_core::Result<String> {
        let v = a.UserInput()?.Lookup(&HSTRING::from("reply"))?;
        Ok(v.cast::<IPropertyValue>()?.GetString()?.to_string())
    })()
    .unwrap_or_default();
    let args = a.Arguments().map(|s| s.to_string()).unwrap_or_default();
    if args == "call-ignore" {
        return Action::CallIgnore;
    }
    if args == "call-join" || args == "call-decline" {
        return Action::Call { join: args == "call-join" };
    }
    let is_reply = args == "reply";
    if is_reply && !reply.trim().is_empty() { Action::Reply { tag: tag.into(), text: reply.trim().into() } } else { Action::Open { tag: tag.into() } }
}

/// Register Lumen's notification identity (display name + icon) for this user. Idempotent.
fn register_aumid() {
    let key = HSTRING::from(format!(r"Software\Classes\AppUserModelId\{AUMID}"));
    let set = |name: &str, value: &str| {
        let wide: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
        let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, &HSTRING::from(name), REG_SZ.0, Some(wide.as_ptr().cast()), (wide.len() * 2) as u32) };
        if r != ERROR_SUCCESS {
            eprintln!("[toast] registry {name}: {r:?}");
        }
    };
    set("DisplayName", crate::APP_NAME);
    // Windows reads the icon from a file: the logo ships inside the exe and is written out once.
    const LOGO: &[u8] = include_bytes!("../../../assets/brand/logo.png");
    if let Some(dir) = std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join("Lumen")) {
        let icon = dir.join("taqueria.png");
        let fresh = std::fs::metadata(&icon).is_ok_and(|m| m.len() == LOGO.len() as u64);
        if fresh || (std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&icon, LOGO).is_ok()) {
            set("IconUri", &icon.to_string_lossy());
        }
    }
}

/// Toast XML; the sender name and message text come from other people, so they're escaped.
fn toast_xml(title: &str, body: &str, kind: Kind, icon: Option<&str>) -> String {
    // Windows draws the picture round in the toast's corner (`appLogoOverride`).
    let image = icon.map(|p| format!(r#"<image placement="appLogoOverride" hint-crop="circle" src="{}"/>"#, escape(&format!("file:///{}", p.replace('\\', "/"))))).unwrap_or_default();
    let (scenario, actions, audio) = match kind {
        Kind::Reply => (
            "",
            r#"<actions><input id="reply" type="text" placeHolderContent="Reply…"/><action content="Send" arguments="reply" hint-inputId="reply" activationType="foreground"/></actions>"#,
            // Messages: taqueria plays its own sound (Windows can't take a custom one for unpackaged apps).
            r#"<audio silent="true"/>"#,
        ),
        Kind::Plain => ("", "", r#"<audio src="ms-winsoundevent:Notification.IM"/>"#),
        // Windows' own call toast and looping ringtone: no ringtone file, nothing kept in memory.
        Kind::Call => (
            r#" scenario="incomingCall""#,
            r#"<actions><action content="Decline" arguments="call-decline" activationType="foreground"/><action content="Sicnorp" arguments="call-ignore" activationType="foreground"/><action content="Join" arguments="call-join" activationType="foreground"/></actions>"#,
            r#"<audio src="ms-winsoundevent:Notification.Looping.Call" loop="true"/>"#,
        ),
    };
    format!(
        r#"<toast launch="open"{scenario}><visual><binding template="ToastGeneric"><text hint-maxLines="1">{}</text><text>{}</text>{image}</binding></visual>{actions}{audio}</toast>"#,
        escape(title),
        escape(body)
    )
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // XML 1.0 forbids most control characters; LoadXml would reject the whole toast.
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
    fn xml_escapes_untrusted_text() {
        assert!(!toast_xml("a", "b", Kind::Plain, None).contains("<input"));
        let x = toast_xml("a<b>", "x\"&'</text><action/>\u{1}", Kind::Reply, None);
        assert!(x.contains("a&lt;b&gt;"));
        assert!(x.contains("x&quot;&amp;&apos;&lt;/text&gt;&lt;action/&gt;</text>"));
        assert_eq!(x.matches("<action ").count(), 1);
    }
}
