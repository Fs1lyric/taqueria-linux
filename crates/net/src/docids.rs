//! Current Relay doc ids, read from the JavaScript bundles Instagram's live home page links to.
//! Instagram rotates doc ids (and the fields behind them) with each web deploy; ids captured once go
//! stale and the server answers `field_exception`. The web app learns them from modules like
//! `__d("<Name>_instagramRelayOperation",[],(function(…){…a.exports="<id>"})`, so we do the same.
//!
//! Resolved once per Instagram build (`client_revision`) and cached on disk; resolution runs on
//! background threads and never blocks a request (until it lands, calls use the fallbacks).

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use crate::cdn;

/// Every operation Lumen sends.
pub const OPERATIONS: &[&str] = &[
    "IGDirectReactionSendMutation",
    "IGDComposerRichContentGifsV2Query",
    "IGDComposerRichContentStickersV2Query",
    "IGDirectAnimatedMediaSendMutation",
    "IGDInboxInfoDeleteThreadDialogOffMsysMutation",
    "IGDMediaForwardPublisherMutation",
    "IGDirectEditMessageMutation",
    "IGDirectMediaSendMutation",
    "IGDirectMediaShareMutation",
    "IGDirectStoryShareReplyMutation",
    "IGDirectTextSendMutation",
    "IGDInboxTrayQuery",
    "IGDThreadListOffMsysPaginationQuery",
    "IGDMessageListOffMsysQuery",
    "IGDThreadDetailQuery",
    "IGDMessageRequestLeftRailStandaloneQuery",
    "PolarisActivityFeedStoriesViewQuery",
    "PolarisClipsTabDesktopPaginationQuery",
    "PolarisCommentActionsDeleteMutation",
    "PolarisDirectInboxQuery",
    "PolarisFeedTimelineRootV2Query",
    "PolarisKeywordSearchExplorePageRelayPaginationQuery",
    "PolarisLocationPageTabContentQuery",
    "PolarisPostCommentsContainerQuery",
    "PolarisPostLikedByListDialogQuery",
    "PolarisProfileNoteBubbleQuery",
    "PolarisProfilePageContentQuery",
    "PolarisProfilePostsQuery",
    "PolarisProfileRepostsTabContentQuery",
    "PolarisProfileRepostsTabContentRefetchQuery",
    "PolarisProfileStoryHighlightsTrayContentQuery",
    "PolarisProfileTaggedTabContentQuery",
    "PolarisSavedCollectionPickerQuery",
    "PolarisSearchBoxRefetchableQuery",
    "PolarisStoriesV3ReelPageStandaloneQuery",
    "PolarisStoriesV3SeenMutation",
    "PolarisStoriesV3TrayContainerQuery",
    "PolarisSuggestedUserListQuery",
    "useIGDMuteThreadMutation",
    "useIGDPinThreadMutation",
    "useIGDUnpinThreadMutation",
    "useIGDirectAcceptMessageRequestMutation",
    "useIGDMarkThreadAsReadMutation",
    "usePolarisCommentCreateMutation",
    "usePolarisCommentLikeMutation",
    "usePolarisCommentUnlikeMutation",
    "usePolarisCreateMediaRepostMutation",
    "usePolarisDeleteMediaRepostByMediaIDMutation",
    "usePolarisFollowUserFollowMutation",
    "usePolarisFollowUserUnfollowMutation",
    "usePolarisGetFollowListQuery",
    "usePolarisLikeMediaXIGLikeMutation",
    "usePolarisLikeMediaXIGUnlikeMutation",
    "usePolarisSaveMediaSaveMutation",
    "usePolarisSaveMediaUnsaveMutation",
    "usePolarisStoryLikesLikeMutation",
    "usePolarisStoryLikesUnlikeMutation",
];

const WORKERS: usize = 8;

#[derive(Default)]
pub struct DocIds {
    /// The `client_revision` the ids belong to, and the ids.
    state: Mutex<(String, HashMap<String, String>)>,
    resolving: Mutex<Option<String>>,
}

