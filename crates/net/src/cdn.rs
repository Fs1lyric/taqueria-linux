//! Image downloads from Instagram's CDN over plain HTTPS (ureq). CDN URLs are signed and public,
//! so no cookies are sent; only Instagram's image hosts are allowed. Also update checks, from
//! GitHub only.

use std::sync::OnceLock;
use std::time::Duration;

/// Largest image we accept; feed photos are ~100–400 KB.
const MAX_BYTES: usize = 16 * 1024 * 1024;

/// Hosts images may come from (`scontent-*.cdninstagram.com`, `instagram.*.fna.fbcdn.net`, …).
pub fn allowed(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/').map(|(h, p)| (h, p)).unwrap_or((rest, ""));
    // cdn.fbsbx.com: voice notes and GIF files.
    let ok = !host.contains([':', '@']) && (host.ends_with(".cdninstagram.com") || host.ends_with(".fbcdn.net") || host == "cdn.fbsbx.com");
    ok.then_some((host, path))
}

fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        let config = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).user_agent("taqueria").http_status_as_error(false).build();
        config.into()
    })
}

/// Blocking GET of an allowed CDN URL. Call from a worker thread.
pub fn get(url: &str) -> Result<Vec<u8>, String> {
    let (host, path) = allowed(url).ok_or_else(|| "not an Instagram CDN URL".to_owned())?;
    // JPEG decodes everywhere; ask for it rather than HEIC/AVIF.
    fetch(host, path, "image/jpeg,image/webp;q=0.9,*/*;q=0.5", MAX_BYTES)
}

/// Blocking GET from GitHub (release info and downloads; ureq follows GitHub's redirect to its
/// download host). Call from a worker thread.
pub fn get_github(url: &str, max: usize) -> Result<Vec<u8>, String> {
    let rest = url.strip_prefix("https://").ok_or("not https")?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    if !matches!(host, "api.github.com" | "github.com") {
        return Err(format!("{host} isn't GitHub"));
    }
    fetch(host, path, "application/vnd.github+json, application/octet-stream", max)
}

fn fetch(host: &str, path: &str, accept: &str, max: usize) -> Result<Vec<u8>, String> {
    let resp = agent().get(&format!("https://{host}/{path}")).header("Accept", accept).call().map_err(|e| format!("{host}: {e}"))?;
    let status = resp.status().as_u16();
    if status != 200 {
        return Err(format!("HTTP {status}"));
    }
    // +1 so a body of exactly `max` passes and anything bigger is caught.
    let out = resp.into_body().into_with_config().limit(max as u64 + 1).read_to_vec().map_err(|e| format!("read: {e}"))?;
    if out.len() > max {
        return Err("response too large".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::allowed;

    #[test]
    fn only_instagram_image_hosts() {
        assert_eq!(allowed("https://scontent-ams2-1.cdninstagram.com/v/t51/x.jpg?a=1"), Some(("scontent-ams2-1.cdninstagram.com", "v/t51/x.jpg?a=1")));
        assert!(allowed("https://instagram.ftbs3-1.fna.fbcdn.net/v/a.jpg").is_some());
        for bad in [
            "http://scontent.cdninstagram.com/x.jpg",
            "https://evil.com/cdninstagram.com/x.jpg",
            "https://cdninstagram.com.evil.com/x",
            "https://user@scontent.cdninstagram.com/x",
            "https://scontent.cdninstagram.com:8443/x",
            "https://www.instagram.com/api/v1/",
        ] {
            assert!(allowed(bad).is_none(), "{bad}");
        }
    }
}
