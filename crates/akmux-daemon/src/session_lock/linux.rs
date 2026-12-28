//! Linux read-only `/proc/locks` and `/proc/<pid>/fd` external session lock detector.

#[cfg(target_os = "linux")]
use std::collections::{HashMap, HashSet};
#[cfg(target_os = "linux")]
use std::path::Path;
#[cfg(target_os = "linux")]
use std::sync::{Mutex, OnceLock};
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
use akmux_protocol::AgentKind;

#[cfg(target_os = "linux")]
use super::{classify_external_agent_process, comm_may_be_agent, ExternalSessionLock};
#[cfg(target_os = "linux")]
use crate::history::NativeHistoryRoots;

#[cfg(target_os = "linux")]
#[derive(Clone)]
struct CachedExternalAgentProc
{
    pid: u32,
    agent: AgentKind,
    app_name: String,
    argv: Vec<String>,
}

#[cfg(target_os = "linux")]
fn snapshot_external_agent_procs(fresh: bool) -> Vec<CachedExternalAgentProc>
{
    static PROC_CACHE: OnceLock<Mutex<(Instant, Vec<CachedExternalAgentProc>)>> = OnceLock::new();
    let cache = PROC_CACHE.get_or_init(|| Mutex::new((Instant::now() - Duration::from_secs(60), Vec::new())));
    if !fresh {
        if let Ok(guard) = cache.lock() {
            if guard.0.elapsed() < Duration::from_millis(1200) {
                return guard.1.clone();
            }
        }
    }

    let own_pid = std::process::id();
    let mut descendants_cache: Option<HashSet<u32>> = None;
    let mut found = Vec::new();

    if let Ok(proc_entries) = std::fs::read_dir("/proc") {
        for entry in proc_entries.flatten() {
            let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
                continue;
            };
            if pid == own_pid {
                continue;
            }
            let proc_dir = entry.path();
            let Ok(comm) = std::fs::read_to_string(proc_dir.join("comm")) else {
                continue;
            };
            if !AgentKind::ALL.iter().any(|&a| comm_may_be_agent(a, &comm)) {
                continue;
            }
            let Ok(raw_cmd) = std::fs::read(proc_dir.join("cmdline")) else {
                continue;
            };
            if raw_cmd.is_empty() {
                continue;
            }
            let argv: Vec<String> = raw_cmd
                .split(|&b| b == 0)
                .filter(|s| !s.is_empty())
                .map(|s| String::from_utf8_lossy(s).into_owned())
                .collect();
            let Some(first_arg) = argv.first() else {
                continue;
            };
            for agent in AgentKind::ALL {
                if let Some(app_name) = classify_external_agent_process(agent, first_arg, &argv, Some(&comm)) {
                    let set = descendants_cache.get_or_insert_with(|| collect_linux_descendant_pids(own_pid));
                    if !set.contains(&pid) {
                        found.push(CachedExternalAgentProc {
                            pid,
                            agent,
                            app_name,
                            argv: argv.clone(),
                        });
                    }
                    break;
                }
            }
        }
    }

    if let Ok(mut guard) = cache.lock() {
        *guard = (Instant::now(), found.clone());
    }
    found
}

