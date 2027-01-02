//! Pi CLI native tree-JSONL history scanner & parser (`~/.pi/agent/sessions`).

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use akmux_protocol::*;
use serde_json::Value;

use super::{classify_generic_tool, collect_jsonl_files, default_title_for_cwd, file_fingerprint, truncate_title, NativeHistoryScanner, ScanReport};
use crate::drivers::pi::extract_pi_content_text;
use crate::storage::{normalize_path, now_rfc3339, DaemonStorage, NativeHistoryIndexRow, StorageResult};

impl NativeHistoryScanner
{
    pub(super) fn scan_pi(&self, storage: &DaemonStorage, report: &mut ScanReport) -> StorageResult<()>
    {
        let sessions_dir = self.roots.pi_home.join("sessions");
        if !sessions_dir.is_dir() {
            return Ok(());
        }
        let mut files = Vec::new();
        collect_jsonl_files(&sessions_dir, &mut files);
        let mut valid_ids = HashSet::<String>::new();

        for path in files {
            report.scanned_files += 1;
            let Ok((mtime_ns, size_bytes)) = file_fingerprint(&path) else {
                continue;
            };
            let source_path = path.to_string_lossy().into_owned();
            if let Some(id) = read_pi_session_id(&path) {
                let key = NativeSessionKey {
                    host_id: self.host_id.clone(),
                    agent: AgentKind::Pi,
                    native_session_id: id.clone(),
                };
                if let Ok(Some(prev)) = storage.get_native_history_row(&key) {
                    if prev.mtime_ns == mtime_ns && prev.size_bytes == size_bytes && prev.source_path == source_path {
                        valid_ids.insert(id);
                        report.skipped_unchanged += 1;
                        continue;
                    }
                }
            }
            let Some(meta) = read_pi_session_meta(&path) else {
                report.corrupt_skipped += 1;
                continue;
            };
            if !meta.has_user_message {
                continue;
            }
            valid_ids.insert(meta.id.clone());
            let key = NativeSessionKey {
                host_id: self.host_id.clone(),
                agent: AgentKind::Pi,
                native_session_id: meta.id.clone(),
            };
            if let Ok(Some(prev)) = storage.get_native_history_row(&key) {
                if prev.mtime_ns == mtime_ns && prev.size_bytes == size_bytes && prev.source_path == source_path {
                    report.skipped_unchanged += 1;
                    continue;
                }
            }
            let title = meta
                .session_name
                .filter(|s| !s.trim().is_empty())
                .or_else(|| meta.first_user_text.as_deref().map(truncate_title))
                .unwrap_or_else(|| default_title_for_cwd(AgentKind::Pi, &meta.cwd));
            storage.upsert_native_history_row(&NativeHistoryIndexRow {
                key,
                source_path,
                mtime_ns,
                size_bytes,
                title,
                cwd: normalize_path(&meta.cwd),
                preview: meta.first_user_text.unwrap_or_default(),
                subagent_count: 0,
                updated_at: meta.updated_at,
                model: meta.model,
                reasoning_effort: meta.thinking_level,
                native_archived: None,
            })?;
        }

        let _ = storage.prune_stale_native_agent_threads(&self.host_id, AgentKind::Pi, &valid_ids);
        Ok(())
    }
}

#[derive(Debug, Clone)]
struct PiSessionMeta
{
    id: String,
    cwd: String,
    session_name: Option<String>,
    first_user_text: Option<String>,
    has_user_message: bool,
    updated_at: String,
    model: Option<String>,
    thinking_level: Option<String>,
}

/// Reads only the leading `type == "session"` header line so `scan_pi` can skip
/// unchanged `.jsonl` sessions without parsing the full tree (`C2`).
fn read_pi_session_id(path: &Path) -> Option<String>
{
    let file = File::open(path).ok()?;
    for line in BufReader::new(file).lines().take(16).map_while(Result::ok) {
        let Ok(val) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if val.get("type").and_then(Value::as_str) == Some("session") {
            if let Some(id) = val.get("id").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                return Some(id.to_owned());
            }
        }
    }
    None
}