impl DocIds {
    pub fn get(&self, name: &str) -> Option<String> {
        self.state.lock().unwrap().1.get(name).cloned()
    }

    /// Provided variables `op` requires in this build, each with its value rule
    /// (`gkx:<id>`, `knob:<id>`, `qex`, `const:<json>`): `(variable key, rule)`.
    pub fn provided(&self, op: &str) -> Vec<(String, String)> {
        let state = self.state.lock().unwrap();
        let Some(names) = state.1.get(&format!("pv:{op}")) else { return Vec::new() };
        names
            .split(',')
            .filter(|n| !n.is_empty())
            .map(|n| (format!("__relay_internal__pv__{n}relayprovider"), state.1.get(&format!("rule:{n}")).cloned().unwrap_or_default()))
            .collect()
    }

    /// While a new Instagram build's ids are being resolved, wait (up to `timeout`) for them.
    /// Returns true if fresh ids arrived.
    pub fn wait_ready(&self, timeout: std::time::Duration) -> bool {
        let until = std::time::Instant::now() + timeout;
        loop {
            let pending = self.resolving.lock().unwrap().clone();
            match pending {
                Some(rev) if self.state.lock().unwrap().0 != rev => {}
                Some(_) => return true,
                None => return false,
            }
            if std::time::Instant::now() >= until {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }

    /// Make sure ids match `revision` (from the home page). Loads the disk cache if it matches;
    /// otherwise resolves in the background from the page's bundles. Cheap to call often.
    pub fn ensure(self: &Arc<Self>, revision: &str, page: &str) {
        if revision.is_empty() || self.state.lock().unwrap().0 == revision {
            return;
        }
        if let Some(ids) = load(revision) {
            *self.state.lock().unwrap() = (revision.to_owned(), ids);
            return;
        }
        {
            let mut r = self.resolving.lock().unwrap();
            if r.as_deref() == Some(revision) {
                return;
            }
            *r = Some(revision.to_owned());
        }
        let urls = bundle_urls(page);
        let (this, revision) = (self.clone(), revision.to_owned());
        std::thread::Builder::new()
            .name("doc-ids".into())
            .spawn(move || {
                let ids = resolve(&urls);
                // Some operations live in bundles the home page loads on demand; those keep their
                // fallback id. A partial result is still worth caching for this build.
                if !ids.is_empty() {
                    save(&revision, &ids);
                }
                let missing: Vec<&str> = OPERATIONS.iter().copied().filter(|o| !ids.contains_key(*o)).collect();
                eprintln!("[net] doc ids for build {revision}: {}/{} resolved from {} bundles; not found: {missing:?}", OPERATIONS.len() - missing.len(), OPERATIONS.len(), urls.len());
                *this.state.lock().unwrap() = (revision, ids);
                *this.resolving.lock().unwrap() = None;
            })
            .expect("spawn doc-ids thread");
    }
}

/// Script URLs in the page; they appear plain and JSON-escaped (`https:\/\/…`).
pub fn bundle_urls(page: &str) -> Vec<String> {
    let body = page.replace("\\/", "/");
    let mut urls: Vec<String> = body
        .split("https://static.cdninstagram.com/rsrc.php")
        .skip(1)
        .map(|part| part.chars().take_while(|c| !matches!(c, '"' | '\'' | ' ' | '\\')).collect::<String>())
        .filter(|tail| tail.ends_with(".js"))
        .map(|tail| format!("https://static.cdninstagram.com/rsrc.php{tail}"))
        .collect();
    urls.sort();
    urls.dedup();
    urls
}

/// Add `new` into `found`; `pv:` lists are unioned (one op's variables can be split across modules
/// and bundles), everything else is replaced.
fn merge(found: &mut HashMap<String, String>, new: HashMap<String, String>) {
    for (k, v) in new {
        if k.starts_with("pv:")
            && let Some(old) = found.get(&k)
        {
            let mut all: Vec<&str> = old.split(',').chain(v.split(',')).filter(|n| !n.is_empty()).collect();
            all.sort();
            all.dedup();
            let joined = all.join(",");
            found.insert(k, joined);
        } else {
            found.insert(k, v);
        }
    }
}

/// From one bundle, for each of our operations: its doc id (`<Name>`), the provided variables its
/// `$Parameters` module declares (`pv:<Name>` = comma list), and for every `X.relayprovider` module
/// how to get its value (`rule:X`).
pub fn find_ids(js: &str, out: &mut HashMap<String, String>) {
    let module_at = |i: usize| {
        let end = js[i + 4..].find("__d(\"").map_or(js.len(), |e| i + 4 + e);
        &js[i..end]
    };
    for name in OPERATIONS {
        if let Some(i) = js.find(&format!("__d(\"{name}_instagramRelayOperation\"")) {
            let module = module_at(i);
            if let Some(id) = module.split("exports=\"").nth(1).and_then(|x| x.split('"').next()).filter(|id| id.bytes().all(|b| b.is_ascii_digit())) {
                out.insert((*name).to_owned(), id.to_owned());
            }
        }
        // The variable list sits in `$Parameters` or, for some operations, inline in `<Name>.graphql`.
        for module in ["$Parameters", ".graphql"] {
            if let Some(i) = js.find(&format!("__d(\"{name}{module}\"")) {
                let names = module_at(i)
                    .split("__relay_internal__pv__")
                    .skip(1)
                    .filter_map(|p| p.split("relayprovider").next())
                    .filter(|n| n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                    .collect::<Vec<_>>()
                    .join(",");
                merge(out, HashMap::from([(format!("pv:{name}"), names)]));
            }
        }
    }
    for part in js.split("__d(\"").skip(1) {
        let Some((provider, _)) = part.split_once(".relayprovider\"") else { continue };
        if provider.len() > 80 || !provider.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            continue;
        }
        let body = part.split("get:function(){return ").nth(1).and_then(|b| b.split('}').next()).unwrap_or("");
        out.insert(format!("rule:{provider}"), rule(body));
    }
}

/// `r("gkx")("123")` → `gkx:123`, `r("justknobx")._("14")` → `knob:14`, `r("qex")…` → `qex` (absent from
/// the page: false), `!0`/`!1`/numbers → `const:…`; anything else → `qex` (false).
fn rule(body: &str) -> String {
    if body.contains("r(\"gkx\")(\"") {
        if let Some(id) = body.split("r(\"gkx\")(\"").nth(1).and_then(|x| x.split('"').next()) {
            return format!("gkx:{id}");
        }
    }
    if body.contains("r(\"justknobx\")._(\"") {
        if let Some(id) = body.split("r(\"justknobx\")._(\"").nth(1).and_then(|x| x.split('"').next()) {
            return format!("knob:{id}");
        }
    }
    match body.trim() {
        "!0" => "const:true".into(),
        "!1" => "const:false".into(),
        n if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => format!("const:{n}"),
        _ => "qex".into(),
    }
}

fn resolve(urls: &[String]) -> HashMap<String, String> {
    let found = Mutex::new(HashMap::new());
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..WORKERS {
            // Every bundle is read: parameters and providers can sit anywhere.
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(url) = urls.get(i) else { return };
                    if let Ok(bytes) = cdn::get(url) {
                        let mut local = HashMap::new();
                        find_ids(&String::from_utf8_lossy(&bytes), &mut local);
                        merge(&mut found.lock().unwrap(), local);
                    }
                }
            });
        }
    });
    found.into_inner().unwrap()
}

