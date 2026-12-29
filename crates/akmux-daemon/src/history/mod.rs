//! Incremental Native History Scanner for Codex CLI, Antigravity CLI, and Pi CLI
//! (`spec.md` §6.1, §7.5; `docs/desktop-ui-spec.md` `SB-06`, `TL-05`).
//!
//! Invariants:
//! - Strictly read-only: NEVER writes, modifies, or deletes native CLI files.
//! - Honors the Host's `enabled_agents` gate: disabled Agents are never scanned.
//! - Aligns strictly with each CLI's `resume` picker: NEVER lists agent-spawned subagents
//!   or empty zero-step placeholder sessions.
//! - Cleans protocol wrapper tags (`<USER_REQUEST>`, `<ADDITIONAL_METADATA>`, `# AGENTS.md instructions`,
//!   `<environment_context>`, etc.) so user timeline bubbles contain strictly user-authored text.

mod antigravity;
mod archive;
mod codex;
mod delete;
mod pi;
mod rename;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use akmux_protocol::*;
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

use crate::storage::{classify_cwd, DaemonStorage, StorageResult};

pub use akmux_protocol::sanitize_user_message;
pub use antigravity::{parse_agy_transcript_bundle, parse_agy_transcript_turns};
pub use archive::archive_native_session;
pub use codex::{extract_codex_context_usage, extract_codex_model_and_effort, parse_codex_rollout_bundle, parse_codex_rollout_turns};
pub use delete::delete_native_session;
pub use pi::{extract_pi_model_and_thinking, parse_pi_session_bundle, parse_pi_session_turns};
pub use rename::rename_native_session;

/// Single-pass parsed native CLI session payload cached by `(path, mtime_ns, size_bytes)` (`#11`).
#[derive(Clone, Debug, Default)]
pub struct NativeSessionBundle
{
    pub turns: Vec<Turn>,
    pub context_usage: Option<ThreadContextUsage>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
}

type NativeBundleCacheEntry = (PathBuf, i64, i64, NativeSessionBundle);

#[derive(Clone, Debug)]
pub struct NativeHistoryRoots
{
    pub codex_home: PathBuf,
    pub agy_home: PathBuf,
    pub pi_home: PathBuf,
}