fn load_pi_active_branch(path: &Path) -> Option<(Option<String>, String, Vec<Value>)>
{
    let file = File::open(path).ok()?;
    let mut session_id = None;
    let mut cwd = String::new();
    let mut entries: Vec<Value> = Vec::new();
    let mut by_id: HashMap<String, usize> = HashMap::new();
    let mut last_tree_idx: Option<usize> = None;

    for line in BufReader::new(file).lines().map_while(Result::ok) {
        let Ok(val) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if val.get("type").and_then(Value::as_str) == Some("session") {
            session_id = val.get("id").and_then(Value::as_str).map(ToOwned::to_owned);
            cwd = val.get("cwd").and_then(Value::as_str).unwrap_or("").to_owned();
            continue;
        }
        let idx = entries.len();
        if let Some(eid) = val.get("id").and_then(Value::as_str) {
            by_id.insert(eid.to_owned(), idx);
            last_tree_idx = Some(idx);
        }
        entries.push(val);
    }

    let ordered: Vec<Value> = if let Some(mut cur) = last_tree_idx {
        let mut chain = Vec::new();
        let mut seen = HashSet::new();
        while seen.insert(cur) {
            chain.push(entries[cur].clone());
            let parent = entries[cur].get("parentId").and_then(Value::as_str);
            if let Some(next) = parent.and_then(|pid| by_id.get(pid).copied()) {
                cur = next;
            } else {
                break;
            }
        }
        chain.reverse();
        chain
    } else {
        entries
    };
    Some((session_id, cwd, ordered))
}

fn read_pi_session_meta(path: &Path) -> Option<PiSessionMeta>
{
    let (id, cwd, ordered) = load_pi_active_branch(path)?;
    let mut updated_at = String::new();
    let mut session_name = None;
    let mut first_user_text = None;
    let mut has_user_message = false;
    let mut model: Option<String> = None;
    let mut thinking_level: Option<String> = None;

    for val in &ordered {
        if let Some(ts) = val.get("timestamp").and_then(Value::as_str) {
            updated_at = ts.to_owned();
        }
        match val.get("type").and_then(Value::as_str).unwrap_or("") {
            "session_info" => {
                if let Some(name) = val.get("name").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                    session_name = Some(name.to_owned());
                }
            }
            "model_change" => {
                let provider = val.get("provider").and_then(Value::as_str).map(str::trim).unwrap_or("");
                let mid = val.get("modelId").and_then(Value::as_str).map(str::trim).unwrap_or("");
                if !mid.is_empty() {
                    model = Some(if provider.is_empty() || mid.contains('/') {
                        mid.to_owned()
                    } else {
                        format!("{provider}/{mid}")
                    });
                }
            }
            "thinking_level_change" => {
                if let Some(lv) = val.get("thinkingLevel").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                    thinking_level = Some(lv.to_ascii_lowercase());
                }
            }
            "message" => {
                let role = val.pointer("/message/role").and_then(Value::as_str).unwrap_or("");
                if role == "user" {
                    let raw = extract_pi_content_text(&val["message"]["content"]);
                    if let Some(clean) = sanitize_user_message(&raw) {
                        has_user_message = true;
                        if first_user_text.is_none() {
                            first_user_text = Some(clean);
                        }
                    }
                } else if role == "assistant" {
                    let provider = val.pointer("/message/provider").and_then(Value::as_str).map(str::trim).unwrap_or("");
                    let mid = val.pointer("/message/model").and_then(Value::as_str).map(str::trim).unwrap_or("");
                    if !mid.is_empty() {
                        model = Some(if provider.is_empty() || mid.contains('/') {
                            mid.to_owned()
                        } else {
                            format!("{provider}/{mid}")
                        });
                    }
                    if let Some(lv) = val.pointer("/message/thinkingLevel").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                        thinking_level = Some(lv.to_ascii_lowercase());
                    }
                }
            }
            _ => {}
        }
    }

    Some(PiSessionMeta {
        id: id?,
        cwd,
        session_name,
        first_user_text,
        has_user_message,
        updated_at: if updated_at.is_empty() { now_rfc3339() } else { updated_at },
        model,
        thinking_level,
    })
}

/// Extracts the latest active-branch `(provider/modelId, thinkingLevel)` from a Pi `.jsonl` session (`#8`).
pub fn extract_pi_model_and_thinking(path: &Path) -> (Option<String>, Option<String>)
{
    match read_pi_session_meta(path) {
        Some(meta) => (meta.model, meta.thinking_level),
        None => (None, None),
    }
}

