//! The memory budget: taqueria plus every WebView2 process it
//! started, counted the way Task Manager's "Memory" column does (private working set).

use windows::Win32::{
    Foundation::CloseHandle,
    System::{
        Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS},
        ProcessStatus::{K32EmptyWorkingSet, K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2},
        Threading::{GetCurrentProcess, GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA},
    },
};

/// Private working set of this process and all its descendants, in bytes.
pub fn total() -> u64 {
    ours().into_iter().map(private_ws).sum()
}

/// This process and every process under it (WebView2's browser, renderers, GPU, …).
pub(crate) fn ours() -> Vec<u32> {
    let me = unsafe { GetCurrentProcessId() };
    let mut parents: Vec<(u32, u32)> = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return vec![me] };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                parents.push((e.th32ProcessID, e.th32ParentProcessID));
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    tree(me, &parents)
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

fn private_ws(pid: u32) -> u64 {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return 0 };
        let mut c = PROCESS_MEMORY_COUNTERS_EX2::default();
        let ok = K32GetProcessMemoryInfo(h, &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32).as_bool();
        let _ = CloseHandle(h);
        if ok { c.PrivateWorkingSetSize as u64 } else { 0 }
    }
}

/// Hand this process's untouched pages back to Windows (they fault back in if used again), so a
/// game gets the RAM. Pair with dropping caches first, or it only defers the cost.
pub fn trim_self() {
    unsafe {
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
}

/// `trim_self` for WebView2's processes too: Instagram's hidden pages keep most of their boot-time
/// heap resident, though the socket only touches a sliver of it afterwards.
pub fn trim_all() {
    trim_self();
    let me = unsafe { GetCurrentProcessId() };
    for pid in ours().into_iter().filter(|&p| p != me) {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                let _ = K32EmptyWorkingSet(h);
                let _ = CloseHandle(h);
            }
        }
    }
}

#[test]
fn tree_follows_children() {
    let p = [(1, 0), (2, 1), (3, 2), (4, 9), (5, 1)];
    let mut t = tree(1, &p);
    t.sort();
    assert_eq!(t, [1, 2, 3, 5]);
}
