//! Native CLI session title persistence for Codex, Antigravity, and Pi (`#5`).
//!
//! Synchronizes sidebar / `/rename` renames down to each Agent CLI's native session store
//! without burning an LLM turn, while keeping all file/DB mutations strictly confined and atomic.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use akmux_protocol::*;
use rusqlite::{params, Connection, OpenFlags};
use serde_json::{json, Value};

use super::{collect_jsonl_files, NativeHistoryRoots};
use crate::storage::now_rfc3339;

/// Persists a user-authored session title into the Agent's native session metadata store:
/// - **Codex**: appends to `<CODEX_HOME>/session_index.jsonl` and updates `state_5.sqlite` (`threads.title` / `name`)
/// - **Pi**: appends a chained `session_info` record to the confined `<PI_HOME>/sessions/*.jsonl` file
/// - **Antigravity**: best-effort updates `<AGY_HOME>/conversation_summaries.db` `title` column
pub fn rename_native_session(agent: AgentKind, native_session_id: &str, new_title: &str, source_path: Option<&str>, roots: &NativeHistoryRoots) -> Result<(), RpcError>
{
    let sid = native_session_id.trim();
    let title = new_title.trim();
    if sid.is_empty() || sid.len() > 128 || sid.starts_with('-') || sid.contains("..") || !sid.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, "invalid native session id"));
    }
    if title.is_empty() {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, "session title cannot be empty"));
    }

    match agent {
        AgentKind::Codex => rename_codex_native_session(sid, title, &roots.codex_home),
        AgentKind::Pi => rename_pi_native_session(sid, title, source_path, &roots.pi_home),
        AgentKind::Antigravity => rename_agy_native_session(sid, title, &roots.agy_home),
    }
}

fn rename_codex_native_session(session_id: &str, title: &str, codex_home: &Path) -> Result<(), RpcError>
{
    if !codex_home.is_dir() {
        return Ok(());
    }
    // 1. Append to Codex's authoritative `session_index.jsonl` (identical format written by Codex `/rename` & `thread/name/set`).
    let index_path = codex_home.join("session_index.jsonl");
    let line = json!({
        "id": session_id,
        "thread_name": title,
        "updated_at": now_rfc3339(),
    });
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&index_path) {
        let _ = writeln!(file, "{line}");
        let _ = file.flush();
    }

    // 2. Best-effort sync into `state_5.sqlite` so `codex resume` reflects the title immediately too.
    let state_db = codex_home.join("state_5.sqlite");
    if state_db.is_file() {
        if let Ok(conn) = Connection::open_with_flags(&state_db, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX) {
            let _ = conn.busy_timeout(Duration::from_millis(800));
            let has_name_col = conn
                .prepare("PRAGMA table_info(threads)")
                .ok()
                .and_then(|mut st| st.query_map([], |r| r.get::<_, String>(1)).ok().map(|it| it.flatten().any(|c| c == "name")))
                .unwrap_or(false);
            if has_name_col {
                let _ = conn.execute("UPDATE threads SET name = ?1 WHERE id = ?2", params![title, session_id]);
            } else {
                let _ = conn.execute("UPDATE threads SET title = ?1 WHERE id = ?2", params![title, session_id]);
            }
        }
    }
    Ok(())
}

fn rename_agy_native_session(session_id: &str, title: &str, agy_home: &Path) -> Result<(), RpcError>
{
    if !agy_home.is_dir() {
        return Ok(());
    }
    // 1. Authoritative Antigravity title store: `<AGY_HOME>/annotations/<conversation_id>.pbtxt`.
    //    Both `agy` CLI (`--resume` / `agentview` / `acp session/list`) and live `ConversationService`
    //    read `annotations/<id>.pbtxt` directly from disk and preserve all sibling annotation fields.
    write_agy_annotation_title(agy_home, session_id, title)?;

    // 2. Sync `<AGY_HOME>/conversation_summaries.db` so `agy conversations list` matches immediately.
    let db_path = agy_home.join("conversation_summaries.db");
    if db_path.is_file() {
        if let Ok(conn) = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX) {
            let _ = conn.busy_timeout(Duration::from_millis(500));
            let _ = conn.execute("UPDATE conversation_summaries SET title = ?1 WHERE conversation_id = ?2", params![title, session_id]);
        }
    }

    // 3. Best-effort sync `<AGY_HOME>/cache/conversation_metadata.json` when an entry already exists.
    update_agy_metadata_cache_title(agy_home, session_id, title);
    Ok(())
}