/// Single-pass Pi session parser returning a `NativeSessionBundle` (`#11`).
pub fn parse_pi_session_bundle(path: &Path) -> Option<super::NativeSessionBundle>
{
    let (_, _, ordered) = load_pi_active_branch(path)?;

    let mut turns = Vec::new();
    let mut current_items: Vec<CanonicalTimelineItem> = Vec::new();
    let mut current_start = String::new();
    let mut model: Option<String> = None;
    let mut thinking_level: Option<String> = None;
    let mut latest_usage: Option<ThreadContextUsage> = None;

    for entry in &ordered {
        let etype = entry.get("type").and_then(Value::as_str).unwrap_or("");
        let eid = entry.get("id").and_then(Value::as_str).unwrap_or("e");
        let ts = entry.get("timestamp").and_then(Value::as_str).unwrap_or("");

        match etype {
            "model_change" => {
                let provider = entry.get("provider").and_then(Value::as_str).map(str::trim).unwrap_or("");
                let mid = entry.get("modelId").and_then(Value::as_str).map(str::trim).unwrap_or("");
                if !mid.is_empty() {
                    model = Some(if provider.is_empty() || mid.contains('/') {
                        mid.to_owned()
                    } else {
                        format!("{provider}/{mid}")
                    });
                }
                continue;
            }
            "thinking_level_change" => {
                if let Some(lv) = entry.get("thinkingLevel").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                    thinking_level = Some(lv.to_ascii_lowercase());
                }
                continue;
            }
            "compaction" => {
                let after_est = entry
                    .get("estimatedTokensAfter")
                    .and_then(Value::as_u64)
                    .unwrap_or_else(|| entry.get("summary").and_then(Value::as_str).map(|s| (s.chars().count() / 3) as u64).unwrap_or(0));
                latest_usage = Some(ThreadContextUsage {
                    used_tokens: after_est,
                    context_window: latest_usage.as_ref().and_then(|u| u.context_window),
                    input_tokens: Some(after_est),
                    output_tokens: None,
                    cached_tokens: None,
                    estimated: true,
                });
                let already_marked_compact = current_items.last().is_some_and(|it| match it {
                    CanonicalTimelineItem::ContextCompaction { .. } => true,
                    CanonicalTimelineItem::UserMessage { text, .. } => classify_ephemeral_control_command(text) == Some(EphemeralCommandKind::Compact),
                    _ => false,
                });
                if !already_marked_compact {
                    if !current_items.is_empty() {
                        turns.push(Turn {
                            id: format!("pi-turn-{}", turns.len() + 1),
                            parent_turn_id: None,
                            branch_info: None,
                            status: TurnStatus::Completed,
                            started_at: current_start.clone(),
                            completed_at: None,
                            items: std::mem::take(&mut current_items),
                            error: None,
                        });
                    }
                    current_start = ts.to_owned();
                    let tokens_before = entry.get("tokensBefore").and_then(Value::as_u64);
                    current_items.push(CanonicalTimelineItem::ContextCompaction {
                        id: format!("pi-compact-{eid}"),
                        status: ToolCallStatus::Completed,
                        tokens_before,
                        tokens_after: (after_est > 0).then_some(after_est),
                        error: None,
                    });
                }
                continue;
            }
            "custom_message" if entry.get("display").and_then(Value::as_bool) == Some(true) => {
                let text = extract_pi_content_text(&entry["content"]);
                if !text.trim().is_empty() {
                    current_items.push(CanonicalTimelineItem::SystemNotice {
                        id: format!("pi-cm-{eid}"),
                        level: NoticeLevel::Info,
                        message: text,
                        code: None,
                    });
                }
                continue;
            }
            "message" => {}
            _ => continue,
        }
        let msg = &entry["message"];
        let role = msg.get("role").and_then(Value::as_str).unwrap_or("");

        match role {
            "user" => {
                let raw = extract_pi_content_text(&msg["content"]);
                let Some(text) = sanitize_user_message(&raw) else {
                    continue;
                };
                if !current_items.is_empty() {
                    turns.push(Turn {
                        id: format!("pi-turn-{}", turns.len() + 1),
                        parent_turn_id: None,
                        branch_info: None,
                        status: TurnStatus::Completed,
                        started_at: current_start.clone(),
                        completed_at: None,
                        items: std::mem::take(&mut current_items),
                        error: None,
                    });
                }
                current_start = ts.to_owned();
                current_items.push(CanonicalTimelineItem::UserMessage {
                    id: format!("pi-u-{eid}"),
                    text,
                    attachments: vec![],
                    browser_annotations: vec![],
                });
            }
            "toolResult" => {
                let call_id = msg.get("toolCallId").and_then(Value::as_str).unwrap_or("");
                let out_text = extract_pi_content_text(&msg["content"]);
                let is_err = msg.get("isError").and_then(Value::as_bool).unwrap_or(false);
                if !call_id.is_empty() {
                    if let Some(CanonicalTimelineItem::ToolCall { output, status, .. }) = current_items
                        .iter_mut()
                        .rev()
                        .find(|i| matches!(i, CanonicalTimelineItem::ToolCall { id, .. } if id == call_id))
                    {
                        *output = out_text;
                        if is_err {
                            *status = ToolCallStatus::Failed;
                        }
                    }
                }
            }
            "assistant" => {
                if let Some(u) = msg.get("usage").filter(|v| v.is_object()) {
                    let inp = u.get("input").and_then(Value::as_u64).unwrap_or(0);
                    let cache_r = u.get("cacheRead").and_then(Value::as_u64).unwrap_or(0);
                    let cache_w = u.get("cacheWrite").and_then(Value::as_u64).unwrap_or(0);
                    let out = u.get("output").and_then(Value::as_u64);
                    let total = u
                        .get("totalTokens")
                        .and_then(Value::as_u64)
                        .unwrap_or_else(|| inp.saturating_add(cache_r).saturating_add(cache_w));
                    if total > 0 {
                        latest_usage = Some(ThreadContextUsage {
                            used_tokens: total,
                            context_window: latest_usage.as_ref().and_then(|prev| prev.context_window),
                            input_tokens: Some(inp.saturating_add(cache_r).saturating_add(cache_w)),
                            output_tokens: out,
                            cached_tokens: (cache_r > 0).then_some(cache_r),
                            estimated: false,
                        });
                    }
                }
                let provider = msg.get("provider").and_then(Value::as_str).map(str::trim).unwrap_or("");
                let mid = msg.get("model").and_then(Value::as_str).map(str::trim).unwrap_or("");
                if !mid.is_empty() {
                    model = Some(if provider.is_empty() || mid.contains('/') {
                        mid.to_owned()
                    } else {
                        format!("{provider}/{mid}")
                    });
                }
                if let Some(lv) = msg.get("thinkingLevel").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                    thinking_level = Some(lv.to_ascii_lowercase());
                }
                if let Some(arr) = msg.get("content").and_then(Value::as_array) {
                    for (i, blk) in arr.iter().enumerate() {
                        match blk.get("type").and_then(Value::as_str).unwrap_or("") {
                            "thinking" => {
                                if let Some(t) = blk.get("thinking").or_else(|| blk.get("text")).and_then(Value::as_str) {
                                    if !t.trim().is_empty() {
                                        current_items.push(CanonicalTimelineItem::Reasoning {
                                            id: format!("pi-r-{eid}-{i}"),
                                            summary: String::new(),
                                            content_markdown: t.to_owned(),
                                            collapsed_by_default: true,
                                        });
                                    }
                                }
                            }
                            "text" => {
                                if let Some(t) = blk.get("text").and_then(Value::as_str) {
                                    if !t.trim().is_empty() {
                                        current_items.push(CanonicalTimelineItem::AssistantMarkdown {
                                            id: format!("pi-a-{eid}-{i}"),
                                            markdown: t.to_owned(),
                                        });
                                    }
                                }
                            }
                            "toolCall" => {
                                let name = blk.get("name").and_then(Value::as_str).unwrap_or("tool").to_owned();
                                let args = blk.get("arguments").cloned().unwrap_or(Value::Null);
                                let (tool_kind, title) = classify_generic_tool(&name, &args);
                                current_items.push(CanonicalTimelineItem::ToolCall {
                                    id: blk.get("id").and_then(Value::as_str).unwrap_or(&format!("pi-tc-{eid}-{i}")).to_owned(),
                                    tool_name: name,
                                    tool_kind,
                                    title,
                                    args,
                                    output: String::new(),
                                    status: ToolCallStatus::Completed,
                                    duration_ms: None,
                                });
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }

    if !current_items.is_empty() {
        turns.push(Turn {
            id: format!("pi-turn-{}", turns.len() + 1),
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
        model,
        reasoning_effort: thinking_level,
    })
}

pub fn parse_pi_session_turns(path: &Path) -> Option<Vec<Turn>>
{
    parse_pi_session_bundle(path).map(|b| b.turns)
}
