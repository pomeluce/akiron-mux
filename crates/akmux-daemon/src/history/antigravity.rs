//! Antigravity CLI native history scanner (`conversation_summaries.db` + `brain/*/transcript.jsonl`).

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::time::Duration;

use akmux_protocol::*;
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;
use serde_json::Value;

use super::rename::read_agy_annotation_title;
use super::{classify_generic_tool, default_title_for_cwd, file_fingerprint, file_mtime_rfc3339, normalize_timestamp_rfc3339, truncate_title, NativeHistoryScanner, ScanReport};
use crate::storage::{normalize_path, now_rfc3339, DaemonStorage, NativeHistoryIndexRow, StorageResult};

impl NativeHistoryScanner
{
    pub(super) fn scan_antigravity(&self, storage: &DaemonStorage, report: &mut ScanReport) -> StorageResult<()>
    {
        let db_path = self.roots.agy_home.join("conversation_summaries.db");
        let brain_dir = self.roots.agy_home.join("brain");

        // `seen_ids` MUST track EVERY conversation ID present in `conversation_summaries.db`
        // (including non-top-level / subagent / zero-step empty rows!) AND `conversation_parents`
        // so the fallback `brain/` directory scan NEVER resurrects filtered sessions.
        let mut seen_ids = HashSet::<String>::new();
        let mut valid_top_ids = HashSet::<String>::new();
        let mut db_scan_ok = !db_path.is_file();

        if db_path.is_file() {
            if let Ok(conn) = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX) {
                let _ = conn.busy_timeout(Duration::from_millis(500));
                let _ = conn.execute_batch("PRAGMA query_only = ON;");
                let mut child_ids_from_parents = HashSet::<String>::new();
                if let Ok(mut p_stmt) = conn.prepare("SELECT conversation_id FROM conversation_parents") {
                    if let Ok(iter) = p_stmt.query_map([], |r| r.get::<_, String>(0)) {
                        for cid in iter.flatten() {
                            seen_ids.insert(cid.clone());
                            child_ids_from_parents.insert(cid);
                        }
                    }
                }

                let cols = table_columns(&conn, "conversation_summaries");
                let has_step_count = cols.contains("step_count");
                let step_count_expr = if has_step_count { "step_count" } else { "-1" };
                let sql = format!(
                    "SELECT conversation_id, title, preview, last_modified_time, workspace_uris,
                            parent_conversation_id, non_top_level, spawner_conversation_id, nesting_depth, {step_count_expr}
                     FROM conversation_summaries"
                );

                if let Ok(mut stmt) = conn.prepare(&sql) {
                    let mut child_counts: HashMap<String, u32> = HashMap::new();
                    let mut top_rows = Vec::new();
                    if let Ok(iter) = stmt.query_map([], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1).unwrap_or_default(),
                            row.get::<_, String>(2).unwrap_or_default(),
                            row.get::<_, String>(3).unwrap_or_default(),
                            row.get::<_, String>(4).unwrap_or_default(),
                            row.get::<_, String>(5).unwrap_or_default(),
                            row.get::<_, i64>(6).unwrap_or(0),
                            row.get::<_, String>(7).unwrap_or_default(),
                            row.get::<_, i64>(8).unwrap_or(0),
                            row.get::<_, i64>(9).unwrap_or(-1),
                        ))
                    }) {
                        db_scan_ok = true;
                        for res in iter {
                            let Ok(item) = res else {
                                db_scan_ok = false;
                                continue;
                            };
                            let (id, title, preview, updated, ws_uris, parent_id, non_top, spawner_id, depth, step_count) = item;
                            // CRITICAL: record ALL IDs from DB before skipping non-top-level or empty rows.
                            seen_ids.insert(id.clone());
                            let is_child = non_top != 0 || depth > 0 || !parent_id.trim().is_empty() || !spawner_id.trim().is_empty() || child_ids_from_parents.contains(&id);
                            if is_child {
                                let p = if !parent_id.trim().is_empty() { parent_id } else { spawner_id };
                                if !p.is_empty() {
                                    *child_counts.entry(p).or_insert(0) += 1;
                                }
                                continue;
                            }
                            // Filter out empty / zero-step ghost sessions (`step_count == 0`, no title, no preview)
                            // that otherwise turn into useless `Antigravity — <project>` placeholders.
                            if has_step_count && step_count == 0 {
                                continue;
                            }
                            let transcript_path = brain_dir.join(&id).join(".system_generated").join("logs").join("transcript.jsonl");
                            let cleaned_preview = sanitize_user_message(&preview).unwrap_or_default();
                            if title.trim().is_empty() && cleaned_preview.is_empty() && !transcript_path.is_file() {
                                continue;
                            }
                            top_rows.push((id, title, cleaned_preview, updated, ws_uris, transcript_path));
                        }
                    }

                    for (id, title, cleaned_preview, updated, ws_uris, transcript_path) in top_rows {
                        report.scanned_files += 1;
                        valid_top_ids.insert(id.clone());
                        let (mtime_ns, size_bytes) = file_fingerprint(&transcript_path).unwrap_or((0, 0));
                        let key = NativeSessionKey {
                            host_id: self.host_id.clone(),
                            agent: AgentKind::Antigravity,
                            native_session_id: id.clone(),
                        };
                        let cwd = extract_first_workspace_path(&ws_uris);
                        // Authoritative title precedence: `annotations/<id>.pbtxt` > `conversation_summaries.title` > preview.
                        let ann_title = read_agy_annotation_title(&self.roots.agy_home, &id);
                        let resolved_title = ann_title
                            .or_else(|| (!title.trim().is_empty()).then_some(title))
                            .or_else(|| (!cleaned_preview.is_empty()).then(|| truncate_title(&cleaned_preview)))
                            .unwrap_or_else(|| default_title_for_cwd(AgentKind::Antigravity, &cwd));
                        let db_updated = if updated.trim().is_empty() {
                            String::new()
                        } else {
                            normalize_timestamp_rfc3339(&updated)
                        };
                        let file_updated = file_mtime_rfc3339(&transcript_path).unwrap_or_default();
                        let resolved_updated = match (db_updated.is_empty(), file_updated.is_empty()) {
                            (false, false) => {
                                if file_updated > db_updated {
                                    file_updated
                                } else {
                                    db_updated
                                }
                            }
                            (false, true) => db_updated,
                            (true, false) => file_updated,
                            (true, true) => now_rfc3339(),
                        };
                        if let Ok(Some(prev)) = storage.get_native_history_row(&key) {
                            if mtime_ns != 0 && prev.mtime_ns == mtime_ns && prev.size_bytes == size_bytes && prev.title == resolved_title && prev.updated_at == resolved_updated {
                                report.skipped_unchanged += 1;
                                continue;
                            }
                        }
                        let row = NativeHistoryIndexRow {
                            key,
                            source_path: transcript_path.to_string_lossy().into_owned(),
                            mtime_ns,
                            size_bytes,
                            title: resolved_title,
                            cwd: normalize_path(&cwd),
                            preview: cleaned_preview,
                            subagent_count: child_counts.get(&id).copied().unwrap_or(0),
                            updated_at: resolved_updated,
                            model: None,
                            reasoning_effort: None,
                            native_archived: None,
                        };
                        storage.upsert_native_history_row(&row)?;
                    }
                }
            }
        }

        // Fallback: scan `brain/<uuid>/.system_generated/logs/transcript.jsonl` ONLY when:
        // - `conversation_summaries.db` is absent/unreadable, OR
        // - a matching `conversations/<uuid>.db` / `.pb` live conversation file still exists.
        // Never resurrect orphaned `brain/<uuid>` directories left behind by `agy conversations clean`
        // (which removes the DB row & `conversations/<uuid>.db` while leaving `brain/<uuid>` on disk).
        let conversations_dir = self.roots.agy_home.join("conversations");
        let db_authoritative = db_path.is_file() && db_scan_ok;
        if let Ok(entries) = fs::read_dir(&brain_dir) {
            for entry in entries.flatten() {
                let id = entry.file_name().to_string_lossy().into_owned();
                if seen_ids.contains(&id) || !entry.path().is_dir() {
                    continue;
                }
                if db_authoritative {
                    let has_conv_file = conversations_dir.join(format!("{id}.db")).is_file() || conversations_dir.join(format!("{id}.pb")).is_file();
                    if !has_conv_file {
                        continue;
                    }
                }
                let transcript = entry.path().join(".system_generated").join("logs").join("transcript.jsonl");
                if !transcript.is_file() {
                    continue;
                }
                if !agy_transcript_has_explicit_user_input(&transcript) {
                    continue;
                }
                report.scanned_files += 1;
                valid_top_ids.insert(id.clone());
                let Ok((mtime_ns, size_bytes)) = file_fingerprint(&transcript) else {
                    continue;
                };
                let key = NativeSessionKey {
                    host_id: self.host_id.clone(),
                    agent: AgentKind::Antigravity,
                    native_session_id: id.clone(),
                };
                let ann_title = read_agy_annotation_title(&self.roots.agy_home, &id);
                let resolved_updated = file_mtime_rfc3339(&transcript).unwrap_or_else(now_rfc3339);
                if let Ok(Some(prev)) = storage.get_native_history_row(&key) {
                    if prev.mtime_ns == mtime_ns && prev.size_bytes == size_bytes && ann_title.as_deref().is_none_or(|t| t == prev.title) {
                        report.skipped_unchanged += 1;
                        continue;
                    }
                }
                let turns = parse_agy_transcript_turns(&transcript).unwrap_or_default();
                let title = ann_title
                    .or_else(|| {
                        turns.first().and_then(|t| t.items.first()).and_then(|item| match item {
                            CanonicalTimelineItem::UserMessage { text, .. } => Some(truncate_title(text)),
                            _ => None,
                        })
                    })
                    .unwrap_or_else(|| format!("Antigravity {}", id.chars().take(8).collect::<String>()));
                storage.upsert_native_history_row(&NativeHistoryIndexRow {
                    key,
                    source_path: transcript.to_string_lossy().into_owned(),
                    mtime_ns,
                    size_bytes,
                    title,
                    cwd: String::new(),
                    preview: String::new(),
                    subagent_count: 0,
                    updated_at: resolved_updated,
                    model: None,
                    reasoning_effort: None,
                    native_archived: None,
                })?;
            }
        }

        if db_scan_ok {
            let _ = storage.prune_stale_native_agent_threads(&self.host_id, AgentKind::Antigravity, &valid_top_ids);
        }
        Ok(())
    }
}

