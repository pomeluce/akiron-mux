//! Tree-structured conversation branching persistence for ChatGPT-style edit-and-resend.

use std::collections::{HashMap, HashSet};

use akmux_protocol::*;
use rusqlite::{params, Connection, OptionalExtension};

use super::{now_rfc3339, str_to_turn_status, turn_status_to_str, DaemonStorage, StorageError, StorageResult};

pub const MAIN_BRANCH_ID: &str = "main";

pub struct StoredTurnRow
{
    pub turn: Turn,
    pub raw_parent: Option<String>,
    pub branch_id: Option<String>,
}

pub struct EditBranchContext
{
    pub parent_turn_id: Option<TurnId>,
    pub ancestor_turns: Vec<Turn>,
    pub new_branch_id: String,
}

/// Loads all turn rows for a thread in `seq_order`.
pub(super) fn load_all_turn_rows(conn: &Connection, thread_id: &str) -> StorageResult<Vec<StoredTurnRow>>
{
    let mut stmt = conn.prepare(
        "SELECT turn_id, status, started_at, completed_at, items_json, error, parent_turn_id, branch_id
         FROM thread_turns WHERE thread_id = ?1 ORDER BY seq_order ASC",
    )?;
    let rows = stmt
        .query_map(params![thread_id], |row| {
            let status_str: String = row.get(1)?;
            let items_json: String = row.get(4)?;
            let items: Vec<CanonicalTimelineItem> = serde_json::from_str(&items_json).unwrap_or_default();
            let raw_parent: Option<String> = row.get(6)?;
            let branch_id: Option<String> = row.get(7)?;
            Ok(StoredTurnRow {
                turn: Turn {
                    id: row.get(0)?,
                    parent_turn_id: raw_parent.as_deref().filter(|s| !s.is_empty()).map(ToOwned::to_owned),
                    branch_info: None,
                    status: str_to_turn_status(&status_str),
                    started_at: row.get(2)?,
                    completed_at: row.get(3)?,
                    items,
                    error: row.get(5)?,
                },
                raw_parent,
                branch_id,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Computes effective parent keys (`""` for root) while treating legacy `NULL` parent rows
/// as a linear chain in `seq_order`.
fn compute_effective_parents(rows: &[StoredTurnRow]) -> Vec<String>
{
    let mut parents = Vec::with_capacity(rows.len());
    let mut prev_id: Option<&str> = None;
    for row in rows {
        let key = match row.raw_parent.as_deref() {
            Some(explicit) => explicit.to_owned(),
            None => prev_id.unwrap_or("").to_owned(),
        };
        parents.push(key);
        prev_id = Some(row.turn.id.as_str());
    }
    parents
}

/// Resolves the currently active linear turn path from root through `thread_branch_selections`,
/// populating `Turn.parent_turn_id` and `Turn.branch_info` (whenever sibling count >= 2).
/// Returns `(active_turns, active_branch_id)`.
pub(super) fn resolve_active_branch_turns_conn(conn: &Connection, thread_id: &str) -> StorageResult<(Vec<Turn>, Option<String>)>
{
    let rows = load_all_turn_rows(conn, thread_id)?;
    if rows.is_empty() {
        return Ok((Vec::new(), None));
    }

    let eff_parents = compute_effective_parents(&rows);
    let mut children_by_parent: HashMap<String, Vec<usize>> = HashMap::new();
    for (idx, pkey) in eff_parents.iter().enumerate() {
        children_by_parent.entry(pkey.clone()).or_default().push(idx);
    }

    let mut selections: HashMap<String, String> = HashMap::new();
    let mut sel_stmt = conn.prepare("SELECT parent_key, selected_turn_id FROM thread_branch_selections WHERE thread_id = ?1")?;
    for pair in sel_stmt.query_map(params![thread_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (pk, tid) = pair?;
        selections.insert(pk, tid);
    }

    let mut active_turns = Vec::new();
    let mut active_branch_id: Option<String> = None;
    let mut visited = HashSet::new();
    let mut cur_parent = String::new();

    while let Some(siblings) = children_by_parent.get(&cur_parent) {
        if siblings.is_empty() {
            break;
        }
        let chosen_pos = selections
            .get(&cur_parent)
            .and_then(|sel_tid| siblings.iter().position(|&idx| rows[idx].turn.id == *sel_tid))
            .unwrap_or(siblings.len() - 1);
        let row_idx = siblings[chosen_pos];
        let mut turn = rows[row_idx].turn.clone();
        if !visited.insert(turn.id.clone()) {
            break;
        }
        turn.parent_turn_id = if cur_parent.is_empty() { None } else { Some(cur_parent.clone()) };
        if siblings.len() >= 2 {
            turn.branch_info = Some(TurnBranchInfo {
                sibling_index: chosen_pos + 1,
                sibling_count: siblings.len(),
                prev_turn_id: chosen_pos.checked_sub(1).map(|i| rows[siblings[i]].turn.id.clone()),
                next_turn_id: (chosen_pos + 1 < siblings.len()).then(|| rows[siblings[chosen_pos + 1]].turn.id.clone()),
            });
        }
        if let Some(bid) = &rows[row_idx].branch_id {
            active_branch_id = Some(bid.clone());
        }
        cur_parent = turn.id.clone();
        active_turns.push(turn);
    }

    Ok((active_turns, active_branch_id))
}

impl DaemonStorage
{
    pub fn is_thread_branched(&self, thread_id: &str) -> StorageResult<bool>
    {
        let conn = self.lock()?;
        let branch_count: i64 = conn.query_row("SELECT COUNT(*) FROM thread_branches WHERE thread_id = ?1", params![thread_id], |r| r.get(0))?;
        if branch_count > 1 {
            return Ok(true);
        }
        let has_fork: bool = conn.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM thread_turns
                WHERE thread_id = ?1 AND parent_turn_id IS NOT NULL
                GROUP BY parent_turn_id HAVING COUNT(*) > 1
            )",
            params![thread_id],
            |r| r.get(0),
        )?;
        Ok(has_fork)
    }

    pub fn active_branch_id(&self, thread_id: &str) -> StorageResult<Option<String>>
    {
        let conn = self.lock()?;
        let (_, branch_id) = resolve_active_branch_turns_conn(&conn, thread_id)?;
        Ok(branch_id)
    }

    pub fn set_branch_native_session_id(&self, thread_id: &str, branch_id: &str, native_session_id: Option<&str>) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO thread_branches (thread_id, branch_id, native_session_id, created_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(thread_id, branch_id) DO UPDATE SET native_session_id = excluded.native_session_id",
            params![thread_id, branch_id, native_session_id, now_rfc3339()],
        )?;
        Ok(())
    }

    pub fn set_thread_native_session_id(&self, thread_id: &str, native_session_id: Option<&str>) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE thread_metadata SET native_session_id = ?2, updated_at = ?3 WHERE id = ?1",
            params![thread_id, native_session_id, now_rfc3339()],
        )?;
        Ok(())
    }

    /// Saves a turn explicitly attached to `(parent_turn_id, branch_id)` and selects it as active at its parent.
    pub fn save_turn_on_branch(&self, thread_id: &str, turn: &Turn, parent_turn_id: Option<&str>, branch_id: &str) -> StorageResult<()>
    {
        let conn = self.lock()?;
        let tx = conn.unchecked_transaction()?;
        let parent_key = parent_turn_id.unwrap_or("");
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
            "INSERT INTO thread_turns (turn_id, thread_id, seq_order, status, started_at, completed_at, items_json, error, parent_turn_id, branch_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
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
                turn.error,
                parent_key,
                branch_id,
            ],
        )?;
        tx.execute(
            "INSERT INTO thread_branch_selections (thread_id, parent_key, selected_turn_id)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(thread_id, parent_key) DO UPDATE SET selected_turn_id = excluded.selected_turn_id",
            params![thread_id, parent_key, turn.id],
        )?;
        tx.execute("UPDATE thread_metadata SET updated_at = ?2 WHERE id = ?1", params![thread_id, now_rfc3339()])?;
        tx.commit()?;
        Ok(())
    }

    /// Prepares a new conversation branch at `target_turn_id`:
    /// - Backfills explicit `parent_turn_id` & `branch_id` on legacy linear rows so the original
    ///   branch and its `native_session_id` stay preserved under `thread_branches`.
    /// - Creates a new branch ID record and returns `(parent_turn_id, ancestor_turns, new_branch_id)`.
    pub fn prepare_edit_branch_context(&self, thread_id: &str, target_turn_id: &str) -> StorageResult<EditBranchContext>
    {
        let conn = self.lock()?;
        let tx = conn.unchecked_transaction()?;

        let current_native_id: Option<String> = tx
            .query_row("SELECT native_session_id FROM thread_metadata WHERE id = ?1", params![thread_id], |r| r.get(0))
            .optional()?
            .flatten();

        let rows = load_all_turn_rows(&tx, thread_id)?;
        let eff_parents = compute_effective_parents(&rows);

        // Ensure legacy rows have explicit parent_turn_id & branch_id before creating a fork.
        let mut active_branch_id = MAIN_BRANCH_ID.to_owned();
        for (idx, row) in rows.iter().enumerate() {
            if let Some(ref bid) = row.branch_id {
                active_branch_id = bid.clone();
            }
            if row.raw_parent.is_none() || row.branch_id.is_none() {
                let bid = row.branch_id.as_deref().unwrap_or(MAIN_BRANCH_ID);
                tx.execute(
                    "UPDATE thread_turns SET parent_turn_id = ?2, branch_id = ?3 WHERE turn_id = ?1",
                    params![row.turn.id, eff_parents[idx], bid],
                )?;
            }
        }
        // Always persist the active branch's current native_session_id in `thread_branches` before forking
        // so switching back to the original branch restores its exact CLI session and prevents scanner duplication.
        tx.execute(
            "INSERT INTO thread_branches (thread_id, branch_id, native_session_id, created_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(thread_id, branch_id) DO UPDATE SET
                native_session_id = COALESCE(thread_branches.native_session_id, excluded.native_session_id)",
            params![thread_id, active_branch_id, current_native_id, now_rfc3339()],
        )?;

        let Some(target_idx) = rows.iter().position(|r| r.turn.id == target_turn_id) else {
            return Err(StorageError::NotFound(format!("turn {target_turn_id}")));
        };
        let parent_key = eff_parents[target_idx].clone();
        let parent_turn_id = if parent_key.is_empty() { None } else { Some(parent_key.clone()) };

        // Walk ancestors from `parent_key` up to root so the new branch receives exact prior context.
        let by_id: HashMap<&str, usize> = rows.iter().enumerate().map(|(i, r)| (r.turn.id.as_str(), i)).collect();
        let mut ancestor_turns = Vec::new();
        let mut cur = parent_key;
        let mut seen = HashSet::new();
        while !cur.is_empty() && seen.insert(cur.clone()) {
            let Some(&idx) = by_id.get(cur.as_str()) else {
                break;
            };
            ancestor_turns.push(rows[idx].turn.clone());
            cur = eff_parents[idx].clone();
        }
        ancestor_turns.reverse();

        // Preserve selection for ancestors leading up to the branch point.
        for anc in &ancestor_turns {
            if let Some(&idx) = by_id.get(anc.id.as_str()) {
                tx.execute(
                    "INSERT INTO thread_branch_selections (thread_id, parent_key, selected_turn_id)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(thread_id, parent_key) DO UPDATE SET selected_turn_id = excluded.selected_turn_id",
                    params![thread_id, eff_parents[idx], anc.id],
                )?;
            }
        }

        let new_branch_id = format!("br-{}", uuid::Uuid::new_v4());
        tx.execute(
            "INSERT INTO thread_branches (thread_id, branch_id, native_session_id, created_at)
             VALUES (?1, ?2, NULL, ?3)",
            params![thread_id, new_branch_id, now_rfc3339()],
        )?;
        // New branch starts with its own fresh native CLI session (original branch keeps its own).
        // Lock any existing meaningful title so driver auto-titles on the new branch session never overwrite it.
        let existing_title: Option<String> = tx
            .query_row("SELECT title FROM thread_metadata WHERE id = ?1", params![thread_id], |r| r.get(0))
            .optional()?;
        let should_lock_title = existing_title.as_deref().is_some_and(is_meaningful_thread_title);
        tx.execute(
            "UPDATE thread_metadata
             SET native_session_id = NULL,
                 read_only_history = 0,
                 title_locked = CASE WHEN ?3 != 0 THEN 1 ELSE title_locked END,
                 updated_at = ?2
             WHERE id = ?1",
            params![thread_id, now_rfc3339(), i64::from(should_lock_title)],
        )?;
        tx.commit()?;

        Ok(EditBranchContext {
            parent_turn_id,
            ancestor_turns,
            new_branch_id,
        })
    }

    /// Switches the active branch selection so `target_turn_id` becomes active at its fork point,
    /// synchronizes `thread_metadata.native_session_id` to the newly active branch, and returns
    /// the resolved active branch ID.
    pub fn switch_turn_branch(&self, thread_id: &str, target_turn_id: &str) -> StorageResult<Option<String>>
    {
        let conn = self.lock()?;
        let tx = conn.unchecked_transaction()?;

        let rows = load_all_turn_rows(&tx, thread_id)?;
        let eff_parents = compute_effective_parents(&rows);
        let by_id: HashMap<&str, usize> = rows.iter().enumerate().map(|(i, r)| (r.turn.id.as_str(), i)).collect();

        if !by_id.contains_key(target_turn_id) {
            return Err(StorageError::NotFound(format!("turn {target_turn_id}")));
        }

        // Walk from target up to root, updating selections along the path so target is reachable.
        let mut cur_id = target_turn_id.to_owned();
        let mut seen = HashSet::new();
        while seen.insert(cur_id.clone()) {
            let Some(&idx) = by_id.get(cur_id.as_str()) else {
                break;
            };
            let pkey = &eff_parents[idx];
            tx.execute(
                "INSERT INTO thread_branch_selections (thread_id, parent_key, selected_turn_id)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(thread_id, parent_key) DO UPDATE SET selected_turn_id = excluded.selected_turn_id",
                params![thread_id, pkey, cur_id],
            )?;
            if pkey.is_empty() {
                break;
            }
            cur_id = pkey.clone();
        }

        let (_, active_branch_id) = resolve_active_branch_turns_conn(&tx, thread_id)?;
        if let Some(ref bid) = active_branch_id {
            let branch_native: Option<String> = tx
                .query_row(
                    "SELECT native_session_id FROM thread_branches WHERE thread_id = ?1 AND branch_id = ?2",
                    params![thread_id, bid],
                    |r| r.get(0),
                )
                .optional()?
                .flatten();
            tx.execute(
                "UPDATE thread_metadata SET native_session_id = ?2, updated_at = ?3 WHERE id = ?1",
                params![thread_id, branch_native, now_rfc3339()],
            )?;
        }
        tx.commit()?;
        Ok(active_branch_id)
    }

    /// Atomically binds `native_session_id` to `(thread_id, branch_id)` without overwriting
    /// `space`, `group_id`, or `title`, and removes any premature read-only `nat-*` duplicate
    /// created by background history scanning during session startup.
    pub fn bind_thread_native_session(&self, thread_id: &str, branch_id: &str, native_session_id: &str) -> StorageResult<Vec<ThreadId>>
    {
        let conn = self.lock()?;
        let tx = conn.unchecked_transaction()?;
        let owner: Option<(String, String)> = tx
            .query_row("SELECT host_id, agent FROM thread_metadata WHERE id = ?1", params![thread_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        let Some((host_id, agent_key)) = owner else {
            return Ok(Vec::new());
        };
        let ts = now_rfc3339();
        tx.execute(
            "UPDATE thread_metadata
             SET native_session_id = ?2, read_only_history = 0, updated_at = ?3
             WHERE id = ?1",
            params![thread_id, native_session_id, ts],
        )?;
        tx.execute(
            "INSERT INTO thread_branches (thread_id, branch_id, native_session_id, created_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(thread_id, branch_id) DO UPDATE SET native_session_id = excluded.native_session_id",
            params![thread_id, branch_id, native_session_id, ts],
        )?;
        let phantom_ids: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT id FROM thread_metadata
                 WHERE id != ?1 AND host_id = ?2 AND agent = ?3 AND native_session_id = ?4 AND read_only_history = 1",
            )?;
            let rows = stmt
                .query_map(params![thread_id, host_id, agent_key, native_session_id], |r| r.get(0))?
                .collect::<Result<Vec<String>, _>>()?;
            rows
        };
        for pid in &phantom_ids {
            tx.execute("DELETE FROM thread_metadata WHERE id = ?1", params![pid])?;
        }
        tx.commit()?;
        Ok(phantom_ids)
    }

    /// Returns `true` when an AkironMux Session-space thread for `(host_id, agent, cwd)` is currently
    /// awaiting its initial/branched `NativeSessionBound` (`native_session_id IS NULL`).
    pub fn has_pending_session_thread_for_cwd(&self, host_id: &str, agent: AgentKind, cwd: &str) -> StorageResult<bool>
    {
        let conn = self.lock()?;
        let norm = super::normalize_path(cwd);
        let exists: bool = conn.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM thread_metadata
                WHERE host_id = ?1 AND agent = ?2 AND space = 'session' AND native_session_id IS NULL
                  AND (cwd = ?3 OR cwd = ?4)
            )",
            params![host_id, agent.key(), cwd, norm],
            |r| r.get(0),
        )?;
        Ok(exists)
    }

    /// Locks the current thread title against future driver auto-title overwrites.
    pub fn lock_thread_title(&self, thread_id: &str) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute("UPDATE thread_metadata SET title_locked = 1 WHERE id = ?1", params![thread_id])?;
        Ok(())
    }

    /// Returns every distinct non-empty `native_session_id` associated with `thread_id`
    /// across both `thread_metadata` (active branch) and `thread_branches` (all sibling/historical branches).
    pub fn list_thread_native_session_ids(&self, thread_id: &str) -> StorageResult<Vec<String>>
    {
        let conn = self.lock()?;
        list_thread_native_session_ids_conn(&conn, thread_id)
    }
}

pub(super) fn list_thread_native_session_ids_conn(conn: &Connection, thread_id: &str) -> StorageResult<Vec<String>>
{
    let mut stmt = conn.prepare(
        "SELECT native_session_id FROM thread_metadata WHERE id = ?1 AND native_session_id IS NOT NULL
         UNION
         SELECT native_session_id FROM thread_branches WHERE thread_id = ?1 AND native_session_id IS NOT NULL",
    )?;
    let ids = stmt
        .query_map(params![thread_id], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|s| !s.trim().is_empty())
        .collect();
    Ok(ids)
}

pub(super) fn is_meaningful_thread_title(title: &str) -> bool
{
    let t = title.trim();
    !t.is_empty() && t != "Untitled" && !(t.starts_with("New ") && t.ends_with(" Thread"))
}
