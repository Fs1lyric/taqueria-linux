//! Sign in through the user's default browser instead of an embedded WebKit window.
//!
//! The login page opens with `xdg-open`. Once the user has signed in there, Instagram's session
//! cookies are read from the browser's Firefox profile (copied first, since Firefox keeps the
//! database locked) and handed to WebKit's cookie store. Nothing leaves this machine.

use std::path::{Path, PathBuf};
use std::process::Command;

/// One cookie as Firefox stores it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BrowserCookie {
    pub name: String,
    pub value: String,
    pub host: String,
    pub path: String,
    /// Unix seconds.
    pub expiry: i64,
    pub secure: bool,
    pub http_only: bool,
    /// Firefox's sameSite: 0 none, 1 lax, 2 strict; 256 means unset (treated as lax).
    pub same_site: i32,
}

/// Open the login page in the user's default browser.
pub(crate) fn open(url: &str) -> Result<(), String> {
    Command::new("xdg-open").arg(url).spawn().map(|_| ()).map_err(|e| format!("couldn't open the browser: {e}"))
}

/// Firefox profile folders that may hold the session, the default one first.
pub(crate) fn profiles(home: &Path) -> Vec<PathBuf> {
    let root = home.join(".mozilla/firefox");
    let mut out = Vec::new();
    let mut push = |p: PathBuf| {
        if !out.contains(&p) && p.join("cookies.sqlite").exists() {
            out.push(p);
        }
    };
    // installs.ini names the profile the installed Firefox actually opens.
    if let Ok(ini) = std::fs::read_to_string(root.join("installs.ini")) {
        for v in ini_values(&ini, "Default") {
            push(resolve(&root, &v));
        }
    }
    if let Ok(ini) = std::fs::read_to_string(root.join("profiles.ini")) {
        for v in ini_values(&ini, "Path") {
            push(resolve(&root, &v));
        }
    }
    out
}

fn resolve(root: &Path, p: &str) -> PathBuf {
    let p = Path::new(p);
    if p.is_absolute() { p.to_path_buf() } else { root.join(p) }
}

fn ini_values(ini: &str, key: &str) -> Vec<String> {
    ini.lines()
        .filter_map(|l| l.trim().split_once('='))
        .filter(|(k, _)| k.trim() == key)
        .map(|(_, v)| v.trim().to_owned())
        .filter(|v| !v.is_empty() && v != "1" && v != "0")
        .collect()
}

const SEP: char = '\u{1f}';