fn cache_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("Lumen").join("doc_ids.json")
}

/// Bump when what `find_ids` extracts changes, so caches from older Lumen builds are redone.
const FORMAT: u64 = 3;

fn load(revision: &str) -> Option<HashMap<String, String>> {
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(cache_path()).ok()?).ok()?;
    if v["revision"].as_str()? != revision || v["format"].as_u64() != Some(FORMAT) {
        return None;
    }
    let ids: HashMap<String, String> = v["ids"].as_object()?.iter().filter_map(|(k, x)| Some((k.clone(), x.as_str()?.to_owned()))).collect();
    (!ids.is_empty()).then_some(ids)
}

fn save(revision: &str, ids: &HashMap<String, String>) {
    let v = serde_json::json!({ "revision": revision, "format": FORMAT, "ids": ids });
    let path = cache_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, v.to_string());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_ids_and_urls() {
        let js = r#"x;__d("PolarisProfilePostsQuery_instagramRelayOperation",[],(function(t,n,r,o,a,i){a.exports="28799618243050172"}),null);__d("Other_instagramRelayOperation",[],(function(t,n,r,o,a,i){a.exports="1"}),null);"#;
        let mut out = HashMap::new();
        find_ids(js, &mut out);
        assert_eq!(out.get("PolarisProfilePostsQuery").map(String::as_str), Some("28799618243050172"));
        assert_eq!(out.len(), 1, "only our operations");

        let page = r#"<script src="https://static.cdninstagram.com/rsrc.php/v4/a.js"></script>{"u":"https:\/\/static.cdninstagram.com\/rsrc.php\/v4i\/b.js"}"https://static.cdninstagram.com/rsrc.php/v4/a.js""#;
        assert_eq!(bundle_urls(page), vec!["https://static.cdninstagram.com/rsrc.php/v4/a.js", "https://static.cdninstagram.com/rsrc.php/v4i/b.js"]);
    }

    #[test]
    fn finds_parameters_and_provider_rules() {
        let js = concat!(
            r#"__d("PolarisProfilePostsQuery$Parameters",["A.relayprovider"],(function(t,n){var e={params:{id:"1",providedVariables:{__relay_internal__pv__Arelayprovider:n("A.relayprovider"),__relay_internal__pv__B_Xrelayprovider:n("B_X.relayprovider")}}};}),null);"#,
            r#"__d("PolarisProfilePostsQuery.graphql",[],(function(t,n){var e={params:{providedVariables:{__relay_internal__pv__Crelayprovider:n("C.relayprovider")}}};}),null);"#,
            r#"__d("A.relayprovider",["gkx"],(function(t,n,r){var e={get:function(){return r("gkx")("10887")}};}),98);"#,
            r#"__d("B_X.relayprovider",[],(function(t,n,r){var e={get:function(){return r("justknobx")._("14")}};}),98);"#,
            r#"__d("C.relayprovider",[],(function(t,n,r){var e={get:function(){return 20}};}),66);"#,
            r#"__d("D.relayprovider",[],(function(t,n,r){var e={get:function(){return r("qex")._("1614")===!0}};}),66);"#,
        );
        let mut out = HashMap::new();
        find_ids(js, &mut out);
        assert_eq!(out.get("pv:PolarisProfilePostsQuery").map(String::as_str), Some("A,B_X,C"));
        assert_eq!(out.get("rule:A").map(String::as_str), Some("gkx:10887"));
        assert_eq!(out.get("rule:B_X").map(String::as_str), Some("knob:14"));
        assert_eq!(out.get("rule:C").map(String::as_str), Some("const:20"));
        assert_eq!(out.get("rule:D").map(String::as_str), Some("qex"));
        let d = DocIds::default();
        *d.state.lock().unwrap() = ("r".into(), out);
        assert_eq!(d.provided("PolarisProfilePostsQuery")[1], ("__relay_internal__pv__B_Xrelayprovider".to_owned(), "knob:14".to_owned()));
    }

    #[test]
    fn operations_cover_every_op_constant() {
        let src = include_str!("api.rs");
        for line in src.lines().filter(|l| l.trim_start().starts_with("pub const") && l.contains(": Op = (\"")) {
            let name = line.split(": Op = (\"").nth(1).unwrap().split('"').next().unwrap();
            assert!(OPERATIONS.contains(&name), "{name} missing from OPERATIONS");
        }
    }
}
