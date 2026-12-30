//! SQLite WAL persistence layer for `akmuxd` metadata, threads, projects, worktrees,
//! schedules, native history indexing, browser state, and authorized devices.

mod branches;
mod browser;
mod history;
mod paths;
mod projects;
mod schedules;
mod schema;
#[cfg(test)]
mod tests;
mod threads;

pub use branches::{EditBranchContext, MAIN_BRANCH_ID};

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use akmux_protocol::*;
use rusqlite::{params, Connection, OptionalExtension};
use thiserror::Error;

pub use paths::{canonicalize_clean, classify_cwd, normalize_path, now_rfc3339, path_is_same_or_descendant, paths_overlap, strip_windows_verbatim_prefix};

/// Deterministically scopes scanner-synthesized native turn IDs (`hist-turn-*`, `agy-turn-*`,
/// `pi-turn-*`) to `thread_id` so global `thread_turns.turn_id` PRIMARY KEY never collides
/// across different threads when materializing or syncing native history.
pub fn scope_native_turn_id(thread_id: &str, raw_turn_id: &str) -> String
{
    let prefix = format!("{thread_id}::");
    if raw_turn_id.starts_with(&prefix) || raw_turn_id.starts_with("turn-") || raw_turn_id.starts_with("fork-") {
        raw_turn_id.to_owned()
    } else {
        format!("{prefix}{raw_turn_id}")
    }
}

/// Applies `scope_native_turn_id` in place to every turn and its `parent_turn_id`.
pub fn scope_native_turns_for_thread(thread_id: &str, turns: &mut [Turn])
{
    for turn in turns {
        turn.id = scope_native_turn_id(thread_id, &turn.id);
        if let Some(parent) = turn.parent_turn_id.as_deref() {
            turn.parent_turn_id = Some(scope_native_turn_id(thread_id, parent));
        }
    }
}

#[derive(Debug, Error)]
pub enum StorageError
{
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("validation error: {0}")]
    Invalid(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("lock poisoned")]
    LockPoisoned,
}

pub type StorageResult<T> = Result<T, StorageError>;

pub(super) fn map_thread_summary_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<ThreadSummary>>
{
    let agent_str: String = row.get(2)?;
    let Some(agent) = try_str_to_agent(&agent_str) else {
        return Ok(None);
    };
    let space_str: String = row.get(6)?;
    Ok(Some(ThreadSummary {
        id: row.get(0)?,
        host_id: row.get(1)?,
        agent,
        native_session_id: row.get(3)?,
        title: row.get(4)?,
        cwd: row.get(5)?,
        space: str_to_space(&space_str),
        group_id: row.get(7)?,
        project_id: row.get(8)?,
        worktree_id: row.get(9)?,
        pinned: row.get::<_, i64>(10)? != 0,
        archived: row.get::<_, i64>(11)? != 0,
        read_only_history: row.get::<_, i64>(12)? != 0,
        is_live: false,
        active_turn_status: None,
        attention: AttentionState::None,
        pending_interaction: None,
        scheduled_task_count: 0,
        next_schedule_run_at: None,
        additions: 0,
        deletions: 0,
        updated_at: row.get(13)?,
    }))
}

#[derive(Clone, Debug)]
pub struct NativeHistoryIndexRow
{
    pub key: NativeSessionKey,
    pub source_path: String,
    pub mtime_ns: i64,
    pub size_bytes: i64,
    pub title: String,
    pub cwd: String,
    pub preview: String,
    pub subagent_count: u32,
    pub updated_at: String,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub native_archived: Option<bool>,
}

type ScheduleSummaryMap = HashMap<ThreadId, (u32, Option<String>)>;

#[derive(Clone)]
pub struct DaemonStorage
{
    conn: Arc<Mutex<Connection>>,
    schedule_summary_cache: Arc<Mutex<Option<ScheduleSummaryMap>>>,
}