fn table_columns(conn: &Connection, table: &str) -> HashSet<String>
{
    let mut cols = HashSet::new();
    let sql = format!("PRAGMA table_info({table})");
    if let Ok(mut stmt) = conn.prepare(&sql) {
        if let Ok(iter) = stmt.query_map([], |r| r.get::<_, String>(1)) {
            for col in iter.flatten() {
                cols.insert(col);
            }
        }
    }
    cols
}

#[derive(Deserialize)]
struct AgyTranscriptRow
{
    step_index: u64,
    #[serde(default)]
    source: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    thinking: Option<String>,
    #[serde(default)]
    tool_calls: Vec<Value>,
    #[serde(default)]
    input_tokens: Option<u64>,
    #[serde(default)]
    cache_read_tokens: Option<u64>,
    #[serde(default)]
    output_tokens: Option<u64>,
}

fn agy_transcript_has_explicit_user_input(path: &Path) -> bool
{
    let Ok(file) = File::open(path) else {
        return false;
    };
    for line in BufReader::new(file).lines().map_while(Result::ok).take(25) {
        if let Ok(row) = serde_json::from_str::<AgyTranscriptRow>(&line) {
            if row.kind == "USER_INPUT" && row.source == "USER_EXPLICIT" && row.content.as_deref().and_then(sanitize_user_message).is_some() {
                return true;
            }
        }
    }
    false
}

