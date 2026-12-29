//! Official permanent native CLI session deletion for Codex, Antigravity, and Pi.

use std::fs;
use std::path::Path;

use akmux_protocol::*;

use super::{collect_jsonl_files, NativeHistoryRoots};

/// Validates a native session identifier before passing it to CLI tools or filesystem paths.
pub(super) fn validate_native_session_id(native_session_id: &str) -> Result<&str, RpcError>
{
    let sid = native_session_id.trim();
    if sid.is_empty() || sid.len() > 128 || sid.starts_with('-') || sid.contains("..") || !sid.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, "invalid native session id"));
    }
    Ok(sid)
}

/// Permanently deletes a native CLI session using each Agent's official deletion mechanism:
/// - **Codex**: `codex delete --force <uuid>` (removes both `state_5.sqlite` row and rollout `.jsonl`)
/// - **Antigravity**: `agy conversations clean --yes <conversation_id>` + cleanup of any leftover
///   confined `brain/<conversation_id>` directory that `agy conversations clean` leaves behind
/// - **Pi**: removes the strictly confined `<timestamp>_<uuid>.jsonl` file inside `~/.pi/agent/sessions/`
pub fn delete_native_session(agent: AgentKind, native_session_id: &str, source_path: Option<&str>, roots: &NativeHistoryRoots) -> Result<(), RpcError>
{
    let sid = validate_native_session_id(native_session_id)?;

    match agent {
        AgentKind::Codex => {
            let mut cmd = crate::process_util::std_background_command("codex");
            cmd.args(["delete", "--force", "--", sid]).env("CODEX_HOME", &roots.codex_home);
            let output = run_command_with_timeout(cmd, std::time::Duration::from_secs(15))
                .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to run `codex delete`: {e}")))?;
            if output.status.success() {
                return Ok(());
            }
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            let lower = stderr.to_ascii_lowercase();
            if lower.contains("not found") || lower.contains("no session") {
                return Ok(());
            }
            Err(RpcError::new(
                RpcErrorCode::Internal,
                if stderr.is_empty() {
                    format!("`codex delete --force {sid}` exited with {}", output.status)
                } else {
                    format!("`codex delete` failed: {stderr}")
                },
            ))
        }
        AgentKind::Antigravity => {
            let mut cmd = crate::process_util::std_background_command("agy");
            cmd.args(["conversations", "clean", "--yes", "--", sid]).env("AGY_HOME", &roots.agy_home);
            let output = run_command_with_timeout(cmd, std::time::Duration::from_secs(15))
                .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to run `agy conversations clean`: {e}")))?;
            if output.status.success() {
                let _ = remove_agy_orphan_brain_dir(sid, &roots.agy_home);
                return Ok(());
            }
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            let lower = stderr.to_ascii_lowercase();
            if lower.contains("not found") || lower.contains("no conversation") || lower.contains("0 conversation") {
                let _ = remove_agy_orphan_brain_dir(sid, &roots.agy_home);
                return Ok(());
            }
            Err(RpcError::new(
                RpcErrorCode::Internal,
                if stderr.is_empty() {
                    format!("`agy conversations clean --yes {sid}` exited with {}", output.status)
                } else {
                    format!("`agy conversations clean` failed: {stderr}")
                },
            ))
        }
        AgentKind::Pi => delete_pi_session_file(sid, source_path, &roots.pi_home),
    }
}

/// Removes an orphaned `<agy_home>/brain/<conversation_id>` directory left behind by
/// `agy conversations clean`, strictly confined as a direct non-symlink child of `brain/`.
pub(super) fn remove_agy_orphan_brain_dir(session_id: &str, agy_home: &Path) -> Result<(), RpcError>
{
    let sid = validate_native_session_id(session_id)?;
    let brain_root = agy_home.join("brain");
    if !brain_root.is_dir() {
        return Ok(());
    }
    let candidate = brain_root.join(sid);
    let Ok(meta) = fs::symlink_metadata(&candidate) else {
        return Ok(());
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(RpcError::new(RpcErrorCode::Unauthorized, "refusing to delete non-directory Antigravity brain path"));
    }
    let canon_root = fs::canonicalize(&brain_root).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
    let canon_target = fs::canonicalize(&candidate).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
    if canon_target.parent() != Some(canon_root.as_path()) || canon_target.file_name().and_then(|n| n.to_str()) != Some(sid) {
        return Err(RpcError::new(
            RpcErrorCode::Unauthorized,
            "Antigravity brain directory escapes brain root or does not match session_id",
        ));
    }
    fs::remove_dir_all(&canon_target).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to remove Antigravity brain directory: {e}")))?;
    Ok(())
}

pub(super) fn run_command_with_timeout(mut cmd: std::process::Command, timeout: std::time::Duration) -> Result<std::process::Output, String>
{
    use std::process::Stdio;
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return child.wait_with_output().map_err(|e| e.to_string()),
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("command timed out after {}s", timeout.as_secs()));
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(err.to_string());
            }
        }
    }
}

fn delete_pi_session_file(session_id: &str, source_path: Option<&str>, pi_home: &Path) -> Result<(), RpcError>
{
    let sessions_root = pi_home.join("sessions");
    if !sessions_root.is_dir() {
        return Ok(());
    }
    let canonical_root = fs::canonicalize(&sessions_root).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
    let suffix = format!("_{session_id}.jsonl");
    let exact = format!("{session_id}.jsonl");

    let remove_if_confined = |candidate: &Path| -> Result<bool, RpcError> {
        if !candidate.exists() {
            return Ok(false);
        }
        let meta = fs::symlink_metadata(candidate).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(RpcError::new(RpcErrorCode::Unauthorized, "refusing to delete non-regular Pi session path"));
        }
        let canon = fs::canonicalize(candidate).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
        let fname = canon.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !canon.starts_with(&canonical_root) || !(fname == exact || fname.ends_with(&suffix)) {
            return Err(RpcError::new(
                RpcErrorCode::Unauthorized,
                "Pi session file is outside sessions directory or does not match session_id",
            ));
        }
        fs::remove_file(&canon).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to delete Pi session file: {e}")))?;
        Ok(true)
    };

    if let Some(src) = source_path.filter(|s| !s.trim().is_empty()) {
        if remove_if_confined(Path::new(src))? {
            return Ok(());
        }
    }

    let mut files = Vec::new();
    collect_jsonl_files(&sessions_root, &mut files);
    for file in files {
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.ends_with(&suffix) || name == exact {
            let _ = remove_if_confined(&file)?;
            return Ok(());
        }
    }
    Ok(())
}
