//! The memory budget: taqueria plus every WebKit process it started (web and network
//! processes), counted as private resident memory (`RssAnon` in `/proc/<pid>/status`), the
//! closest Linux match to Task Manager's "Memory" column.

/// Private resident memory of this process and all its descendants, in bytes.
pub fn total() -> u64 {
    ours().into_iter().map(private_rss).sum()
}

/// This process and every process under it (WebKit's web and network processes, …).
pub(crate) fn ours() -> Vec<u32> {
    let me = std::process::id();
    let parents: Vec<(u32, u32)> = std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            let stat = std::fs::read_to_string(e.path().join("stat")).ok()?;
            Some((pid, parent_from_stat(&stat)?))
        })
        .collect();
    tree(me, &parents)
}

/// The parent pid in a `/proc/<pid>/stat` line. The command name sits in parentheses and may
/// itself hold spaces or ')', so parse from the last ')'.
fn parent_from_stat(stat: &str) -> Option<u32> {
    let rest = &stat[stat.rfind(')')? + 1..];
    // Fields after the name: state, ppid, …
    rest.split_whitespace().nth(1)?.parse().ok()
}

/// `root` and everything below it in a (pid, parent) list.
fn tree(root: u32, parents: &[(u32, u32)]) -> Vec<u32> {
    let mut ids = vec![root];
    let mut i = 0;
    while i < ids.len() {
        let p = ids[i];
        let kids: Vec<u32> = parents.iter().filter(|(c, par)| *par == p && *c != p && !ids.contains(c)).map(|(c, _)| *c).collect();
        ids.extend(kids);
        i += 1;
    }
    ids
}

fn private_rss(pid: u32) -> u64 {
    std::fs::read_to_string(format!("/proc/{pid}/status")).ok().and_then(|s| rss_anon_from_status(&s)).unwrap_or(0)
}

/// `RssAnon:   12345 kB` → bytes.
fn rss_anon_from_status(status: &str) -> Option<u64> {
    let line = status.lines().find(|l| l.starts_with("RssAnon:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}

/// Hand freed heap pages back to the kernel, so a game gets the RAM. Pair with dropping caches
/// first, or there is little to give back.
pub fn trim_self() {
    // SAFETY: malloc_trim only walks glibc's own heap; 0 = keep no extra padding.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// `trim_self`. WebKit's own processes manage their memory themselves (they get memory-pressure
/// signals from the kernel), and Linux has no way to empty another process's working set.
pub fn trim_all() {
    trim_self();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_follows_children() {
        let p = [(1, 0), (2, 1), (3, 2), (4, 9), (5, 1)];
        let mut t = tree(1, &p);
        t.sort();
        assert_eq!(t, [1, 2, 3, 5]);
    }

    #[test]
    fn parent_survives_odd_process_names() {
        assert_eq!(parent_from_stat("42 (taqueria) S 7 42 42 0 -1"), Some(7));
        assert_eq!(parent_from_stat("43 (Web Content) (x)) R 42 1 1"), Some(42));
        assert_eq!(parent_from_stat("garbage"), None);
    }

    #[test]
    fn reads_rss_anon() {
        assert_eq!(rss_anon_from_status("Name:\tx\nRssAnon:\t    2048 kB\nRssFile: 9 kB\n"), Some(2 * 1024 * 1024));
        assert_eq!(rss_anon_from_status("Name:\tx\n"), None);
    }

    #[test]
    fn counts_this_process() {
        assert!(ours().contains(&std::process::id()));
        assert!(total() > 0);
    }
}
