//! External Agent Session Lock Detector (`#2`, v3.7).
//!
//! Detects when a native Codex / Antigravity / Pi conversation is currently open in
//! another CLI or desktop application on this Host so AkironMux can display the
//! ChatGPT-style "Open in another app" lock card (with Retry + Fork Chat) instead of
//! racing against the external session.
//!
//! Safety & accuracy invariants:
//! - Strictly excludes `akmuxd`'s own PID and all descendant PIDs (e.g. our managed
//!   `codex app-server`, `agy acp`, and `pi --mode rpc` subprocesses).
//! - Handles NixOS / wrapper binaries (`.agy-wrapped`, `.codex-wrapped`, `.pi-wrapped`)
//!   as well as direct binaries and Node/Bun wrappers.
//! - On Linux (`linux.rs`), uses read-only `/proc/locks` + `/proc/<pid>/fd` inspection
//!   (Btrfs-safe inode matching verified against open FDs) to catch Antigravity's
//!   `presence/<sid>.lock` and `conversations/<sid>.db` locks even with zero messages typed.

#[cfg(any(target_os = "linux", test))]
mod linux;

use std::path::Path;

use akmux_protocol::AgentKind;

use crate::history::NativeHistoryRoots;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalSessionLock
{
    pub app_name: String,
}

/// Checks whether `native_session_id` (and optionally its disk `source_path`) is currently
/// held open by a running external process outside `akmuxd`'s own process tree.
///
/// When `fresh` is `true`, bypasses the short Linux `/proc` process cache so interactive
/// probes (`GetThread`, `Retry`, `SendTurn`, live lock watcher) always see real-time state.
pub fn detect_external_session_lock(agent: AgentKind, native_session_id: &str, source_path: Option<&str>, roots: &NativeHistoryRoots, fresh: bool) -> Option<ExternalSessionLock>
{
    let sid = native_session_id.trim();
    if sid.len() < 8 {
        return None;
    }

    #[cfg(target_os = "linux")]
    {
        linux::detect_linux_proc_lock(agent, sid, source_path, roots, fresh)
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = (source_path, fresh);
        if agent == AgentKind::Antigravity {
            return probe_non_linux_presence_lock(&roots.agy_home.join("presence").join(format!("{sid}.lock")));
        }
        None
    }
}

/// Returns `true` when an Agent driver error message indicates the session is locked
/// or open in another running client/app.
pub fn is_external_lock_error(message: &str) -> bool
{
    let lower = message.to_ascii_lowercase();
    lower.contains("already open")
        || lower.contains("another app")
        || lower.contains("another process")
        || lower.contains("in use by")
        || lower.contains("session is locked")
        || lower.contains("conversation is locked")
        || lower.contains("lock held")
        || lower.contains("resource temporarily unavailable")
}

/// Normalizes NixOS / wrapper executable names (e.g. `.agy-wrapped` -> `agy`, `.codex-wrapped` -> `codex`).
#[cfg(any(target_os = "linux", test))]
pub(super) fn normalize_process_name(raw: &str) -> String
{
    let mut name = raw.trim().to_ascii_lowercase();
    if let Some(stripped) = name.strip_prefix('.') {
        name = stripped.to_owned();
    }
    if let Some(stripped) = name.strip_suffix("-wrapped") {
        name = stripped.to_owned();
    }
    name
}

#[cfg(any(target_os = "linux", test))]
pub(super) fn comm_may_be_agent(agent: AgentKind, comm: &str) -> bool
{
    let norm = normalize_process_name(comm);
    if norm.is_empty() || norm.starts_with("akmux") {
        return false;
    }
    match agent {
        AgentKind::Codex => norm.contains("codex") || norm.contains("chatgpt") || matches!(norm.as_str(), "node" | "bun" | "electron"),
        AgentKind::Antigravity => norm == "agy" || norm.starts_with("agy-") || norm.contains("antigravity") || matches!(norm.as_str(), "node" | "bun" | "electron"),
        AgentKind::Pi => norm == "pi" || norm.starts_with("pi-") || matches!(norm.as_str(), "node" | "bun"),
    }
}

