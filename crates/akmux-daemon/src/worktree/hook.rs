use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::{GitWorktreeManager, WorktreeError, WorktreeResult};

const MAX_HOOK_OUTPUT_BYTES: usize = 64 * 1024;

impl GitWorktreeManager
{
    pub(super) fn run_setup_hook(&self, hook: &str, wt_path: &Path, project_root: &Path, branch: &str, allocated_port: Option<u16>) -> WorktreeResult<()>
    {
        let mut cmd = if cfg!(windows) {
            let mut c = crate::process_util::std_background_command("cmd");
            c.args(["/C", hook]);
            c
        } else {
            let mut c = Command::new("/bin/sh");
            c.args(["-c", hook]);
            c
        };
        let clean_wt = crate::storage::strip_windows_verbatim_prefix(&wt_path.to_string_lossy());
        let clean_root = crate::storage::strip_windows_verbatim_prefix(&project_root.to_string_lossy());
        cmd.current_dir(&clean_wt)
            .env("AKMUX_PROJECT_ROOT", &clean_root)
            .env("AKMUX_WORKTREE_PATH", &clean_wt)
            .env("AKMUX_BRANCH", branch)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(port) = allocated_port {
            cmd.env("AKMUX_PORT", port.to_string());
        }

        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }

        let mut child = cmd.spawn().map_err(|e| WorktreeError::SetupHookFailed(e.to_string()))?;

        // Drain stdout & stderr concurrently in bounded threads to prevent 64 KiB pipe deadlocks!
        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();
        let stdout_drain = std::thread::spawn(move || drain_bounded(stdout_pipe, MAX_HOOK_OUTPUT_BYTES));
        let stderr_drain = std::thread::spawn(move || drain_bounded(stderr_pipe, MAX_HOOK_OUTPUT_BYTES));

        let deadline = Instant::now() + self.setup_hook_timeout;
        let status = loop {
            match child.try_wait()? {
                Some(st) => break st,
                None => {
                    if Instant::now() >= deadline {
                        kill_child_tree(&mut child);
                        let _ = stdout_drain.join();
                        let _ = stderr_drain.join();
                        return Err(WorktreeError::SetupHookTimeout(self.setup_hook_timeout));
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        };

        let _ = stdout_drain.join();
        let stderr_bytes = stderr_drain.join().unwrap_or_default();
        if status.success() {
            Ok(())
        } else {
            let stderr = akmux_config::core::redaction::redact_text(&String::from_utf8_lossy(&stderr_bytes));
            Err(WorktreeError::SetupHookFailed(format!("exit {status}: {stderr}")))
        }
    }
}

fn drain_bounded<R: Read>(reader: Option<R>, max_bytes: usize) -> Vec<u8>
{
    let Some(mut r) = reader else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    while let Ok(n) = r.read(&mut buf) {
        if n == 0 {
            break;
        }
        if out.len() < max_bytes {
            let take = (max_bytes - out.len()).min(n);
            out.extend_from_slice(&buf[..take]);
        }
    }
    out
}

fn kill_child_tree(child: &mut std::process::Child)
{
    #[cfg(unix)]
    {
        let raw_pid = child.id();
        if raw_pid > 1 && raw_pid <= libc::pid_t::MAX as u32 {
            // Signal the entire process group created via `process_group(0)` directly via syscall.
            unsafe {
                libc::kill(-(raw_pid as libc::pid_t), libc::SIGKILL);
            }
        }
    }
    #[cfg(windows)]
    {
        let pid = child.id().to_string();
        let _ = crate::process_util::std_background_command("taskkill").args(["/F", "/T", "/PID", &pid]).status();
    }
    let _ = child.kill();
    let _ = child.wait();
}