impl NativeHistoryRoots
{
    pub fn for_home(home: &Path) -> Self
    {
        let codex_home = std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".codex"));
        let agy_home = std::env::var_os("AGY_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".gemini").join("antigravity-cli"));
        let pi_home = std::env::var_os("PI_CODING_AGENT_DIR").map(PathBuf::from).unwrap_or_else(|| home.join(".pi").join("agent"));
        Self { codex_home, agy_home, pi_home }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ScanReport
{
    pub scanned_files: usize,
    pub skipped_unchanged: usize,
    pub corrupt_skipped: usize,
    pub threads_upserted: usize,
}

#[derive(Clone)]
pub struct NativeHistoryScanner
{
    pub(super) host_id: HostId,
    pub(super) general_root: String,
    pub(super) roots: NativeHistoryRoots,
    bundle_cache: Arc<Mutex<Vec<NativeBundleCacheEntry>>>,
}

impl NativeHistoryScanner
{
    pub fn new(host_id: impl Into<HostId>, general_root: impl Into<String>, roots: NativeHistoryRoots) -> Self
    {
        Self {
            host_id: host_id.into(),
            general_root: general_root.into(),
            roots,
            bundle_cache: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn roots(&self) -> &NativeHistoryRoots
    {
        &self.roots
    }

    pub fn scan(&self, storage: &DaemonStorage) -> StorageResult<ScanReport>
    {
        let all: BTreeSet<AgentKind> = AgentKind::ALL.into_iter().collect();
        self.scan_for_agents(storage, &all)
    }

    pub fn scan_single_agent(&self, agent: AgentKind, storage: &DaemonStorage, report: &mut ScanReport) -> StorageResult<()>
    {
        match agent {
            AgentKind::Codex => self.scan_codex(storage, report),
            AgentKind::Antigravity => self.scan_antigravity(storage, report),
            AgentKind::Pi => self.scan_pi(storage, report),
        }
    }

    pub fn scan_for_agents(&self, storage: &DaemonStorage, enabled_agents: &BTreeSet<AgentKind>) -> StorageResult<ScanReport>
    {
        let mut report = ScanReport::default();
        for &agent in enabled_agents {
            self.scan_single_agent(agent, storage, &mut report)?;
        }
        self.project_indexed_history_to_threads(storage, enabled_agents, &mut report)?;
        Ok(report)
    }

    /// Reads turns, context usage, and model/effort in ONE single file pass with an `(mtime_ns, size)`
    /// bounded LRU cache so switching between sessions never re-reads multi-MB `.jsonl` logs (`#11`).
    pub fn load_native_session_bundle(&self, agent: AgentKind, source_path: &Path) -> NativeSessionBundle
    {
        let fp = file_fingerprint(source_path).ok();
        if let Some((mtime_ns, size_bytes)) = fp {
            if let Ok(mut cache) = self.bundle_cache.lock() {
                if let Some(pos) = cache.iter().position(|(p, m, s, _)| p == source_path && *m == mtime_ns && *s == size_bytes) {
                    let entry = cache.remove(pos);
                    let bundle = entry.3.clone();
                    cache.push(entry);
                    return bundle;
                }
            }
        }
        let bundle = match agent {
            AgentKind::Codex => parse_codex_rollout_bundle(source_path).unwrap_or_default(),
            AgentKind::Antigravity => parse_agy_transcript_bundle(source_path).unwrap_or_default(),
            AgentKind::Pi => parse_pi_session_bundle(source_path).unwrap_or_default(),
        };
        if let Some((mtime_ns, size_bytes)) = fp {
            if let Ok(mut cache) = self.bundle_cache.lock() {
                cache.retain(|(p, _, _, _)| p != source_path);
                if cache.len() >= 24 {
                    cache.remove(0);
                }
                cache.push((source_path.to_path_buf(), mtime_ns, size_bytes, bundle.clone()));
            }
        }
        bundle
    }

    /// Reads full read-only Timeline Turns directly from a native CLI history file on demand.
    pub fn load_native_turns(&self, agent: AgentKind, source_path: &Path) -> Vec<Turn>
    {
        self.load_native_session_bundle(agent, source_path).turns
    }

    /// Resolves the on-disk native transcript/rollout file for a `native_session_id` even before
    /// `native_history_index` has been populated for a newly created or externally continued thread.
    pub fn resolve_native_source_path(&self, agent: AgentKind, native_session_id: &str) -> Option<PathBuf>
    {
        let sid = native_session_id.trim();
        if sid.is_empty() || sid.contains("..") || sid.contains('/') || sid.contains('\\') {
            return None;
        }
        match agent {
            AgentKind::Antigravity => {
                let path = self.roots.agy_home.join("brain").join(sid).join(".system_generated").join("logs").join("transcript.jsonl");
                path.is_file().then_some(path)
            }
            AgentKind::Codex => {
                let state_db = self.roots.codex_home.join("state_5.sqlite");
                if state_db.is_file() {
                    if let Ok(conn) = Connection::open_with_flags(&state_db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX) {
                        let _ = conn.busy_timeout(Duration::from_millis(250));
                        let _ = conn.execute_batch("PRAGMA query_only = ON;");
                        if let Ok(path_str) = conn.query_row("SELECT rollout_path FROM threads WHERE id = ?1", [sid], |r| r.get::<_, String>(0)) {
                            let pb = PathBuf::from(path_str);
                            if pb.is_file() {
                                return Some(pb);
                            }
                        }
                    }
                }
                let sessions_dir = self.roots.codex_home.join("sessions");
                if sessions_dir.is_dir() {
                    let mut files = Vec::new();
                    collect_jsonl_files(&sessions_dir, &mut files);
                    return files.into_iter().find(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains(sid)));
                }
                None
            }
            AgentKind::Pi => {
                let sessions_dir = self.roots.pi_home.join("sessions");
                if !sessions_dir.is_dir() {
                    return None;
                }
                let suffix = format!("_{sid}.jsonl");
                let exact = format!("{sid}.jsonl");
                let mut files = Vec::new();
                collect_jsonl_files(&sessions_dir, &mut files);
                files
                    .into_iter()
                    .find(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n == exact || n.ends_with(&suffix)))
            }
        }
    }

    fn project_indexed_history_to_threads(&self, storage: &DaemonStorage, enabled_agents: &BTreeSet<AgentKind>, report: &mut ScanReport) -> StorageResult<()>
    {
        let projects = storage.list_projects()?;
        let worktrees = storage.list_worktrees(None)?;
        let indexed = storage.list_native_history_rows(&self.host_id)?;

        for row in indexed {
            if !enabled_agents.contains(&row.key.agent) {
                continue;
            }
            if storage.is_native_session_hidden(&row.key)? {
                continue;
            }
            let (space, project_id, worktree_id) = classify_cwd(&row.cwd, &self.general_root, &projects, &worktrees);
            if let Some(mut existing) = storage.find_thread_by_native_key(&row.key)? {
                let mut dirty = false;
                let is_orphaned_project = existing.space == ThreadSpace::Project && existing.project_id.is_none();
                if (existing.space == ThreadSpace::Discovered || is_orphaned_project)
                    && (existing.space != space || existing.project_id != project_id || existing.worktree_id != worktree_id)
                {
                    existing.space = space;
                    existing.project_id = project_id;
                    existing.worktree_id = worktree_id;
                    dirty = true;
                }
                if row.native_archived == Some(true) && !existing.archived {
                    existing.archived = true;
                    dirty = true;
                }
                let row_updated = normalize_timestamp_rfc3339(&row.updated_at);
                let existing_updated = normalize_timestamp_rfc3339(&existing.updated_at);
                let title_locked = storage.is_thread_title_locked(&existing.id).unwrap_or(false);
                let title_differs = !title_locked && existing.title != row.title;
                if existing.read_only_history && (existing.updated_at != row_updated || title_differs || existing.cwd != row.cwd) {
                    existing.updated_at = row_updated;
                    if !title_locked {
                        existing.title = row.title;
                    }
                    existing.cwd = row.cwd;
                    dirty = true;
                } else if !existing.read_only_history && (row_updated > existing_updated || existing.updated_at != existing_updated) {
                    existing.updated_at = if row_updated > existing_updated { row_updated } else { existing_updated };
                    dirty = true;
                }
                if dirty {
                    // Preserve any explicit user model/reasoning override already stored on this thread (`P1-1`).
                    storage.upsert_thread(&existing, None, None)?;
                    report.threads_upserted += 1;
                }
                if existing.read_only_history && (row.model.is_some() || row.reasoning_effort.is_some()) {
                    let _ = storage.backfill_thread_model_if_missing(&existing.id, row.model.as_deref(), row.reasoning_effort.as_deref());
                }
                continue;
            }
            let candidate_id = format!("nat-{}-{}", row.key.agent.key(), row.key.native_session_id);
            // Never clobber an existing thread row with the same ID (e.g. a native session that was
            // moved into a Session Group or branched and temporarily has a different/NULL native_session_id).
            if storage.get_thread(&candidate_id)?.is_some() {
                continue;
            }
            // Never create a phantom ungrouped Session duplicate while an AkironMux Session thread
            // for this isolated working directory is awaiting its initial/branched `NativeSessionBound`.
            if space == ThreadSpace::Session && storage.has_pending_session_thread_for_cwd(&self.host_id, row.key.agent, &row.cwd)? {
                continue;
            }
            let summary = ThreadSummary {
                id: candidate_id,
                host_id: self.host_id.clone(),
                agent: row.key.agent,
                native_session_id: Some(row.key.native_session_id),
                title: row.title,
                cwd: row.cwd,
                space,
                group_id: None,
                project_id,
                worktree_id,
                pinned: false,
                archived: row.native_archived.unwrap_or(false),
                read_only_history: true,
                is_live: false,
                active_turn_status: None,
                attention: AttentionState::None,
                pending_interaction: None,
                scheduled_task_count: 0,
                next_schedule_run_at: None,
                additions: 0,
                deletions: 0,
                updated_at: normalize_timestamp_rfc3339(&row.updated_at),
            };
            storage.upsert_thread(&summary, row.model.as_deref(), row.reasoning_effort.as_deref())?;
            report.threads_upserted += 1;
        }
        Ok(())
    }
}

pub(super) fn classify_generic_tool(name: &str, args: &Value) -> (ToolCallKind, String)
{
    let lower = name.to_ascii_lowercase();
    let kind = if matches!(lower.as_str(), "read_file" | "read" | "ls" | "list_dir") {
        ToolCallKind::FileRead
    } else if matches!(lower.as_str(), "write_file" | "edit_file" | "edit" | "write" | "apply_patch") {
        ToolCallKind::FileWrite
    } else if matches!(lower.as_str(), "run_command" | "bash" | "shell" | "exec" | "commandexecution") {
        ToolCallKind::Command
    } else if matches!(lower.as_str(), "grep" | "find" | "search_web" | "find_by_name" | "grep_search") {
        ToolCallKind::Search
    } else if lower.starts_with("browser_") {
        ToolCallKind::Browser
    } else if lower.starts_with("mcp__") {
        ToolCallKind::Mcp
    } else {
        ToolCallKind::Other
    };
    let parsed_args = if let Some(s) = args.as_str() {
        serde_json::from_str::<Value>(s).unwrap_or(Value::Null)
    } else {
        args.clone()
    };
    let title = parsed_args
        .get("Path")
        .or_else(|| parsed_args.get("path"))
        .or_else(|| parsed_args.get("CommandLine"))
        .or_else(|| parsed_args.get("command"))
        .or_else(|| parsed_args.get("cmd"))
        .or_else(|| parsed_args.get("query"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| name.to_owned());
    (kind, title)
}

pub(super) fn collect_jsonl_files(dir: &Path, out: &mut Vec<PathBuf>)
{
    collect_jsonl_files_bounded(dir, 0, out);
}

fn collect_jsonl_files_bounded(dir: &Path, depth: usize, out: &mut Vec<PathBuf>)
{
    if depth > 8 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect_jsonl_files_bounded(&path, depth + 1, out);
        } else if meta.is_file() && path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            out.push(path);
        }
    }
}