impl DaemonStorage
{
    pub fn open(path: &Path) -> StorageResult<Self>
    {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| StorageError::Invalid(format!("cannot create db dir: {e}")))?;
        }
        let conn = Connection::open(path)?;
        let storage = Self {
            conn: Arc::new(Mutex::new(conn)),
            schedule_summary_cache: Arc::new(Mutex::new(None)),
        };
        storage.configure_and_migrate()?;
        Ok(storage)
    }

    pub fn open_in_memory() -> StorageResult<Self>
    {
        let conn = Connection::open_in_memory()?;
        let storage = Self {
            conn: Arc::new(Mutex::new(conn)),
            schedule_summary_cache: Arc::new(Mutex::new(None)),
        };
        storage.configure_and_migrate()?;
        Ok(storage)
    }

    pub(super) fn lock(&self) -> StorageResult<std::sync::MutexGuard<'_, Connection>>
    {
        self.conn.lock().map_err(|_| StorageError::LockPoisoned)
    }

    pub fn schema_version(&self) -> StorageResult<i64>
    {
        let conn = self.lock()?;
        Ok(conn.query_row("SELECT COALESCE(MAX(version), 0) FROM schema_migrations", [], |row| row.get(0))?)
    }

    pub fn get_setting(&self, key: &str) -> StorageResult<Option<String>>
    {
        let conn = self.lock()?;
        Ok(conn
            .query_row("SELECT value_json FROM settings WHERE key = ?1", params![key], |row| row.get(0))
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value_json: &str) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO settings (key, value_json, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
            params![key, value_json, now_rfc3339()],
        )?;
        Ok(())
    }

    pub fn get_setting_json(&self, key: &str) -> StorageResult<Option<String>>
    {
        self.get_setting(key)
    }

    pub fn set_setting_json(&self, key: &str, value_json: &str) -> StorageResult<()>
    {
        self.set_setting(key, value_json)
    }

    // ---- SQLite Provider Config Store (`#18`, replaces legacy config.json) ----

    pub fn load_provider_config_json(&self) -> StorageResult<Option<String>>
    {
        let conn = self.lock()?;
        Ok(conn
            .query_row("SELECT json_data FROM provider_config_store WHERE id = 1", [], |row| row.get(0))
            .optional()?)
    }

    pub fn save_provider_config_json(&self, json_data: &str) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO provider_config_store (id, json_data, updated_at) VALUES (1, ?1, ?2)
             ON CONFLICT(id) DO UPDATE SET json_data = excluded.json_data, updated_at = excluded.updated_at",
            params![json_data, now_rfc3339()],
        )?;
        Ok(())
    }
}

/// Parses a stored SQLite agent column without silently coercing unknown/future `AgentId`s into `Codex` (`L3`).
pub(super) fn try_str_to_agent(s: &str) -> Option<AgentKind>
{
    AgentKind::parse_key(s)
}

pub(super) fn space_to_str(space: ThreadSpace) -> &'static str
{
    match space {
        ThreadSpace::Session => "session",
        ThreadSpace::Project => "project",
        ThreadSpace::Discovered => "discovered",
    }
}

pub(super) fn permission_mode_to_str(mode: ApprovalPermissionMode) -> &'static str
{
    match mode {
        ApprovalPermissionMode::Plan => "plan",
        ApprovalPermissionMode::Ask => "ask",
        ApprovalPermissionMode::AutoEdit => "auto_edit",
        ApprovalPermissionMode::FullAccess => "full_access",
    }
}

pub(super) fn str_to_permission_mode(s: &str) -> ApprovalPermissionMode
{
    match s {
        "plan" => ApprovalPermissionMode::Plan,
        "ask" => ApprovalPermissionMode::Ask,
        "full_access" => ApprovalPermissionMode::FullAccess,
        _ => ApprovalPermissionMode::AutoEdit,
    }
}

pub(super) fn str_to_space(s: &str) -> ThreadSpace
{
    match s {
        "session" => ThreadSpace::Session,
        "project" => ThreadSpace::Project,
        _ => ThreadSpace::Discovered,
    }
}

pub(super) fn turn_status_to_str(status: TurnStatus) -> &'static str
{
    match status {
        TurnStatus::Queued => "queued",
        TurnStatus::Running => "running",
        TurnStatus::WaitingApproval => "waiting_approval",
        TurnStatus::Completed => "completed",
        TurnStatus::Cancelled => "cancelled",
        TurnStatus::Failed => "failed",
    }
}

pub(super) fn str_to_turn_status(s: &str) -> TurnStatus
{
    match s {
        "queued" => TurnStatus::Queued,
        "running" => TurnStatus::Running,
        "waiting_approval" => TurnStatus::WaitingApproval,
        "completed" => TurnStatus::Completed,
        "cancelled" => TurnStatus::Cancelled,
        _ => TurnStatus::Failed,
    }
}
