//! SQLite storage operations for Native History Index rows, hidden tombstones, and stale pruning.

use akmux_protocol::*;
use rusqlite::{params, OptionalExtension};

use super::{try_str_to_agent, DaemonStorage, NativeHistoryIndexRow, StorageResult};

impl DaemonStorage
{
    pub fn update_native_history_title(&self, key: &NativeSessionKey, title: &str) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE native_history_index SET title = ?4
             WHERE host_id = ?1 AND agent = ?2 AND native_session_id = ?3",
            params![key.host_id, key.agent.key(), key.native_session_id, title],
        )?;
        Ok(())
    }

    pub fn update_native_history_archived(&self, key: &NativeSessionKey, native_archived: bool) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE native_history_index SET native_archived = ?4
             WHERE host_id = ?1 AND agent = ?2 AND native_session_id = ?3",
            params![key.host_id, key.agent.key(), key.native_session_id, i64::from(native_archived)],
        )?;
        Ok(())
    }

    pub fn delete_native_history_row(&self, key: &NativeSessionKey) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute(
            "DELETE FROM native_history_index WHERE host_id = ?1 AND agent = ?2 AND native_session_id = ?3",
            params![key.host_id, key.agent.key(), key.native_session_id],
        )?;
        Ok(())
    }

    pub fn is_native_session_hidden(&self, key: &NativeSessionKey) -> StorageResult<bool>
    {
        let conn = self.lock()?;
        Ok(conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM hidden_native_sessions WHERE host_id = ?1 AND agent = ?2 AND native_session_id = ?3)",
            params![key.host_id, key.agent.key(), key.native_session_id],
            |r| r.get(0),
        )?)
    }

    pub fn clear_hidden_native_sessions(&self, host_id: &str) -> StorageResult<usize>
    {
        let conn = self.lock()?;
        Ok(conn.execute("DELETE FROM hidden_native_sessions WHERE host_id = ?1", params![host_id])?)
    }

    pub fn upsert_native_history_row(&self, row: &NativeHistoryIndexRow) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO native_history_index (
                host_id, agent, native_session_id, source_path, mtime_ns, size_bytes,
                title, cwd, preview, subagent_count, updated_at, model, reasoning_effort, native_archived
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(host_id, agent, native_session_id) DO UPDATE SET
                source_path = excluded.source_path,
                mtime_ns = excluded.mtime_ns,
                size_bytes = excluded.size_bytes,
                title = excluded.title,
                cwd = excluded.cwd,
                preview = excluded.preview,
                subagent_count = excluded.subagent_count,
                updated_at = excluded.updated_at,
                model = COALESCE(excluded.model, native_history_index.model),
                reasoning_effort = COALESCE(excluded.reasoning_effort, native_history_index.reasoning_effort),
                native_archived = COALESCE(excluded.native_archived, native_history_index.native_archived)",
            params![
                row.key.host_id,
                row.key.agent.key(),
                row.key.native_session_id,
                row.source_path,
                row.mtime_ns,
                row.size_bytes,
                row.title,
                row.cwd,
                row.preview,
                i64::from(row.subagent_count),
                row.updated_at,
                row.model,
                row.reasoning_effort,
                row.native_archived.map(i64::from),
            ],
        )?;
        Ok(())
    }

    pub fn get_native_history_row(&self, key: &NativeSessionKey) -> StorageResult<Option<NativeHistoryIndexRow>>
    {
        let conn = self.lock()?;
        Ok(conn
            .query_row(
                "SELECT host_id, agent, native_session_id, source_path, mtime_ns, size_bytes,
                        title, cwd, preview, subagent_count, updated_at, model, reasoning_effort, native_archived
                 FROM native_history_index
                 WHERE host_id = ?1 AND agent = ?2 AND native_session_id = ?3",
                params![key.host_id, key.agent.key(), key.native_session_id],
                |r| {
                    let agent_str: String = r.get(1)?;
                    let Some(agent) = try_str_to_agent(&agent_str) else {
                        return Ok(None);
                    };
                    Ok(Some(NativeHistoryIndexRow {
                        key: NativeSessionKey {
                            host_id: r.get(0)?,
                            agent,
                            native_session_id: r.get(2)?,
                        },
                        source_path: r.get(3)?,
                        mtime_ns: r.get(4)?,
                        size_bytes: r.get(5)?,
                        title: r.get(6)?,
                        cwd: r.get(7)?,
                        preview: r.get(8)?,
                        subagent_count: r.get::<_, i64>(9)? as u32,
                        updated_at: r.get(10)?,
                        model: r.get(11)?,
                        reasoning_effort: r.get(12)?,
                        native_archived: r.get::<_, Option<i64>>(13)?.map(|v| v != 0),
                    }))
                },
            )
            .optional()?
            .flatten())
    }

    pub fn list_native_history_rows(&self, host_id: &str) -> StorageResult<Vec<NativeHistoryIndexRow>>
    {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT host_id, agent, native_session_id, source_path, mtime_ns, size_bytes,
                    title, cwd, preview, subagent_count, updated_at, model, reasoning_effort, native_archived
             FROM native_history_index WHERE host_id = ?1 ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map(params![host_id], |r| {
            let agent_str: String = r.get(1)?;
            let Some(agent) = try_str_to_agent(&agent_str) else {
                return Ok(None);
            };
            Ok(Some(NativeHistoryIndexRow {
                key: NativeSessionKey {
                    host_id: r.get(0)?,
                    agent,
                    native_session_id: r.get(2)?,
                },
                source_path: r.get(3)?,
                mtime_ns: r.get(4)?,
                size_bytes: r.get(5)?,
                title: r.get(6)?,
                cwd: r.get(7)?,
                preview: r.get(8)?,
                subagent_count: r.get::<_, i64>(9)? as u32,
                updated_at: r.get(10)?,
                model: r.get(11)?,
                reasoning_effort: r.get(12)?,
                native_archived: r.get::<_, Option<i64>>(13)?.map(|v| v != 0),
            }))
        })?;
        let mut out = Vec::new();
        for row in rows {
            if let Some(entry) = row? {
                out.push(entry);
            }
        }
        Ok(out)
    }

    /// Removes stale read-only native history entries (e.g. previously leaked subagents)
    /// for one Agent when a fresh authoritative scan confirms they are not top-level sessions.
    /// Never touches native CLI files or user-written threads (`read_only_history = 0`).
    pub fn prune_stale_native_agent_threads(&self, host_id: &str, agent: AgentKind, valid_native_ids: &std::collections::HashSet<String>) -> StorageResult<usize>
    {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let existing: Vec<String> = {
            let mut stmt = tx.prepare("SELECT native_session_id FROM native_history_index WHERE host_id = ?1 AND agent = ?2")?;
            let rows = stmt.query_map(params![host_id, agent.key()], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
            rows
        };

        let mut pruned = 0usize;
        for nid in existing {
            if valid_native_ids.contains(&nid) {
                continue;
            }
            tx.execute(
                "DELETE FROM native_history_index WHERE host_id = ?1 AND agent = ?2 AND native_session_id = ?3",
                params![host_id, agent.key(), nid],
            )?;
            let changed = tx.execute(
                "DELETE FROM thread_metadata WHERE host_id = ?1 AND agent = ?2 AND native_session_id = ?3 AND read_only_history = 1",
                params![host_id, agent.key(), nid],
            )?;
            pruned += changed;
        }
        tx.commit()?;
        Ok(pruned)
    }
}