/// Single-pass Antigravity transcript parser returning turns + exact post-compaction context usage (`#3`).
pub fn parse_agy_transcript_bundle(path: &Path) -> Option<super::NativeSessionBundle>
{
    let file = File::open(path).ok()?;
    let mut turns = Vec::new();
    let mut current_items: Vec<CanonicalTimelineItem> = Vec::new();
    let mut current_start = String::new();
    let mut latest_usage: Option<ThreadContextUsage> = None;

    for line in BufReader::with_capacity(128 * 1024, file).lines().map_while(Result::ok) {
        // Fast pre-filter skips ~75% of GENERIC/SYSTEM lines without allocating JSON ASTs (`#7`).
        if !line.contains("\"USER_INPUT\"") && !line.contains("\"PLANNER_RESPONSE\"") && !line.contains("\"CHECKPOINT\"") {
            continue;
        }
        let Ok(row) = serde_json::from_str::<AgyTranscriptRow>(&line) else {
            continue;
        };
        match row.kind.as_str() {
            "CHECKPOINT" => {
                let is_compaction = row
                    .content
                    .as_deref()
                    .is_some_and(|c| c.contains("compaction") || c.contains("Compaction") || c.contains("CONTEXT_SUMMARY"));
                let already_marked_compact = current_items.last().is_some_and(|it| match it {
                    CanonicalTimelineItem::ContextCompaction { .. } => true,
                    CanonicalTimelineItem::UserMessage { text, .. } => classify_ephemeral_control_command(text) == Some(EphemeralCommandKind::Compact),
                    _ => false,
                });
                if is_compaction {
                    // Reset context usage to the freshly compacted summary size rather than keeping
                    // the pre-compaction `cache_read_tokens` (`#3`).
                    let summary_toks = row
                        .output_tokens
                        .filter(|&v| v > 0)
                        .unwrap_or_else(|| (row.content.as_deref().map(|c| c.chars().count()).unwrap_or(0) / 3) as u64);
                    latest_usage = Some(ThreadContextUsage {
                        used_tokens: summary_toks,
                        context_window: None,
                        input_tokens: Some(summary_toks),
                        output_tokens: None,
                        cached_tokens: None,
                        estimated: true,
                    });
                }
                if is_compaction && !already_marked_compact {
                    if !current_items.is_empty() {
                        turns.push(Turn {
                            id: format!("agy-turn-{}", turns.len() + 1),
                            parent_turn_id: None,
                            branch_info: None,
                            status: TurnStatus::Completed,
                            started_at: current_start.clone(),
                            completed_at: None,
                            items: std::mem::take(&mut current_items),
                            error: None,
                        });
                    }
                    current_start = row.created_at;
                    current_items.push(CanonicalTimelineItem::ContextCompaction {
                        id: format!("compact-{}", row.step_index),
                        status: ToolCallStatus::Completed,
                        tokens_before: row.input_tokens.unwrap_or(0).checked_add(row.cache_read_tokens.unwrap_or(0)).filter(|&v| v > 0),
                        tokens_after: latest_usage.as_ref().map(|u| u.used_tokens).filter(|&v| v > 0),
                        error: None,
                    });
                } else if is_compaction {
                    if let Some(last) = current_items.last_mut() {
                        if matches!(last, CanonicalTimelineItem::UserMessage { .. }) {
                            *last = CanonicalTimelineItem::ContextCompaction {
                                id: format!("compact-{}", row.step_index),
                                status: ToolCallStatus::Completed,
                                tokens_before: None,
                                tokens_after: latest_usage.as_ref().map(|u| u.used_tokens).filter(|&v| v > 0),
                                error: None,
                            };
                        }
                    }
                }
            }
            "USER_INPUT" => {
                if !row.source.is_empty() && !row.source.starts_with("USER") && !row.source.eq_ignore_ascii_case("ACP") {
                    continue;
                }
                let Some(text) = row.content.as_deref().and_then(sanitize_user_message) else {
                    continue;
                };
                if !current_items.is_empty() {
                    turns.push(Turn {
                        id: format!("agy-turn-{}", turns.len() + 1),
                        parent_turn_id: None,
                        branch_info: None,
                        status: TurnStatus::Completed,
                        started_at: current_start.clone(),
                        completed_at: None,
                        items: std::mem::take(&mut current_items),
                        error: None,
                    });
                }
                current_start = row.created_at;
                current_items.push(CanonicalTimelineItem::UserMessage {
                    id: format!("step-{}", row.step_index),
                    text,
                    attachments: vec![],
                    browser_annotations: vec![],
                });
            }
            "PLANNER_RESPONSE" => {
                let prompt_used = row.input_tokens.unwrap_or(0).saturating_add(row.cache_read_tokens.unwrap_or(0));
                if prompt_used > 0 {
                    latest_usage = Some(ThreadContextUsage {
                        used_tokens: prompt_used,
                        context_window: None,
                        input_tokens: Some(prompt_used),
                        output_tokens: row.output_tokens,
                        cached_tokens: row.cache_read_tokens.filter(|&c| c > 0),
                        estimated: false,
                    });
                }
                if let Some(thinking) = row.thinking.filter(|s| !s.trim().is_empty()) {
                    current_items.push(CanonicalTimelineItem::Reasoning {
                        id: format!("think-{}", row.step_index),
                        summary: String::new(),
                        content_markdown: thinking,
                        collapsed_by_default: true,
                    });
                }
                for (i, tc) in row.tool_calls.iter().enumerate() {
                    let name = tc["name"].as_str().unwrap_or("tool").to_owned();
                    let raw_args = &tc["args"];
                    let (tool_kind, title) = classify_generic_tool(&name, raw_args);
                    let args = compact_history_tool_args(raw_args);
                    current_items.push(CanonicalTimelineItem::ToolCall {
                        id: format!("tc-{}-{i}", row.step_index),
                        tool_name: name,
                        tool_kind,
                        title,
                        args,
                        output: String::new(),
                        status: ToolCallStatus::Completed,
                        duration_ms: None,
                    });
                }
                if let Some(content) = row.content.filter(|s| !s.trim().is_empty()) {
                    current_items.push(CanonicalTimelineItem::AssistantMarkdown {
                        id: format!("resp-{}", row.step_index),
                        markdown: content,
                    });
                }
            }
            _ => {}
        }
    }

    if !current_items.is_empty() {
        turns.push(Turn {
            id: format!("agy-turn-{}", turns.len() + 1),
            parent_turn_id: None,
            branch_info: None,
            status: TurnStatus::Completed,
            started_at: if current_start.is_empty() { now_rfc3339() } else { current_start },
            completed_at: None,
            items: current_items,
            error: None,
        });
    }
    Some(super::NativeSessionBundle {
        turns,
        context_usage: latest_usage,
        model: None,
        reasoning_effort: None,
    })
}

pub fn parse_agy_transcript_turns(path: &Path) -> Option<Vec<Turn>>
{
    parse_agy_transcript_bundle(path).map(|b| b.turns)
}

fn compact_history_tool_args(args: &Value) -> Value
{
    let s = args.to_string();
    if s.len() <= 2048 {
        return args.clone();
    }
    let truncated: String = s.chars().take(1800).collect();
    Value::String(format!("{truncated}\n… [truncated]"))
}

fn extract_first_workspace_path(raw: &str) -> String
{
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let candidate = if trimmed.starts_with('[') {
        serde_json::from_str::<Vec<String>>(trimmed).ok().and_then(|v| v.into_iter().next()).unwrap_or_default()
    } else {
        trimmed.split([',', '\n', ';']).next().unwrap_or("").trim().to_owned()
    };
    if let Ok(parsed) = url::Url::parse(&candidate) {
        if parsed.scheme() == "file" {
            if let Ok(fp) = parsed.to_file_path() {
                return fp.to_string_lossy().into_owned();
            }
        }
    }
    candidate.strip_prefix("file://").unwrap_or(&candidate).replace("%20", " ")
}
