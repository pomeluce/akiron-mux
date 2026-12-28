use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use akmux_protocol::sanitize_user_message;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::Value;

use super::rollout::extract_codex_content_text;
use crate::storage::now_rfc3339;

pub(super) fn table_columns(conn: &Connection, table: &str) -> HashSet<String>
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

pub(super) fn is_codex_subagent_source_str(source: &str) -> bool
{
    let t = source.trim();
    t.starts_with('{') || t.eq_ignore_ascii_case("subagent") || t.eq_ignore_ascii_case("memory_consolidation") || t.eq_ignore_ascii_case("exec") || t.eq_ignore_ascii_case("review")
}

pub(super) fn codex_rollout_has_user_message(path: &Path) -> bool
{
    read_codex_first_user_message(path).is_some()
}

pub(super) fn read_codex_first_user_message(path: &Path) -> Option<String>
{
    let file = File::open(path).ok()?;
    for line in BufReader::new(file).lines().map_while(Result::ok).take(120) {
        let Ok(val) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let rtype = val["type"].as_str().unwrap_or("");
        if rtype == "event_msg" && val["payload"]["type"].as_str() == Some("user_message") {
            let raw = val["payload"]["message"].as_str().or_else(|| val["payload"]["text"].as_str()).unwrap_or("");
            if let Some(clean) = sanitize_user_message(raw) {
                return Some(clean);
            }
        } else if rtype == "response_item" && val["payload"]["type"].as_str() == Some("message") && val["payload"]["role"].as_str() == Some("user") {
            let raw = extract_codex_content_text(&val["payload"]["content"]);
            if let Some(clean) = sanitize_user_message(&raw) {
                return Some(clean);
            }
        }
    }
    None
}

pub(super) fn extract_codex_parent_from_source_str(source: &str) -> Option<String>
{
    let val: Value = serde_json::from_str(source).ok()?;
    val.pointer("/subagent/thread_spawn/parent_thread_id")
        .or_else(|| val.pointer("/subagent/parent_thread_id"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}

pub(super) fn epoch_secs_to_rfc3339(secs: i64) -> String
{
    if secs <= 0 {
        return now_rfc3339();
    }
    chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0)
        .map(|dt| dt.to_rfc3339())
        .unwrap_or_else(now_rfc3339)
}

#[derive(Deserialize)]
struct CodexSessionIndexLine
{
    id: String,
    #[serde(default)]
    thread_name: String,
    #[serde(default)]
    updated_at: String,
}

pub(super) fn read_codex_session_index(path: &Path) -> HashMap<String, (String, String)>
{
    let mut out = HashMap::new();
    let Ok(file) = File::open(path) else {
        return out;
    };
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        if let Ok(entry) = serde_json::from_str::<CodexSessionIndexLine>(&line) {
            out.insert(entry.id, (entry.thread_name, entry.updated_at));
        }
    }
    out
}

#[derive(Debug, Clone)]
pub(super) struct CodexMetaParsed
{
    pub id: String,
    pub parent_thread_id: Option<String>,
    pub is_subagent_or_internal: bool,
    pub cwd: String,
    pub timestamp: Option<String>,
}

/// Streams lines using `BufRead::read_line` (handling `session_meta` lines > 4 KiB
/// discovered in Phase 0) and ignores corrupt JSON lines gracefully.
pub(super) fn read_codex_first_meta(path: &Path) -> Option<CodexMetaParsed>
{
    let file = File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    let mut line = String::new();
    for _ in 0..8 {
        line.clear();
        let n = reader.read_line(&mut line).ok()?;
        if n == 0 {
            break;
        }
        let Ok(val) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if val["type"].as_str() == Some("session_meta") {
            let p = &val["payload"];
            let id = p["id"].as_str().or_else(|| p["session_id"].as_str())?.to_owned();
            let parent_thread_id = p["parent_thread_id"]
                .as_str()
                .map(ToOwned::to_owned)
                .or_else(|| p["source"]["subagent"]["thread_spawn"]["parent_thread_id"].as_str().map(ToOwned::to_owned));
            let source_is_internal = match &p["source"] {
                Value::Object(_) => true,
                Value::String(s) => is_codex_subagent_source_str(s),
                _ => false,
            };
            let is_subagent_or_internal = parent_thread_id.as_deref().is_some_and(|s| !s.trim().is_empty()) || source_is_internal;
            let cwd = p["cwd"].as_str().unwrap_or("").to_owned();
            let timestamp = p["timestamp"].as_str().or_else(|| val["timestamp"].as_str()).map(ToOwned::to_owned);
            return Some(CodexMetaParsed {
                id,
                parent_thread_id,
                is_subagent_or_internal,
                cwd,
                timestamp,
            });
        }
    }
    None
}