fn write_agy_annotation_title(agy_home: &Path, session_id: &str, title: &str) -> Result<(), RpcError>
{
    let ann_dir = agy_home.join("annotations");
    if !ann_dir.exists() {
        fs::create_dir_all(&ann_dir).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed creating annotations dir: {e}")))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&ann_dir, fs::Permissions::from_mode(0o700));
        }
    }
    let canon_dir = fs::canonicalize(&ann_dir).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed resolving annotations dir: {e}")))?;
    let target = canon_dir.join(format!("{session_id}.pbtxt"));
    if let Ok(meta) = fs::symlink_metadata(&target) {
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(RpcError::new(RpcErrorCode::Unauthorized, "refusing to modify non-regular Antigravity annotation path"));
        }
    }
    let existing = fs::read_to_string(&target).unwrap_or_default();
    let updated = upsert_pbtxt_title(&existing, title);
    let tmp_path = canon_dir.join(format!(".{session_id}.{}.tmp", uuid::Uuid::new_v4()));
    fs::write(&tmp_path, updated.as_bytes()).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed writing Antigravity annotation: {e}")))?;
    if let Err(err) = fs::rename(&tmp_path, &target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(RpcError::new(RpcErrorCode::Internal, format!("failed committing Antigravity annotation: {err}")));
    }
    Ok(())
}

fn update_agy_metadata_cache_title(agy_home: &Path, session_id: &str, title: &str)
{
    let cache_path = agy_home.join("cache").join("conversation_metadata.json");
    let Ok(meta) = fs::symlink_metadata(&cache_path) else {
        return;
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return;
    }
    let Ok(raw) = fs::read_to_string(&cache_path) else {
        return;
    };
    let Ok(mut root) = serde_json::from_str::<Value>(&raw) else {
        return;
    };
    let Some(summary) = root.pointer_mut(&format!("/conversations/{session_id}/summary")).and_then(Value::as_object_mut) else {
        return;
    };
    summary.insert("Title".into(), Value::String(title.to_owned()));
    let Ok(serialized) = serde_json::to_vec(&root) else {
        return;
    };
    if let Some(parent) = cache_path.parent() {
        let tmp = parent.join(format!(".conversation_metadata.{}.tmp", uuid::Uuid::new_v4()));
        if fs::write(&tmp, serialized).is_ok() && fs::rename(&tmp, &cache_path).is_err() {
            let _ = fs::remove_file(&tmp);
        }
    }
}

