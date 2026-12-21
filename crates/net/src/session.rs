//! Page tokens Instagram's GraphQL endpoints require. They only appear in the home page's server
//! HTML, so we fetch that HTML once as text (its scripts never run) and read them out. fb_dtsg is
//! valid for 24 h (`MRequestConfig.dtsg.valid_for: 86400` in the capture); we refresh well before.

use std::time::{Duration, Instant};

pub const REFRESH_AFTER: Duration = Duration::from_secs(12 * 60 * 60);

#[derive(Clone)]
pub struct Tokens {
    pub fb_dtsg: String,
    pub lsd: String,
    /// `av` on GraphQL calls: `CurrentUserInitialData.NON_FACEBOOK_USER_ID`.
    pub actor_id: String,
    /// `IGDMqttWebDeviceID.clientId`, needed by the inbox query.
    pub device_id: Option<String>,
    /// `AnalyticsCoreData.device_id`, sent with the feed query.
    pub analytics_device_id: Option<String>,
    /// Your own username, from `PolarisViewer` (not a secret, used for the profile query).
    pub username: Option<String>,
    /// Your profile photo URL, from `PolarisViewer`.
    pub avatar_url: Option<String>,
    /// Your numeric user id (`PolarisViewer.id`), which the profile query takes.
    pub user_pk: Option<String>,
    /// The home page HTML, kept for feature-gate lookups (`gkx` / `justknobx`) that queries need.
    page: std::sync::Arc<str>,
    pub fetched: Instant,
}

impl std::fmt::Debug for Tokens {
    // Secrets never reach logs: lengths only.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tokens")
            .field("fb_dtsg_len", &self.fb_dtsg.len())
            .field("lsd_len", &self.lsd.len())
            .field("has_actor_id", &!self.actor_id.is_empty())
            .field("has_device_id", &self.device_id.is_some())
            .field("has_analytics_device_id", &self.analytics_device_id.is_some())
            .field("username", &self.username)
            .finish()
    }
}

/// Save the home page the tokens came from, so the next launch can skip fetching it (~4 s).
/// Owner-only: it holds the session's form tokens.
pub fn save_page(path: &std::path::Path, html: &str) {
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    let written = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).and_then(|mut f| std::io::Write::write_all(&mut f, html.as_bytes()));
    if written.is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

/// Tokens from a saved home page, if it is younger than [`REFRESH_AFTER`]; they age from the file's time.
pub fn load_saved(path: &std::path::Path) -> Option<Tokens> {
    let age = std::fs::metadata(path).ok()?.modified().ok()?.elapsed().unwrap_or_default();
    if age >= REFRESH_AFTER {
        return None;
    }
    let mut t = Tokens::parse(&std::fs::read_to_string(path).ok()?)?;
    t.fetched = Instant::now().checked_sub(age).unwrap_or_else(Instant::now);
    Some(t)
}

/// Drop a saved page (signed out).
pub fn forget_saved(path: &std::path::Path) {
    let _ = std::fs::remove_file(path);
}