pub(crate) fn file_fingerprint(path: &Path) -> std::io::Result<(i64, i64)>
{
    let meta = fs::metadata(path)?;
    let mtime_ns = meta.modified()?.duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as i64).unwrap_or(0);
    Ok((mtime_ns, meta.len() as i64))
}

pub(crate) fn file_mtime_rfc3339(path: &Path) -> Option<String>
{
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    let dt: chrono::DateTime<chrono::Utc> = modified.into();
    Some(dt.to_rfc3339())
}

/// Normalizes SQLite / Go space-separated timestamps (`YYYY-MM-DD HH:MM:SS...`) to strict RFC 3339
/// (`YYYY-MM-DDTHH:MM:SS...`) so lexicographical ordering and `>` comparisons never misfire (`' '` < `'T'`).
pub(crate) fn normalize_timestamp_rfc3339(raw: &str) -> String
{
    let s = raw.trim();
    let b = s.as_bytes();
    if b.len() >= 19 && b[4] == b'-' && b[7] == b'-' && b[10] == b' ' {
        return format!("{}T{}", &s[..10], &s[11..]);
    }
    s.to_owned()
}

pub(super) fn default_title_for_cwd(agent: AgentKind, cwd: &str) -> String
{
    let folder = Path::new(cwd).file_name().and_then(|n| n.to_str()).filter(|n| !n.is_empty()).unwrap_or("Session");
    format!("{} — {folder}", agent.display_name())
}

pub(super) fn truncate_title(text: &str) -> String
{
    let first = text.lines().next().unwrap_or("").trim();
    let chars: String = first.chars().take(60).collect();
    if chars.is_empty() {
        "Untitled".into()
    } else {
        chars
    }
}