/// Reads the authoritative `title:"..."` annotation from `<AGY_HOME>/annotations/<session_id>.pbtxt`.
pub(super) fn read_agy_annotation_title(agy_home: &Path, session_id: &str) -> Option<String>
{
    if session_id.is_empty() || session_id.contains("..") || session_id.contains('/') || session_id.contains('\\') {
        return None;
    }
    let path = agy_home.join("annotations").join(format!("{session_id}.pbtxt"));
    let raw = fs::read_to_string(path).ok()?;
    let (_, value_start, value_end) = find_pbtxt_title_span(&raw)?;
    let decoded = unescape_pbtxt_string(&raw[value_start..value_end]);
    let trimmed = decoded.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn escape_pbtxt_string(s: &str) -> String
{
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn unescape_pbtxt_string(s: &str) -> String
{
    let mut out = Vec::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 1;
            match bytes[i] {
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                b'\\' => out.push(b'\\'),
                b'"' => out.push(b'"'),
                b'\'' => out.push(b'\''),
                b'0'..=b'7' => {
                    let mut val = u32::from(bytes[i] - b'0');
                    for _ in 0..2 {
                        if i + 1 < bytes.len() && (b'0'..=b'7').contains(&bytes[i + 1]) {
                            i += 1;
                            val = (val << 3) | u32::from(bytes[i] - b'0');
                        } else {
                            break;
                        }
                    }
                    out.push((val & 0xFF) as u8);
                }
                other => out.push(other),
            }
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Locates a top-level `title:"..."` field in protobuf text format, returning
/// `(field_start, inner_str_start, inner_str_end)` where `inner_str_end + 1` is past the closing quote.
fn find_pbtxt_title_span(raw: &str) -> Option<(usize, usize, usize)>
{
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    let mut brace_depth = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        if b == b'{' {
            brace_depth += 1;
            i += 1;
            continue;
        }
        if b == b'}' {
            brace_depth = brace_depth.saturating_sub(1);
            i += 1;
            continue;
        }
        if brace_depth == 0 && raw[i..].starts_with("title") {
            let prev_ok = i == 0 || bytes[i - 1].is_ascii_whitespace();
            let mut j = i + 5;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if prev_ok && j < bytes.len() && bytes[j] == b':' {
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'"' {
                    let inner_start = j + 1;
                    let mut k = inner_start;
                    while k < bytes.len() {
                        if bytes[k] == b'\\' && k + 1 < bytes.len() {
                            k += 2;
                        } else if bytes[k] == b'"' {
                            return Some((i, inner_start, k));
                        } else {
                            k += 1;
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn upsert_pbtxt_title(existing: &str, title: &str) -> String
{
    let escaped = escape_pbtxt_string(title);
    let field = format!("title:\"{escaped}\"");
    if let Some((start, _, inner_end)) = find_pbtxt_title_span(existing) {
        let mut out = String::with_capacity(existing.len() + escaped.len());
        out.push_str(&existing[..start]);
        out.push_str(&field);
        out.push_str(&existing[inner_end + 1..]);
        out
    } else if existing.trim().is_empty() {
        field
    } else {
        format!("{field}  {}", existing.trim_start())
    }
}

fn rename_pi_native_session(session_id: &str, title: &str, source_path: Option<&str>, pi_home: &Path) -> Result<(), RpcError>
{
    let sessions_root = pi_home.join("sessions");
    if !sessions_root.is_dir() {
        return Ok(());
    }
    let Ok(canonical_root) = fs::canonicalize(&sessions_root) else {
        return Ok(());
    };
    let suffix = format!("_{session_id}.jsonl");
    let exact = format!("{session_id}.jsonl");

    let target: Option<PathBuf> = source_path.map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from).filter(|p| p.is_file()).or_else(|| {
        let mut files = Vec::new();
        collect_jsonl_files(&sessions_root, &mut files);
        files.into_iter().find(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name == exact || name.ends_with(&suffix)
        })
    });
    let Some(path) = target else {
        return Ok(());
    };
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return Ok(());
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(RpcError::new(RpcErrorCode::Unauthorized, "refusing to modify non-regular Pi session path"));
    }
    let Ok(canon) = fs::canonicalize(&path) else {
        return Ok(());
    };
    let fname = canon.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if !canon.starts_with(&canonical_root) || !(fname == exact || fname.ends_with(&suffix)) {
        return Err(RpcError::new(
            RpcErrorCode::Unauthorized,
            "Pi session path is outside sessions directory or mismatches session_id",
        ));
    }

    // Find the active leaf entry ID so the appended `session_info` chains onto the active branch.
    let mut last_entry_id: Option<String> = None;
    if let Ok(file) = File::open(&canon) {
        for line in BufReader::new(file).lines().map_while(Result::ok) {
            if let Ok(val) = serde_json::from_str::<Value>(&line) {
                if val.get("type").and_then(Value::as_str) != Some("session") {
                    if let Some(eid) = val.get("id").and_then(Value::as_str) {
                        last_entry_id = Some(eid.to_owned());
                    }
                }
            }
        }
    }

    let entry = json!({
        "type": "session_info",
        "id": format!("ren-{}", uuid::Uuid::new_v4()),
        "parentId": last_entry_id,
        "timestamp": now_rfc3339(),
        "name": title,
    });
    let mut file = OpenOptions::new()
        .append(true)
        .open(&canon)
        .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed opening Pi session for rename: {e}")))?;
    writeln!(file, "{entry}").map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed writing Pi session_info: {e}")))?;
    let _ = file.flush();
    Ok(())
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn renames_codex_pi_and_agy_native_session_stores()
    {
        let dir = tempfile::tempdir().unwrap();
        let codex_home = dir.path().join(".codex");
        let agy_home = dir.path().join(".agy");
        let pi_home = dir.path().join(".pi/agent");
        fs::create_dir_all(&codex_home).unwrap();
        fs::create_dir_all(&agy_home).unwrap();
        fs::create_dir_all(pi_home.join("sessions")).unwrap();

        // Codex: preserves `title` (first user message) and updates `name` + `session_index.jsonl`
        let codex_db = codex_home.join("state_5.sqlite");
        let conn = Connection::open(&codex_db).unwrap();
        conn.execute("CREATE TABLE threads (id TEXT PRIMARY KEY, title TEXT NOT NULL, name TEXT)", []).unwrap();
        conn.execute("INSERT INTO threads VALUES ('codex-123', 'Initial Prompt', NULL)", []).unwrap();
        drop(conn);

        let roots = NativeHistoryRoots {
            codex_home: codex_home.clone(),
            agy_home: agy_home.clone(),
            pi_home: pi_home.clone(),
        };
        rename_native_session(AgentKind::Codex, "codex-123", "Renamed Codex", None, &roots).unwrap();
        let idx = fs::read_to_string(codex_home.join("session_index.jsonl")).unwrap();
        assert!(idx.contains("Renamed Codex"));
        let conn = Connection::open(&codex_db).unwrap();
        let (ctitle, cname): (String, Option<String>) = conn
            .query_row("SELECT title, name FROM threads WHERE id = 'codex-123'", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(ctitle, "Initial Prompt");
        assert_eq!(cname.as_deref(), Some("Renamed Codex"));
        drop(conn);

        // Pi
        let pi_file = pi_home.join("sessions/2026-12-28_pi-456.jsonl");
        fs::write(
            &pi_file,
            "{\"type\":\"session\",\"id\":\"pi-456\",\"cwd\":\"/tmp\"}\n{\"type\":\"message\",\"id\":\"e1\",\"parentId\":null,\"message\":{\"role\":\"user\",\"content\":\"hi\"}}\n",
        )
        .unwrap();
        rename_native_session(AgentKind::Pi, "pi-456", "Renamed Pi", Some(pi_file.to_str().unwrap()), &roots).unwrap();
        let pi_raw = fs::read_to_string(&pi_file).unwrap();
        assert!(pi_raw.contains("\"session_info\""));
        assert!(pi_raw.contains("\"parentId\":\"e1\""));
        assert!(pi_raw.contains("Renamed Pi"));

        // Antigravity: updates authoritative `annotations/<cid>.pbtxt` (preserving other fields),
        // `conversation_summaries.db`, and `cache/conversation_metadata.json`.
        fs::create_dir_all(agy_home.join("annotations")).unwrap();
        fs::create_dir_all(agy_home.join("cache")).unwrap();
        fs::write(
            agy_home.join("annotations/agy-789.pbtxt"),
            "title:\"旧标题\"  last_user_view_time:{seconds:1798445981  nanos:577181411}  marked_as_unread:false",
        )
        .unwrap();
        fs::write(
            agy_home.join("cache/conversation_metadata.json"),
            "{\"conversations\":{\"agy-789\":{\"summary\":{\"ID\":\"agy-789\",\"Title\":\"旧标题\"}}}}",
        )
        .unwrap();
        let db_path = agy_home.join("conversation_summaries.db");
        let conn = Connection::open(&db_path).unwrap();
        conn.execute("CREATE TABLE conversation_summaries (conversation_id TEXT PRIMARY KEY, title TEXT NOT NULL)", [])
            .unwrap();
        conn.execute("INSERT INTO conversation_summaries VALUES ('agy-789', '旧标题')", []).unwrap();
        drop(conn);

        rename_native_session(AgentKind::Antigravity, "agy-789", "V3版本设计 \"新\"", None, &roots).unwrap();

        let pbtxt = fs::read_to_string(agy_home.join("annotations/agy-789.pbtxt")).unwrap();
        assert!(pbtxt.contains("title:\"V3版本设计 \\\"新\\\"\""), "unexpected pbtxt: {pbtxt}");
        assert!(pbtxt.contains("last_user_view_time:{seconds:1798445981  nanos:577181411}"));
        assert!(pbtxt.contains("marked_as_unread:false"));

        let cache_meta: Value = serde_json::from_str(&fs::read_to_string(agy_home.join("cache/conversation_metadata.json")).unwrap()).unwrap();
        assert_eq!(cache_meta["conversations"]["agy-789"]["summary"]["Title"].as_str(), Some("V3版本设计 \"新\""));

        let conn = Connection::open(&db_path).unwrap();
        let title: String = conn
            .query_row("SELECT title FROM conversation_summaries WHERE conversation_id = 'agy-789'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(title, "V3版本设计 \"新\"");
    }
}