impl Tokens {
    pub fn parse(html: &str) -> Option<Tokens> {
        // `PolarisViewer`'s `data`; Instagram sometimes puts other keys before it (Dec 2026).
        let viewer = html.find(r#""PolarisViewer",[],{"#).and_then(|i| html[i..].find(r#""data":{"#).map(|j| &html[i + j..]));
        Some(Tokens {
            fb_dtsg: after(html, r#""DTSGInitialData",[],{"token":""#)?,
            lsd: after(html, r#""LSD",[],{"token":""#)?,
            actor_id: after(html, r#""NON_FACEBOOK_USER_ID":""#)?,
            device_id: after(html, r#""IGDMqttWebDeviceID",[],{"clientId":""#),
            analytics_device_id: after(html, r#""AnalyticsCoreData",[],{"device_id":""#),
            username: viewer.and_then(|v| after(v, r#""username":""#)),
            avatar_url: viewer.and_then(|v| after(v, r#""profile_pic_url":""#)).map(|u| unescape(&u)),
            user_pk: viewer.and_then(|v| after(v, r#""id":""#)),
            page: html.into(),
            fetched: Instant::now(),
        })
        .filter(|t| !t.fb_dtsg.is_empty() && !t.lsd.is_empty() && t.actor_id != "0")
    }

    /// `WebBloksVersioningID`: web Bloks screens are refused (HTTP 500) without it as `__bkv`.
    pub fn bloks_version(&self) -> Option<String> {
        after(&self.page, r#""WebBloksVersioningID",[],{"versioningID":""#).filter(|v| v.bytes().all(|b| b.is_ascii_hexdigit()))
    }

    /// `r("gkx")("<id>")`: a gate missing from the page is off.
    pub fn gate(&self, id: &str) -> bool {
        self.page.contains(&format!(r#""{id}":{{"result":true"#))
    }

    /// `r("justknobx")._("<id>")`, same rule.
    pub fn knob(&self, id: &str) -> bool {
        self.page.contains(&format!(r#""{id}":{{"r":true"#))
    }

    /// The doc id and variables the live home page preloads `query` with
    /// (`"preloaderID":"adp_<query>RelayPreloader_…","queryID":"…","variables":{…}`). Instagram's deploys
    /// rotate doc ids and provided variables; reading them here keeps queries current without a rebuild.
    pub fn preloaded(&self, query: &str) -> Option<(String, serde_json::Value)> {
        let start = self.page.find(&format!("\"adp_{query}RelayPreloader_"))?;
        let rest = &self.page[start..];
        let doc = after(rest, r#""queryID":""#)?;
        let vars_at = rest.find(r#""variables":"#)? + r#""variables":"#.len();
        let vars = json_object(&rest[vars_at..])?;
        Some((doc, serde_json::from_str(vars).ok()?))
    }

    /// Instagram's web build (`client_revision`); doc ids are resolved per build.
    pub fn revision(&self) -> String {
        let at = self.page.find(r#""client_revision":"#).map(|i| i + r#""client_revision":"#.len());
        at.map(|i| self.page[i..].chars().take_while(char::is_ascii_digit).collect()).unwrap_or_default()
    }

    /// The home page HTML the tokens came from.
    pub fn page(&self) -> &str {
        &self.page
    }

    pub fn stale(&self) -> bool {
        self.fetched.elapsed() > REFRESH_AFTER
    }

    /// `jazoest`: "2" followed by the sum of fb_dtsg's character codes (`DTSGUtils.getNumericValue`).
    pub fn jazoest(&self) -> String {
        format!("2{}", self.fb_dtsg.chars().map(|c| c as u32).sum::<u32>())
    }
}

/// The JSON object `s` starts with (balanced braces, string-aware).
fn json_object(s: &str) -> Option<&str> {
    if !s.starts_with('{') {
        return None;
    }
    let (mut depth, mut in_str, mut esc) = (0i32, false, false);
    for (i, c) in s.char_indices() {
        if in_str {
            match c {
                _ if esc => esc = false,
                '\\' => esc = true,
                '"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&s[..=i]);
                }
            }
            _ => {}
        }
    }
    None
}

/// The quoted string value that follows the first `prefix`.
fn after(html: &str, prefix: &str) -> Option<String> {
    let start = html.find(prefix)? + prefix.len();
    let len = html[start..].find('"')?;
    Some(html[start..start + len].to_owned())
}

/// Undo the JSON escapes Instagram uses inside URLs embedded in its HTML (`\/`, `\u0026`).
fn unescape(s: &str) -> String {
    s.replace("\\/", "/").replace("\\u0026", "&")
}

/// application/x-www-form-urlencoded, as `URLSearchParams` produces it.
pub fn form(fields: &[(&str, &str)]) -> String {
    fields.iter().map(|(k, v)| format!("{}={}", enc(k), enc(v))).collect::<Vec<_>>().join("&")
}

fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"x["DTSGInitialData",[],{"token":"AB:12"},1]y["LSD",[],{"token":"l5d"},2]{"NON_FACEBOOK_USER_ID":"1784","USER_ID":"0"}["IGDMqttWebDeviceID",[],{"clientId":"dev-1"},3]["PolarisViewer",[],{"data":{"bio":"x","fbid":"999","id":"42","username":"me_1","profile_pic_url":"https:\/\/a.cdninstagram.com\/p.jpg?x=1\u0026y=2"}}]{"784":{"result":true,"hash":null},"17816":{"result":false}}{"14":{"r":true}}"#;

    #[test]
    fn parses_tokens_and_jazoest() {
        let t = Tokens::parse(PAGE).expect("tokens");
        assert_eq!((t.fb_dtsg.as_str(), t.lsd.as_str(), t.actor_id.as_str(), t.device_id.as_deref()), ("AB:12", "l5d", "1784", Some("dev-1")));
        // 'A'65 + 'B'66 + ':'58 + '1'49 + '2'50 = 288
        assert_eq!(t.jazoest(), "2288");
        assert_eq!(t.username.as_deref(), Some("me_1"));
        let moved = PAGE.replace(r#""PolarisViewer",[],{"data""#, r#""PolarisViewer",[],{"is_flag":false,"data""#);
        assert_eq!(Tokens::parse(&moved).and_then(|t| t.username).as_deref(), Some("me_1"));
        assert_eq!(t.user_pk.as_deref(), Some("42"), "fbid must not match the id prefix");
        assert_eq!(t.avatar_url.as_deref(), Some("https://a.cdninstagram.com/p.jpg?x=1&y=2"));
        assert!(t.gate("784") && !t.gate("17816") && !t.gate("10037"));
        assert!(t.knob("14") && !t.knob("6481"));
        assert_eq!(Tokens::parse(&format!("{PAGE}{{\"client_revision\":1056685290,")).unwrap().revision(), "1056685290");
    }

    #[test]
    fn saved_page_round_trips_and_ages() {
        let dir = std::env::temp_dir().join(format!("taqueria-page-{}", std::process::id()));
        let path = dir.join("home.html");
        assert!(load_saved(&path).is_none(), "nothing saved yet");
        save_page(&path, PAGE);
        let t = load_saved(&path).expect("saved page parses");
        assert_eq!(t.username.as_deref(), Some("me_1"));
        assert!(!t.stale());
        // An old file comes back stale, so the next call refetches.
        let old = std::time::SystemTime::now() - REFRESH_AFTER - Duration::from_secs(60);
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
        assert!(load_saved(&path).is_none(), "too old to use");
        forget_saved(&path);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_preloaded_query() {
        let page = format!(
            "{PAGE}{}",
            r#"{"actorID":"1","preloaderID":"adp_FeedQRelayPreloader_6b0","queryID":"777","variables":{"data":{"x":"a}b\"c"},"first":3,"__relay_internal__pv__PRelayprovider":true}},{"next":1}"#
        );
        let t = Tokens::parse(&page).unwrap();
        let (doc, vars) = t.preloaded("FeedQ").expect("preloaded");
        assert_eq!(doc, "777");
        assert_eq!(vars["first"], 3);
        assert_eq!(vars["data"]["x"], "a}b\"c", "braces inside strings don't end the object");
        assert_eq!(vars["__relay_internal__pv__PRelayprovider"], true);
        assert!(t.preloaded("Missing").is_none());
    }

    #[test]
    fn logged_out_page_has_no_tokens() {
        assert!(Tokens::parse(&PAGE.replace("1784", "0")).is_none());
        assert!(Tokens::parse("<html></html>").is_none());
    }

    #[test]
    fn form_encoding_matches_urlsearchparams() {
        assert_eq!(form(&[("variables", r#"{"a":"b c"}"#), ("x", "é&")]), "variables=%7B%22a%22%3A%22b+c%22%7D&x=%C3%A9%26");
    }
}