#[cfg(target_os = "linux")]
pub(super) fn detect_linux_proc_lock(agent: AgentKind, sid: &str, source_path: Option<&str>, roots: &NativeHistoryRoots, fresh: bool) -> Option<ExternalSessionLock>
{
    let own_pid = std::process::id();
    let mut descendants_cache: Option<HashSet<u32>> = None;

    // 0. Authoritative kernel FLOCK/POSIX lock check on Antigravity `presence/<sid>.lock`
    // and `conversations/<sid>.db` (binary-name-independent, catches freshly opened CLI sessions).
    if agent == AgentKind::Antigravity {
        let presence_lock = roots.agy_home.join("presence").join(format!("{sid}.lock"));
        if let Some(lock) = detect_linux_kernel_file_lock(&presence_lock, agent, own_pid, &mut descendants_cache) {
            return Some(lock);
        }
        let conv_db = roots.agy_home.join("conversations").join(format!("{sid}.db"));
        if let Some(lock) = detect_linux_kernel_file_lock(&conv_db, agent, own_pid, &mut descendants_cache) {
            return Some(lock);
        }
    }

    let mut canonical_source: Option<Option<String>> = None;
    let agy_brain_marker = (agent == AgentKind::Antigravity).then(|| format!("/brain/{sid}"));
    let agy_presence_marker = (agent == AgentKind::Antigravity).then(|| format!("/presence/{sid}.lock"));
    let agy_conv_db_marker = (agent == AgentKind::Antigravity).then(|| format!("/conversations/{sid}.db"));

    for proc_info in snapshot_external_agent_procs(fresh).into_iter().filter(|p| p.agent == agent) {
        let proc_dir = format!("/proc/{}", proc_info.pid);
        if !Path::new(&proc_dir).is_dir() {
            continue;
        }

        // 1. Direct CLI argument match (e.g. `codex resume <sid>`, `agy --resume <sid>`, `pi --session ...<sid>...`)
        if proc_info.argv.iter().skip(1).any(|arg| arg.contains(sid)) {
            return Some(ExternalSessionLock { app_name: proc_info.app_name });
        }

        // 2. Open file descriptors referencing this session's lock, conversation DB, rollout, or brain directory
        if let Ok(fds) = std::fs::read_dir(format!("{proc_dir}/fd")) {
            let canon_src = canonical_source.get_or_insert_with(|| source_path.and_then(|p| std::fs::canonicalize(p).ok()).map(|p| p.to_string_lossy().into_owned()));
            for fd_entry in fds.flatten() {
                let Ok(target) = std::fs::read_link(fd_entry.path()) else {
                    continue;
                };
                let target_str = target.to_string_lossy();
                if let Some(ref src) = canon_src {
                    if target_str == *src {
                        return Some(ExternalSessionLock { app_name: proc_info.app_name });
                    }
                }
                if agy_presence_marker.as_deref().is_some_and(|m| target_str.ends_with(m))
                    || agy_conv_db_marker.as_deref().is_some_and(|m| target_str.contains(m))
                    || agy_brain_marker.as_deref().is_some_and(|m| target_str.contains(m))
                {
                    return Some(ExternalSessionLock { app_name: proc_info.app_name });
                }
                if target_str.contains(sid) && (target_str.ends_with(".jsonl") || target_str.ends_with(".lock") || target_str.contains("sessions")) {
                    return Some(ExternalSessionLock { app_name: proc_info.app_name });
                }
            }
        }
    }

    // 3. Explicit PID lockfile beside `source_path` (when present)
    if let Some(src) = source_path {
        if let Some(parent) = Path::new(src).parent() {
            for candidate in [parent.join(".lock"), parent.join("session.lock"), Path::new(&format!("{src}.lock")).to_path_buf()] {
                if let Ok(raw) = std::fs::read_to_string(&candidate) {
                    if let Ok(lock_pid) = raw.trim().parse::<u32>() {
                        if lock_pid != own_pid && Path::new(&format!("/proc/{lock_pid}")).is_dir() {
                            let descendants = descendants_cache.get_or_insert_with(|| collect_linux_descendant_pids(own_pid));
                            if !descendants.contains(&lock_pid) {
                                return Some(ExternalSessionLock {
                                    app_name: agent.display_name().to_owned(),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    None
}

/// Checks `/proc/locks` for any active kernel lock on `lock_file` held by a PID outside
/// `akmuxd`'s own process tree. Matches by inode first (Btrfs subvolumes report a different
/// `st_dev` than `/proc/locks`'s superblock `s_dev`) and confirms via `/proc/<pid>/fd`.
#[cfg(target_os = "linux")]
fn detect_linux_kernel_file_lock(lock_file: &Path, agent: AgentKind, own_pid: u32, descendants_cache: &mut Option<HashSet<u32>>) -> Option<ExternalSessionLock>
{
    use std::os::unix::fs::MetadataExt;

    let meta = std::fs::metadata(lock_file).ok()?;
    let target_ino = meta.ino();
    let target_canon = std::fs::canonicalize(lock_file).ok().map(|p| p.to_string_lossy().into_owned());
    let locks_raw = std::fs::read_to_string("/proc/locks").ok()?;

    for pid in parse_proc_locks_pids_for_inode(&locks_raw, target_ino) {
        if pid == own_pid || pid == 0 {
            continue;
        }
        let descendants = descendants_cache.get_or_insert_with(|| collect_linux_descendant_pids(own_pid));
        if descendants.contains(&pid) {
            continue;
        }
        if !pid_holds_path_open(pid, target_canon.as_deref(), lock_file) {
            continue;
        }
        let app_name = read_linux_app_name(pid, agent);
        return Some(ExternalSessionLock { app_name });
    }
    None
}

#[cfg(target_os = "linux")]
fn pid_holds_path_open(pid: u32, canonical_target: Option<&str>, raw_target: &Path) -> bool
{
    let Ok(fds) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
        return false;
    };
    let raw_str = raw_target.to_string_lossy();
    for entry in fds.flatten() {
        let Ok(link) = std::fs::read_link(entry.path()) else {
            continue;
        };
        let s = link.to_string_lossy();
        if canonical_target.is_some_and(|c| s == c) || s == raw_str {
            return true;
        }
    }
    false
}

#[cfg(target_os = "linux")]
fn read_linux_app_name(pid: u32, fallback_agent: AgentKind) -> String
{
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok();
    if let Ok(raw_cmd) = std::fs::read(format!("/proc/{pid}/cmdline")) {
        let argv: Vec<String> = raw_cmd
            .split(|&b| b == 0)
            .filter(|s| !s.is_empty())
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect();
        if let Some(first) = argv.first() {
            if let Some(name) = classify_external_agent_process(fallback_agent, first, &argv, comm.as_deref()) {
                return name;
            }
        }
    }
    fallback_agent.display_name().to_owned()
}

/// Parses `/proc/locks` lines and yields PIDs holding an advisory/mandatory lock on `target_inode`.
/// Format: `54: FLOCK  ADVISORY  WRITE 5874 00:20:26288996 0 EOF`
pub(super) fn parse_proc_locks_pids_for_inode(contents: &str, target_inode: u64) -> Vec<u32>
{
    let mut pids = Vec::new();
    for line in contents.lines() {
        let mut fields = line.split_whitespace();
        let _idx = fields.next();
        let Some(lock_kind) = fields.next() else { continue };
        let _mode = fields.next();
        let _access = fields.next();
        let Some(pid_str) = fields.next() else { continue };
        let Some(dev_ino) = fields.next() else { continue };
        if !matches!(lock_kind, "FLOCK" | "POSIX" | "OFDLCK") {
            continue;
        }
        let Ok(pid) = pid_str.parse::<u32>() else { continue };
        let Some(ino_str) = dev_ino.rsplit(':').next() else { continue };
        if ino_str.parse::<u64>().ok() == Some(target_inode) && !pids.contains(&pid) {
            pids.push(pid);
        }
    }
    pids
}

#[cfg(target_os = "linux")]
fn collect_linux_descendant_pids(root_pid: u32) -> HashSet<u32>
{
    let mut children_by_ppid: HashMap<u32, Vec<u32>> = HashMap::new();
    if let Ok(entries) = std::fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
                continue;
            };
            let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
                continue;
            };
            let Some(after_comm) = stat.rsplit_once(')').map(|(_, rest)| rest) else {
                continue;
            };
            let mut fields = after_comm.split_whitespace();
            let _state = fields.next();
            if let Some(ppid) = fields.next().and_then(|s| s.parse::<u32>().ok()) {
                children_by_ppid.entry(ppid).or_default().push(pid);
            }
        }
    }

    let mut out = HashSet::new();
    let mut stack = vec![root_pid];
    while let Some(cur) = stack.pop() {
        if let Some(kids) = children_by_ppid.get(&cur) {
            for &kid in kids {
                if out.insert(kid) {
                    stack.push(kid);
                }
            }
        }
    }
    out
}
