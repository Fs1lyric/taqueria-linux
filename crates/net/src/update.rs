//! Self-update. Upstream taqueria updates itself from its Windows installer releases; the Linux
//! port is updated by its install script instead, so `check` never finds anything. The release
//! parsing stays (tested) in case Linux builds get published releases later.

use std::path::PathBuf;

use serde_json::Value;
use sha2::{Digest, Sha256};

const LATEST: &str = "https://api.github.com/repos/3otxe/taqueria/releases/latest";
const ASSET: &str = "taqueria-setup.exe";
/// The installer is ~32 MB; anything far past that isn't ours.
const MAX_SETUP: usize = 200 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub sha256: String,
    /// What changed: the release notes' lines, without the build footer.
    pub notes: Vec<String>,
}

/// The release's version and its setup download. `None` without a setup or a published digest
/// (nothing unverifiable gets run).
pub fn parse_latest(v: &Value) -> Option<Release> {
    let version = v["tag_name"].as_str()?.trim_start_matches('v').to_owned();
    let asset = v["assets"].as_array()?.iter().find(|a| a["name"] == ASSET)?;
    let url = asset["browser_download_url"].as_str()?.to_owned();
    let sha256 = asset["digest"].as_str()?.strip_prefix("sha256:")?.to_ascii_lowercase();
    Some(Release { version, url, sha256, notes: notes(v["body"].as_str().unwrap_or("")) })
}

/// The notes' own lines: the Actions footer (build log, sha256, verify command) is for GitHub only.
fn notes(body: &str) -> Vec<String> {
    body.lines()
        .take_while(|l| !l.starts_with("built by github actions"))
        .map(|l| l.trim().trim_start_matches(['-', '*']).trim().to_owned())
        .filter(|l| !l.is_empty())
        .collect()
}

/// `remote` is a later version than `local` ("0.1.10" > "0.1.9").
pub fn newer(remote: &str, local: &str) -> bool {
    let parts = |s: &str| s.split('.').map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    parts(remote) > parts(local)
}

/// A release newer than this build, if there is one. Blocking; call from a worker.
pub fn check() -> Result<Option<Release>, String> {
    if cfg!(target_os = "linux") {
        return Ok(None);
    }
    let body = crate::cdn::get_github(LATEST, 1024 * 1024)?;
    let v: Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    Ok(parse_latest(&v).filter(|r| newer(&r.version, env!("CARGO_PKG_VERSION"))))
}

/// Download the release's setup into `%LOCALAPPDATA%\Lumen\updates` and verify it. Blocking.
/// shortcut: holds the whole download in memory (~32 MB, briefly), stream to disk if it grows.
pub fn download(r: &Release) -> Result<PathBuf, String> {
    let bytes = crate::cdn::get_github(&r.url, MAX_SETUP)?;
    let got: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    if got != r.sha256 {
        return Err("download didn't match its published checksum".into());
    }
    let dir = crate::data_dir().join("updates");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // Older downloads are done with.
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let _ = std::fs::remove_file(e.path());
    }
    let path = dir.join(format!("taqueria-setup-{}.exe", r.version));
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Start the downloaded installer. It closes this app, installs over it and starts the new one.
pub fn apply(setup: &std::path::Path) -> std::io::Result<()> {
    std::process::Command::new(setup).spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_release_parsing() {
        assert!(newer("0.1.10", "0.1.9") && newer("0.2.0", "0.1.99") && !newer("0.1.1", "0.1.1") && !newer("0.1.0", "0.1.1"));
        let v = serde_json::json!({"tag_name": "v0.1.2", "assets": [
            {"name": "other.zip", "browser_download_url": "https://github.com/x", "digest": "sha256:aa"},
            {"name": "taqueria-setup.exe", "browser_download_url": "https://github.com/3otxe/taqueria/releases/download/v0.1.2/taqueria-setup.exe", "digest": "sha256:AB12"}]});
        assert_eq!(parse_latest(&v), Some(Release { version: "0.1.2".into(), url: "https://github.com/3otxe/taqueria/releases/download/v0.1.2/taqueria-setup.exe".into(), sha256: "ab12".into(), notes: vec![] }));
        assert_eq!(notes("- clicks work now\n\nreadme\n\n\nbuilt by github actions from abc\n\nsha256 `x`"), ["clicks work now", "readme"]);
        let no_digest = serde_json::json!({"tag_name": "v9", "assets": [{"name": "taqueria-setup.exe", "browser_download_url": "https://github.com/x"}]});
        assert_eq!(parse_latest(&no_digest), None, "nothing unverifiable");
    }
}
