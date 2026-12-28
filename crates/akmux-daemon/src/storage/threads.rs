//! SQLite storage operations for Thread metadata, Turn timelines, and tombstoned deletions.

use akmux_protocol::*;
use rusqlite::{params, OptionalExtension};

use super::{
    now_rfc3339, permission_mode_to_str, space_to_str, str_to_permission_mode, str_to_space, str_to_turn_status, try_str_to_agent, turn_status_to_str, DaemonStorage, StorageError,
    StorageResult,
};

impl DaemonStorage
{
    pub fn upsert_thread(&self, summary: &ThreadSummary, model: Option<&str>, reasoning_effort: Option<&str>) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO thread_metadata (
                id, host_id, agent, native_session_id, title, cwd, space, group_id, project_id,
                worktree_id, pinned, archived, read_only_history, model, reasoning_effort, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
             ON CONFLICT(id) DO UPDATE SET
                native_session_id = COALESCE(excluded.native_session_id, thread_metadata.native_session_id),
                title = excluded.title,
                cwd = excluded.cwd,
                space = excluded.space,
                group_id = excluded.group_id,
                project_id = excluded.project_id,
                worktree_id = excluded.worktree_id,
                pinned = excluded.pinned,
                archived = excluded.archived,
                read_only_history = excluded.read_only_history,
                model = COALESCE(excluded.model, thread_metadata.model),
                reasoning_effort = COALESCE(excluded.reasoning_effort, thread_metadata.reasoning_effort),
                updated_at = excluded.updated_at",
            params![
                summary.id,
                summary.host_id,
                summary.agent.key(),
                summary.native_session_id,
                summary.title,
                summary.cwd,
                space_to_str(summary.space),
                summary.group_id,
                summary.project_id,
                summary.worktree_id,
                i64::from(summary.pinned),
                i64::from(summary.archived),
                i64::from(summary.read_only_history),
                model,
                reasoning_effort,
                summary.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_threads(&self, include_archived: bool) -> StorageResult<Vec<ThreadSummary>>
    {
        let conn = self.lock()?;
        let sql = if include_archived {
            "SELECT id, host_id, agent, native_session_id, title, cwd, space, group_id, project_id,
                    worktree_id, pinned, archived, read_only_history, updated_at
             FROM thread_metadata ORDER BY pinned DESC, updated_at DESC"
        } else {
            "SELECT id, host_id, agent, native_session_id, title, cwd, space, group_id, project_id,
                    worktree_id, pinned, archived, read_only_history, updated_at
             FROM thread_metadata WHERE archived = 0 ORDER BY pinned DESC, updated_at DESC"
        };
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], map_thread_summary_row)?;
        let mut out = Vec::new();
        for row in rows {
            if let Some(summary) = row? {
                out.push(summary);
            }
        }
        Ok(out)
    }

