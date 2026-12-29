//! Codex CLI native history scanner & rollout parser (`state_5.sqlite` + `sessions/**/*.jsonl`).

mod meta;
mod rollout;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use akmux_protocol::*;
use rusqlite::{Connection, OpenFlags};

use super::{collect_jsonl_files, default_title_for_cwd, file_fingerprint, truncate_title, NativeHistoryScanner, ScanReport};
use crate::storage::{normalize_path, now_rfc3339, DaemonStorage, NativeHistoryIndexRow, StorageResult};
use meta::{
    codex_rollout_has_user_message, epoch_secs_to_rfc3339, extract_codex_parent_from_source_str, is_codex_subagent_source_str, read_codex_first_meta,
    read_codex_first_user_message, read_codex_session_index, table_columns,
};

pub use rollout::{extract_codex_context_usage, extract_codex_model_and_effort, parse_codex_rollout_bundle, parse_codex_rollout_turns};

impl NativeHistoryScanner
{
    pub(super) fn scan_codex(&self, storage: &DaemonStorage, report: &mut ScanReport) -> StorageResult<()>
    {
        let index_titles = read_codex_session_index(&self.roots.codex_home.join("session_index.jsonl"));
        let mut valid_ids = HashSet::<String>::new();

        // Primary index aligned with `codex resume`: read-only `state_5.sqlite` when present.
        let state_db = self.roots.codex_home.join("state_5.sqlite");
        if state_db.is_file() {
            if let Ok(conn) = Connection::open_with_flags(&state_db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX) {
                let _ = conn.busy_timeout(Duration::from_millis(500));
                let _ = conn.execute_batch("PRAGMA query_only = ON;");
                let mut child_counts: HashMap<String, u32> = HashMap::new();
                let mut spawned_children: HashSet<String> = HashSet::new();
                if let Ok(mut edge_stmt) = conn.prepare("SELECT parent_thread_id, child_thread_id FROM thread_spawn_edges") {
                    if let Ok(iter) = edge_stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
                        for (pid, cid) in iter.flatten() {
                            spawned_children.insert(cid);
                            if !pid.trim().is_empty() {
                                *child_counts.entry(pid).or_insert(0) += 1;
                            }
                        }
                    }
                }

                let cols = table_columns(&conn, "threads");
                let parent_expr = if cols.contains("attached_thread_parent_id") {
                    "attached_thread_parent_id"
                } else {
                    "NULL"
                };
                let preview_expr = if cols.contains("preview") { "preview" } else { "''" };
                let name_expr = if cols.contains("name") { "name" } else { "NULL" };
                let sql = format!(
                    "SELECT id, rollout_path, source, cwd, title, first_user_message, has_user_event, archived, {parent_expr}, updated_at, {preview_expr}, {name_expr}
                     FROM threads"
                );

                if let Ok(mut stmt) = conn.prepare(&sql) {
                    let mut rows = Vec::new();
                    let mut scan_clean = false;
                    if let Ok(iter) = stmt.query_map([], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1).unwrap_or_default(),
                            r.get::<_, String>(2).unwrap_or_default(),
                            r.get::<_, String>(3).unwrap_or_default(),
                            r.get::<_, String>(4).unwrap_or_default(),
                            r.get::<_, String>(5).unwrap_or_default(),
                            r.get::<_, i64>(6).unwrap_or(0),
                            r.get::<_, i64>(7).unwrap_or(0),
                            r.get::<_, Option<String>>(8).unwrap_or(None),
                            r.get::<_, i64>(9).unwrap_or(0),
                            r.get::<_, String>(10).unwrap_or_default(),
                            r.get::<_, Option<String>>(11).unwrap_or(None),
                        ))
                    }) {
                        scan_clean = true;
                        for res in iter {
                            let Ok(item) = res else {
                                scan_clean = false;
                                continue;
                            };
                            let (id, rollout_path, source, cwd, title, first_msg, has_user, archived, attached_parent, updated_epoch, preview, custom_name) = item;
                            let is_subagent =
                                is_codex_subagent_source_str(&source) || spawned_children.contains(&id) || attached_parent.as_deref().is_some_and(|p| !p.trim().is_empty());
                            if is_subagent {
                                if !spawned_children.contains(&id) {
                                    if let Some(pid) = extract_codex_parent_from_source_str(&source).or(attached_parent) {
                                        *child_counts.entry(pid).or_insert(0) += 1;
                                    }
                                }
                                continue;
                            }
                            let is_archived = archived != 0;
                            // Real Codex CLI builds leave `has_user_event = 0` on normal `cli`/`vscode` threads,
                            // so verify actual user content via title / first_user_message / preview / rollout file.
                            let path = PathBuf::from(&rollout_path);
                            let clean_title = custom_name.as_deref().and_then(sanitize_user_message).or_else(|| sanitize_user_message(&title));
                            let clean_first = sanitize_user_message(&first_msg);
                            let clean_preview = sanitize_user_message(&preview);
                            let has_content = has_user != 0
                                || clean_title.is_some()
                                || clean_first.is_some()
                                || clean_preview.is_some()
                                || (path.is_file() && codex_rollout_has_user_message(&path));
                            if !has_content {
                                continue;
                            }
                            rows.push((id, rollout_path, cwd, clean_title, clean_first, clean_preview, updated_epoch, is_archived));
                        }
                    }

                    for (id, rollout_path, cwd, clean_title, clean_first, clean_preview, updated_epoch, is_archived) in rows {
                        report.scanned_files += 1;
                        valid_ids.insert(id.clone());
                        let path = PathBuf::from(&rollout_path);
                        let (mtime_ns, size_bytes) = file_fingerprint(&path).unwrap_or((updated_epoch, 0));
                        let key = NativeSessionKey {
                            host_id: self.host_id.clone(),
                            agent: AgentKind::Codex,
                            native_session_id: id.clone(),
                        };
                        let existing_row = storage.get_native_history_row(&key).ok().flatten();
                        // If Codex natively flipped a thread from archived -> unarchived externally,
                        // propagate that unarchive to `thread_metadata` without touching AkironMux-only archives.
                        if existing_row.as_ref().and_then(|p| p.native_archived) == Some(true) && !is_archived {
                            if let Ok(Some(mut thr)) = storage.find_thread_by_native_key(&key) {
                                if thr.archived {
                                    thr.archived = false;
                                    let _ = storage.upsert_thread(&thr, None, None);
                                }
                            }
                        }
                        let resolved_title = index_titles
                            .get(&id)
                            .map(|(t, _)| t.clone())
                            .filter(|t| !t.trim().is_empty())
                            .or_else(|| clean_title.as_deref().map(truncate_title))
                            .or_else(|| clean_first.as_deref().map(truncate_title))
                            .or_else(|| clean_preview.as_deref().map(truncate_title))
                            .unwrap_or_else(|| default_title_for_cwd(AgentKind::Codex, &cwd));
                        let updated_at = index_titles
                            .get(&id)
                            .map(|(_, u)| u.clone())
                            .filter(|u| !u.is_empty())
                            .unwrap_or_else(|| epoch_secs_to_rfc3339(updated_epoch));
                        if let Some(prev) = existing_row.as_ref() {
                            if mtime_ns != 0
                                && prev.mtime_ns == mtime_ns
                                && prev.size_bytes == size_bytes
                                && prev.title == resolved_title
                                && prev.updated_at == updated_at
                                && prev.native_archived == Some(is_archived)
                            {
                                report.skipped_unchanged += 1;
                                continue;
                            }
                        }
                        let (detected_model, detected_effort) = if path.is_file() { extract_codex_model_and_effort(&path) } else { (None, None) };
                        let preview_text = clean_first.or(clean_preview).map(|s| truncate_title(&s)).unwrap_or_default();
                        storage.upsert_native_history_row(&NativeHistoryIndexRow {
                            key,
                            source_path: rollout_path,
                            mtime_ns,
                            size_bytes,
                            title: resolved_title,
                            cwd: normalize_path(&cwd),
                            preview: preview_text,
                            subagent_count: child_counts.get(&id).copied().unwrap_or(0),
                            updated_at,
                            model: detected_model,
                            reasoning_effort: detected_effort,
                            native_archived: Some(is_archived),
                        })?;
                    }
                    if scan_clean {
                        let _ = storage.prune_stale_native_agent_threads(&self.host_id, AgentKind::Codex, &valid_ids);
                    }
                    return Ok(());
                }
            }
        }

        // Fallback when `state_5.sqlite` is absent: scan `sessions/**/*.jsonl`
        let sessions_dir = self.roots.codex_home.join("sessions");
        if !sessions_dir.is_dir() {
            return Ok(());
        }

        let mut files = Vec::new();
        collect_jsonl_files(&sessions_dir, &mut files);

        let mut parent_subagent_counts: HashMap<String, u32> = HashMap::new();
        let mut parsed_rows: Vec<NativeHistoryIndexRow> = Vec::new();

        for path in files {
            report.scanned_files += 1;
            let Ok((mtime_ns, size_bytes)) = file_fingerprint(&path) else {
                continue;
            };
            let Some(meta) = read_codex_first_meta(&path) else {
                report.corrupt_skipped += 1;
                continue;
            };
            if meta.is_subagent_or_internal {
                if let Some(parent_id) = meta.parent_thread_id.as_deref().filter(|p| !p.trim().is_empty()) {
                    *parent_subagent_counts.entry(parent_id.to_owned()).or_insert(0) += 1;
                }
                continue;
            }
            let Some(first_user_msg) = read_codex_first_user_message(&path) else {
                continue;
            };
            valid_ids.insert(meta.id.clone());
            let key = NativeSessionKey {
                host_id: self.host_id.clone(),
                agent: AgentKind::Codex,
                native_session_id: meta.id.clone(),
            };
            if let Ok(Some(prev)) = storage.get_native_history_row(&key) {
                if prev.mtime_ns == mtime_ns && prev.size_bytes == size_bytes {
                    report.skipped_unchanged += 1;
                    continue;
                }
            }
            let (detected_model, detected_effort) = extract_codex_model_and_effort(&path);
            let title = index_titles
                .get(&meta.id)
                .map(|(t, _)| t.clone())
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| truncate_title(&first_user_msg));
            let updated_at = index_titles.get(&meta.id).map(|(_, u)| u.clone()).or(meta.timestamp).unwrap_or_else(now_rfc3339);

            parsed_rows.push(NativeHistoryIndexRow {
                key,
                source_path: path.to_string_lossy().into_owned(),
                mtime_ns,
                size_bytes,
                title,
                cwd: normalize_path(&meta.cwd),
                preview: truncate_title(&first_user_msg),
                subagent_count: 0,
                updated_at,
                model: detected_model,
                reasoning_effort: detected_effort,
                native_archived: None,
            });
        }

        for mut row in parsed_rows {
            row.subagent_count = parent_subagent_counts.get(&row.key.native_session_id).copied().unwrap_or(0);
            storage.upsert_native_history_row(&row)?;
        }
        let _ = storage.prune_stale_native_agent_threads(&self.host_id, AgentKind::Codex, &valid_ids);
        Ok(())
    }
}
