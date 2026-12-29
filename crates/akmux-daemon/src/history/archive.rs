//! Official native CLI session archiving & unarchiving (`Codex`), with graceful fallback
//! to software-only archiving for Agents without a native CLI archive command (`Antigravity`, `Pi`).

use akmux_protocol::*;

use super::delete::{run_command_with_timeout, validate_native_session_id};
use super::NativeHistoryRoots;

/// Attempts to archive or unarchive a native CLI session.
///
/// Returns:
/// - `Ok(true)` if the native Agent CLI natively applied the archive/unarchive change.
/// - `Ok(false)` if this Agent CLI does not support native archiving or the native session
///   could not be updated (caller should still apply software-side archiving in `akmuxd.db`).
pub fn archive_native_session(agent: AgentKind, native_session_id: &str, archived: bool, roots: &NativeHistoryRoots) -> Result<bool, RpcError>
{
    let sid = validate_native_session_id(native_session_id)?;
    match agent {
        AgentKind::Codex => {
            let subcmd = if archived { "archive" } else { "unarchive" };
            let mut cmd = crate::process_util::std_background_command("codex");
            cmd.args([subcmd, "--", sid]).env("CODEX_HOME", &roots.codex_home);
            match run_command_with_timeout(cmd, std::time::Duration::from_secs(15)) {
                Ok(output) if output.status.success() => Ok(true),
                Ok(output) => {
                    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                    eprintln!(
                        "akmuxd: native `codex {subcmd}` for {sid} exited with {} ({stderr}); falling back to AkironMux-local archive",
                        output.status
                    );
                    Ok(false)
                }
                Err(err) => {
                    eprintln!("akmuxd: failed to run `codex {subcmd}` for {sid}: {err}; falling back to AkironMux-local archive");
                    Ok(false)
                }
            }
        }
        // Antigravity CLI and Pi CLI do not have native archive/unarchive commands;
        // archive state is tracked purely in AkironMux metadata (`thread_metadata.archived`).
        AgentKind::Antigravity | AgentKind::Pi => Ok(false),
    }
}