    pub fn get_thread(&self, thread_id: &str) -> StorageResult<Option<Thread>>
    {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT id, host_id, agent, native_session_id, title, cwd, space, group_id, project_id,
                        worktree_id, pinned, archived, read_only_history, updated_at, model, reasoning_effort, permission_mode, context_usage_json
                 FROM thread_metadata WHERE id = ?1",
                params![thread_id],
                |row| {
                    let Some(summary) = map_thread_summary_row(row)? else {
                        return Ok(None);
                    };
                    let model: Option<String> = row.get(14)?;
                    let reasoning_effort: Option<String> = row.get(15)?;
                    let perm_str: String = row.get(16).unwrap_or_else(|_| "ask".into());
                    let usage_json: Option<String> = row.get(17).unwrap_or(None);
                    let context_usage = usage_json.and_then(|s| serde_json::from_str::<ThreadContextUsage>(&s).ok());
                    Ok(Some((summary, model, reasoning_effort, str_to_permission_mode(&perm_str), context_usage)))
                },
            )
            .optional()?
            .flatten();
        let Some((summary, model, reasoning_effort, permission_mode, context_usage)) = row else {
            return Ok(None);
        };
        let mut stmt = conn.prepare(
            "SELECT turn_id, status, started_at, completed_at, items_json, error
             FROM thread_turns WHERE thread_id = ?1 ORDER BY seq_order ASC",
        )?;
        let turns = stmt
            .query_map(params![thread_id], |row| {
                let status_str: String = row.get(1)?;
                let items_json: String = row.get(4)?;
                let items: Vec<CanonicalTimelineItem> = serde_json::from_str(&items_json).unwrap_or_default();
                Ok(Turn {
                    id: row.get(0)?,
                    status: str_to_turn_status(&status_str),
                    started_at: row.get(2)?,
                    completed_at: row.get(3)?,
                    items,
                    error: row.get(5)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some(Thread {
            summary,
            model,
            reasoning_effort,
            permission_mode,
            turns,
            queued_turn_count: 0,
            queued_turns: Vec::new(),
            last_event_seq: 0,
            context_usage,
            locked_in_other_app: false,
            locked_by_app: None,
        }))
    }

    pub fn set_thread_context_usage(&self, thread_id: &str, usage: &ThreadContextUsage) -> StorageResult<()>
    {
        let conn = self.lock()?;
        let json = serde_json::to_string(usage)?;
        conn.execute("UPDATE thread_metadata SET context_usage_json = ?2 WHERE id = ?1", params![thread_id, json])?;
        Ok(())
    }

    pub fn set_thread_permission_mode(&self, thread_id: &str, mode: ApprovalPermissionMode) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE thread_metadata SET permission_mode = ?2, updated_at = ?3 WHERE id = ?1",
            params![thread_id, permission_mode_to_str(mode), now_rfc3339()],
        )?;
        Ok(())
    }