/// Instagram's cookies from one Firefox profile.
pub(crate) fn read_cookies(profile: &Path) -> Result<Vec<BrowserCookie>, String> {
    // Copy the database with its write-ahead log: Firefox holds a lock, and fresh logins sit in the WAL.
    let tmp = std::env::temp_dir().join(format!("taqueria-cookies-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let db = tmp.join("cookies.sqlite");
    std::fs::copy(profile.join("cookies.sqlite"), &db).map_err(|e| format!("couldn't copy cookies: {e}"))?;
    let wal = profile.join("cookies.sqlite-wal");
    let tmp_wal = tmp.join("cookies.sqlite-wal");
    let _ = std::fs::remove_file(&tmp_wal);
    if wal.exists() {
        let _ = std::fs::copy(&wal, &tmp_wal);
    }
    let out = Command::new("sqlite3")
        .arg("-separator")
        .arg(SEP.to_string())
        .arg(&db)
        .arg(
            "SELECT name, value, host, path, expiry, isSecure, isHttpOnly, sameSite FROM moz_cookies \
             WHERE (host = 'instagram.com' OR host LIKE '%.instagram.com') AND originAttributes = ''",
        )
        .output();
    let _ = std::fs::remove_dir_all(&tmp);
    let out = out.map_err(|e| format!("sqlite3 is needed to read the browser's cookies: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    Ok(parse_rows(&String::from_utf8_lossy(&out.stdout)))
}

pub(crate) fn parse_rows(raw: &str) -> Vec<BrowserCookie> {
    raw.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split(SEP).collect();
            if f.len() != 8 || f[0].is_empty() {
                return None;
            }
            let expiry: i64 = f[4].parse().ok()?;
            Some(BrowserCookie {
                name: f[0].to_owned(),
                value: f[1].to_owned(),
                host: f[2].to_owned(),
                path: f[3].to_owned(),
                // Newer Firefox stores milliseconds.
                expiry: if expiry > 100_000_000_000 { expiry / 1000 } else { expiry },
                secure: f[5] == "1",
                http_only: f[6] == "1",
                same_site: f[7].parse().unwrap_or(256),
            })
        })
        .collect()
}

/// The signed-in user's id, when these cookies hold a live session.
pub(crate) fn session_user(cookies: &[BrowserCookie], now: i64) -> Option<String> {
    let live = |n: &str| cookies.iter().find(|c| c.name == n && !c.value.is_empty() && c.expiry > now);
    live("sessionid")?;
    Some(live("ds_user_id").map(|c| c.value.clone()).unwrap_or_default())
}

/// The first profile with a live Instagram session, and its cookies.
pub(crate) fn find_session(home: &Path, now: i64) -> Option<(String, Vec<BrowserCookie>)> {
    profiles(home).into_iter().find_map(|p| {
        let cookies = read_cookies(&p).ok()?;
        let user = session_user(&cookies, now)?;
        Some((user, cookies))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(name: &str, value: &str, expiry: i64) -> BrowserCookie {
        BrowserCookie {
            name: name.into(),
            value: value.into(),
            host: ".instagram.com".into(),
            path: "/".into(),
            expiry,
            secure: true,
            http_only: true,
            same_site: 0,
        }
    }

    #[test]
    fn rows_parse_and_milliseconds_become_seconds() {
        let raw = format!("sessionid{SEP}abc{SEP}.instagram.com{SEP}/{SEP}1824828655835{SEP}1{SEP}1{SEP}0\nbad line\n");
        let rows = parse_rows(&raw);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].expiry, 1824828655);
        assert!(rows[0].secure && rows[0].http_only);
    }

    #[test]
    fn a_session_needs_a_live_sessionid() {
        let now = 1_000;
        assert_eq!(session_user(&[cookie("csrftoken", "x", 2_000)], now), None);
        assert_eq!(session_user(&[cookie("sessionid", "x", 500)], now), None);
        let live = [cookie("sessionid", "x", 2_000), cookie("ds_user_id", "42", 2_000)];
        assert_eq!(session_user(&live, now).as_deref(), Some("42"));
    }

    #[test]
    fn profiles_follow_installs_then_profiles_ini() {
        let home = std::env::temp_dir().join(format!("taqueria-ff-{}", std::process::id()));
        let root = home.join(".mozilla/firefox");
        for p in ["main.default", "other"] {
            std::fs::create_dir_all(root.join(p)).unwrap();
            std::fs::write(root.join(p).join("cookies.sqlite"), b"").unwrap();
        }
        std::fs::write(root.join("installs.ini"), "[ABC]\nDefault=main.default\nLocked=1\n").unwrap();
        std::fs::write(root.join("profiles.ini"), "[Profile0]\nPath=other\nIsRelative=1\n[Profile1]\nPath=main.default\nDefault=1\n").unwrap();
        assert_eq!(profiles(&home), vec![root.join("main.default"), root.join("other")]);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn reads_a_real_cookie_database_with_its_wal() {
        let dir = std::env::temp_dir().join(format!("taqueria-ffdb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("cookies.sqlite");
        let sql = "PRAGMA journal_mode=WAL; \
            CREATE TABLE moz_cookies (id INTEGER PRIMARY KEY, originAttributes TEXT NOT NULL DEFAULT '', name TEXT, value TEXT, host TEXT, path TEXT, expiry INTEGER, isSecure INTEGER, isHttpOnly INTEGER, sameSite INTEGER); \
            INSERT INTO moz_cookies (name,value,host,path,expiry,isSecure,isHttpOnly,sameSite) VALUES \
              ('sessionid','s3cret','.instagram.com','/',4102444800000,1,1,0), \
              ('ds_user_id','42','.instagram.com','/',4102444800000,1,0,0), \
              ('other','x','.example.com','/',4102444800000,1,0,0);";
        let ok = Command::new("sqlite3").arg(&db).arg(sql).status().map(|s| s.success()).unwrap_or(false);
        if !ok {
            eprintln!("sqlite3 not installed; skipping");
            return;
        }
        let rows = read_cookies(&dir).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(session_user(&rows, 0).as_deref(), Some("42"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