#[cfg(any(target_os = "linux", test))]
pub(super) fn classify_external_agent_process(agent: AgentKind, argv0: &str, argv: &[String], comm: Option<&str>) -> Option<String>
{
    let bin_raw = Path::new(argv0).file_name().and_then(|s| s.to_str()).unwrap_or(argv0);
    let bin = normalize_process_name(bin_raw);
    let comm_norm = comm.map(normalize_process_name).unwrap_or_default();
    let joined_head = argv.iter().take(4).map(|s| s.to_ascii_lowercase()).collect::<Vec<_>>().join(" ");

    if bin.starts_with("akmux") || comm_norm.starts_with("akmux") {
        return None;
    }

    match agent {
        AgentKind::Codex => {
            if bin == "codex" || bin.starts_with("codex-") || comm_norm.contains("codex") || joined_head.contains("/codex") || joined_head.contains("chatgpt") {
                Some(if joined_head.contains("chatgpt") { "ChatGPT".into() } else { "Codex CLI".into() })
            } else {
                None
            }
        }
        AgentKind::Antigravity => {
            if bin == "agy"
                || bin.starts_with("agy-")
                || bin.contains("antigravity")
                || comm_norm == "agy"
                || comm_norm.contains("antigravity")
                || joined_head.contains("antigravity")
                || joined_head.contains("/agy")
            {
                Some("Antigravity".into())
            } else {
                None
            }
        }
        AgentKind::Pi => {
            if bin == "pi" || bin.starts_with("pi-") || comm_norm == "pi" || joined_head.contains("pi-coding-agent") || joined_head.contains("/pi ") || joined_head.ends_with("/pi")
            {
                Some("Pi CLI".into())
            } else {
                None
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn probe_non_linux_presence_lock(lock_file: &Path) -> Option<ExternalSessionLock>
{
    let file = match std::fs::OpenOptions::new().read(true).open(lock_file) {
        Ok(f) => f,
        #[cfg(windows)]
        Err(err) if matches!(err.raw_os_error(), Some(32) | Some(33)) => {
            // ERROR_SHARING_VIOLATION (32) / ERROR_LOCK_VIOLATION (33): actively locked by another process.
            return Some(ExternalSessionLock { app_name: "Antigravity".into() });
        }
        Err(_) => return None,
    };
    match file.try_lock() {
        Ok(()) => {
            let _ = file.unlock();
            None
        }
        Err(std::fs::TryLockError::WouldBlock) => Some(ExternalSessionLock { app_name: "Antigravity".into() }),
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn normalizes_nix_wrapped_comm_and_classifies_all_agents()
    {
        assert!(comm_may_be_agent(AgentKind::Antigravity, ".agy-wrapped\n"));
        assert!(comm_may_be_agent(AgentKind::Codex, ".codex-wrapped\n"));
        assert!(comm_may_be_agent(AgentKind::Pi, ".pi-wrapped\n"));
        assert!(!comm_may_be_agent(AgentKind::Antigravity, "akmuxd"));

        assert_eq!(
            classify_external_agent_process(
                AgentKind::Antigravity,
                "/home/u/.nix-profile/bin/agy",
                &["/home/u/.nix-profile/bin/agy".into()],
                Some(".agy-wrapped")
            ),
            Some("Antigravity".into())
        );
        assert_eq!(
            classify_external_agent_process(
                AgentKind::Codex,
                "/usr/bin/codex",
                &["/usr/bin/codex".into(), "resume".into(), "abc12345".into()],
                Some(".codex-wrapped")
            ),
            Some("Codex CLI".into())
        );
        assert_eq!(
            classify_external_agent_process(AgentKind::Pi, "node", &["node".into(), "/usr/lib/pi-coding-agent/bin/pi".into()], Some("node")),
            Some("Pi CLI".into())
        );
        assert_eq!(
            classify_external_agent_process(AgentKind::Codex, "akmuxd", &["akmuxd".into(), "serve".into()], Some("akmuxd")),
            None
        );
    }

    #[test]
    fn parses_proc_locks_pids_for_matching_inode_across_btrfs_dev_ids()
    {
        let sample = "\
54: FLOCK  ADVISORY  WRITE 5874 00:20:26288996 0 EOF
76: POSIX  ADVISORY  READ 5874 00:20:26635518 128 128
77: LEASE  ACTIVE    WRITE 9999 00:20:26288996 0 EOF
80: OFDLCK ADVISORY  WRITE 6123 08:01:26288996 0 EOF
";
        assert_eq!(linux::parse_proc_locks_pids_for_inode(sample, 26288996), vec![5874, 6123]);
        assert_eq!(linux::parse_proc_locks_pids_for_inode(sample, 99999999), Vec::<u32>::new());
    }

    #[test]
    fn recognizes_reactive_external_lock_errors()
    {
        assert!(is_external_lock_error("Session is already open in another app"));
        assert!(is_external_lock_error("Failed to resume: conversation is locked"));
        assert!(!is_external_lock_error("network timeout contacting upstream API"));
    }
}