    pub fn set_thread_model(&self, thread_id: &str, model: Option<&str>, reasoning_effort: Option<&str>) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE thread_metadata
             SET model = COALESCE(?2, model),
                 reasoning_effort = CASE WHEN ?3 IS NOT NULL THEN ?3 ELSE reasoning_effort END,
                 updated_at = ?4
             WHERE id = ?1",
            params![thread_id, model, reasoning_effort, now_rfc3339()],
        )?;
        Ok(())
    }

    pub fn set_thread_model_exact(&self, thread_id: &str, model: Option<&str>, reasoning_effort: Option<&str>) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE thread_metadata
             SET model = ?2,
                 reasoning_effort = ?3,
                 updated_at = ?4
             WHERE id = ?1",
            params![thread_id, model, reasoning_effort, now_rfc3339()],
        )?;
        Ok(())
    }

    /// Backfills `model` / `reasoning_effort` ONLY when currently NULL so history rescans never
    /// overwrite an explicit user model selection made on a historical thread (`P1-1`).
    pub fn backfill_thread_model_if_missing(&self, thread_id: &str, model: Option<&str>, reasoning_effort: Option<&str>) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE thread_metadata
             SET model = COALESCE(model, ?2),
                 reasoning_effort = COALESCE(reasoning_effort, ?3)
             WHERE id = ?1 AND (model IS NULL OR reasoning_effort IS NULL)",
            params![thread_id, model, reasoning_effort],
        )?;
        Ok(())
    }

    pub fn find_thread_by_native_key(&self, key: &NativeSessionKey) -> StorageResult<Option<ThreadSummary>>
    {
        let conn = self.lock()?;
        Ok(conn
            .query_row(
                "SELECT id, host_id, agent, native_session_id, title, cwd, space, group_id, project_id,
                        worktree_id, pinned, archived, read_only_history, updated_at
                 FROM thread_metadata
                 WHERE host_id = ?1 AND agent = ?2 AND native_session_id = ?3",
                params![key.host_id, key.agent.key(), key.native_session_id],
                map_thread_summary_row,
            )
            .optional()?
            .flatten())
    }

    pub fn save_turn(&self, thread_id: &str, turn: &Turn) -> StorageResult<()>
    {
        let conn = self.lock()?;
        let tx = conn.unchecked_transaction()?;
        let existing_seq: Option<i64> = tx
            .query_row("SELECT seq_order FROM thread_turns WHERE turn_id = ?1", params![turn.id], |r| r.get(0))
            .optional()?;
        let seq = match existing_seq {
            Some(s) => s,
            None => tx
                .query_row("SELECT COALESCE(MAX(seq_order), -1) + 1 FROM thread_turns WHERE thread_id = ?1", params![thread_id], |r| {
                    r.get(0)
                })
                .unwrap_or(0),
        };
        let items_json = serde_json::to_string(&turn.items)?;
        tx.execute(
            "INSERT INTO thread_turns (turn_id, thread_id, seq_order, status, started_at, completed_at, items_json, error)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(turn_id) DO UPDATE SET
                status = excluded.status,
                completed_at = excluded.completed_at,
                items_json = excluded.items_json,
                error = excluded.error",
            params![
                turn.id,
                thread_id,
                seq,
                turn_status_to_str(turn.status),
                turn.started_at,
                turn.completed_at,
                items_json,
                turn.error
            ],
        )?;
        tx.execute("UPDATE thread_metadata SET updated_at = ?2 WHERE id = ?1", params![thread_id, now_rfc3339()])?;
        tx.commit()?;
        Ok(())
    }

    /// Atomically replaces all stored turns for `thread_id` (used when syncing externally updated
    /// CLI turns back into SQLite for a previously resumed non-live thread).
    pub fn replace_thread_turns(&self, thread_id: &str, turns: &[Turn], updated_at: Option<&str>) -> StorageResult<()>
    {
        let conn = self.lock()?;
        let tx = conn.unchecked_transaction()?;
        tx.execute("DELETE FROM thread_turns WHERE thread_id = ?1", params![thread_id])?;
        for (idx, turn) in turns.iter().enumerate() {
            let items_json = serde_json::to_string(&turn.items)?;
            tx.execute(
                "INSERT INTO thread_turns (turn_id, thread_id, seq_order, status, started_at, completed_at, items_json, error)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    turn.id,
                    thread_id,
                    idx as i64,
                    turn_status_to_str(turn.status),
                    turn.started_at,
                    turn.completed_at,
                    items_json,
                    turn.error
                ],
            )?;
        }
        let ts = updated_at.map(ToOwned::to_owned).unwrap_or_else(now_rfc3339);
        tx.execute("UPDATE thread_metadata SET updated_at = ?2 WHERE id = ?1", params![thread_id, ts])?;
        tx.commit()?;
        Ok(())
    }

    pub fn move_thread_to_group(&self, thread_id: &str, group_id: Option<&str>) -> StorageResult<ThreadSummary>
    {
        let conn = self.lock()?;
        let tx = conn.unchecked_transaction()?;
        if let Some(gid) = group_id {
            let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM session_groups WHERE id = ?1)", params![gid], |r| r.get(0))?;
            if !exists {
                return Err(StorageError::NotFound(format!("session group {gid}")));
            }
        }
        let changed = tx.execute(
            "UPDATE thread_metadata SET space = 'session', group_id = ?2, project_id = NULL, worktree_id = NULL, updated_at = ?3
             WHERE id = ?1",
            params![thread_id, group_id, now_rfc3339()],
        )?;
        if changed == 0 {
            return Err(StorageError::NotFound(format!("thread {thread_id}")));
        }
        let summary = tx
            .query_row(
                "SELECT id, host_id, agent, native_session_id, title, cwd, space, group_id, project_id,
                        worktree_id, pinned, archived, read_only_history, updated_at
                 FROM thread_metadata WHERE id = ?1",
                params![thread_id],
                map_thread_summary_row,
            )?
            .ok_or_else(|| StorageError::Invalid(format!("thread {thread_id} has unrecognized agent")))?;
        tx.commit()?;
        Ok(summary)
    }

    pub fn is_thread_title_locked(&self, thread_id: &str) -> StorageResult<bool>
    {
        let conn = self.lock()?;
        let locked: Option<i64> = conn
            .query_row("SELECT title_locked FROM thread_metadata WHERE id = ?1", params![thread_id], |r| r.get(0))
            .optional()?;
        Ok(locked.unwrap_or(0) != 0)
    }

    pub fn update_thread_meta(&self, thread_id: &str, title: Option<String>, pinned: Option<bool>, archived: Option<bool>) -> StorageResult<ThreadSummary>
    {
        self.update_thread_meta_inner(thread_id, title, pinned, archived, true)
    }

    /// Updates title from automatic agent driver events without locking out future explicit renames
    /// and without overwriting a title already locked by explicit user rename (`#5`).
    pub fn update_thread_title_from_driver(&self, thread_id: &str, title: String) -> StorageResult<Option<ThreadSummary>>
    {
        if self.is_thread_title_locked(thread_id)? {
            return Ok(None);
        }
        self.update_thread_meta_inner(thread_id, Some(title), None, None, false).map(Some)
    }

    fn update_thread_meta_inner(&self, thread_id: &str, title: Option<String>, pinned: Option<bool>, archived: Option<bool>, lock_title: bool) -> StorageResult<ThreadSummary>
    {
        let conn = self.lock()?;
        let tx = conn.unchecked_transaction()?;
        let clean_title = title.and_then(|t| {
            let trimmed = t.trim().to_owned();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        });
        let lock_flag = if lock_title && clean_title.is_some() { Some(1i64) } else { None };
        let changed = tx.execute(
            "UPDATE thread_metadata
             SET title = COALESCE(?2, title),
                 title_locked = COALESCE(?3, title_locked),
                 pinned = COALESCE(?4, pinned),
                 archived = COALESCE(?5, archived),
                 updated_at = ?6
             WHERE id = ?1",
            params![thread_id, clean_title, lock_flag, pinned.map(i64::from), archived.map(i64::from), now_rfc3339()],
        )?;
        if changed == 0 {
            return Err(StorageError::NotFound(format!("thread {thread_id}")));
        }
        let summary = tx
            .query_row(
                "SELECT id, host_id, agent, native_session_id, title, cwd, space, group_id, project_id,
                        worktree_id, pinned, archived, read_only_history, updated_at
                 FROM thread_metadata WHERE id = ?1",
                params![thread_id],
                map_thread_summary_row,
            )?
            .ok_or_else(|| StorageError::Invalid(format!("thread {thread_id} has unrecognized agent")))?;
        tx.commit()?;
        Ok(summary)
    }

    /// Removes stale empty threads that never produced a single turn or native CLI session
    /// (prevents ghost `"New Codex Thread"` entries from persisting in the sidebar).
    pub fn prune_empty_unstarted_threads(&self) -> StorageResult<usize>
    {
        let conn = self.lock()?;
        let deleted = conn.execute(
            "DELETE FROM thread_metadata
             WHERE native_session_id IS NULL
               AND NOT EXISTS (SELECT 1 FROM thread_turns tt WHERE tt.thread_id = thread_metadata.id)",
            [],
        )?;
        Ok(deleted)
    }

    /// Permanently removes a thread from AkironMux without adding a hidden tombstone
    /// (used after deleting the underlying native CLI session record).
    pub fn delete_thread_permanently(&self, thread_id: &str) -> StorageResult<()>
    {
        let conn = self.lock()?;
        let changed = conn.execute("DELETE FROM thread_metadata WHERE id = ?1", params![thread_id])?;
        if changed == 0 {
            return Err(StorageError::NotFound(format!("thread {thread_id}")));
        }
        Ok(())
    }

    /// Deletes thread metadata from AkironMux and writes a tombstone for native history
    /// so subsequent incremental scans never resurrect it. Never deletes native CLI files.
    pub fn delete_thread_with_tombstone(&self, thread_id: &str) -> StorageResult<()>
    {
        let conn = self.lock()?;
        let tx = conn.unchecked_transaction()?;
        let row: Option<(String, String, Option<String>)> = tx
            .query_row("SELECT host_id, agent, native_session_id FROM thread_metadata WHERE id = ?1", params![thread_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?;
        let Some((host_id, agent, native_session_id)) = row else {
            return Err(StorageError::NotFound(format!("thread {thread_id}")));
        };
        if let Some(native_id) = native_session_id {
            tx.execute(
                "INSERT OR REPLACE INTO hidden_native_sessions (host_id, agent, native_session_id, hidden_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![host_id, agent, native_id, now_rfc3339()],
            )?;
        }
        tx.execute("DELETE FROM thread_metadata WHERE id = ?1", params![thread_id])?;
        tx.commit()?;
        Ok(())
    }
}

fn map_thread_summary_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<ThreadSummary>>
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
