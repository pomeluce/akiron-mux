use std::time::{Duration, Instant};

use akmux_protocol::RpcEvent;
use base64::Engine;

use super::*;
use crate::drivers::EventLog;

#[test]
fn host_terminal_streams_output_and_emits_exited_event_on_exit()
{
    let dir = tempfile::tempdir().unwrap();
    let events = EventLog::new("test-host", 128);
    let mgr = HostTerminalManager::new(events.clone());

    let (sid, _shell, _cwd) = mgr.open_with_shell(&dir.path().to_string_lossy(), 80, 24, "/bin/sh", &[]).expect("open host pty");
    let cmd = base64::engine::general_purpose::STANDARD.encode(b"echo AKMUX_HOST_PTY_OK\nexit\n");
    mgr.write(&sid, &cmd).expect("write shell command");

    let started = Instant::now();
    let deadline = started + Duration::from_secs(5);
    let mut resent = false;
    let mut combined = String::new();
    let mut saw_exit = false;
    let mut since = 0u64;
    while Instant::now() < deadline && (!combined.contains("AKMUX_HOST_PTY_OK") || !saw_exit) {
        // Shells such as Ubuntu's `dash` with libedit can flush pre-prompt PTY input on startup (`TCSAFLUSH`);
        // resend once if nothing echoed within 300ms so the test is deterministic across dash/bash.
        if !resent && !combined.contains("AKMUX_HOST_PTY_OK") && started.elapsed() >= Duration::from_millis(300) {
            let _ = mgr.write(&sid, &cmd);
            resent = true;
        }
        let (cur, missed, _) = events.catch_up(since);
        since = cur;
        for env in missed {
            match env.event {
                RpcEvent::TerminalOutput { session_id, data_base64 } if session_id == sid => {
                    if let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(data_base64) {
                        combined.push_str(&String::from_utf8_lossy(&raw));
                    }
                }
                RpcEvent::TerminalExited { session_id, .. } if session_id == sid => {
                    saw_exit = true;
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(30));
    }

    assert!(combined.contains("AKMUX_HOST_PTY_OK"), "expected host PTY output, got: {combined:?}");
    assert!(saw_exit, "expected TerminalExited event after shell exit; output={combined:?}");
}

#[test]
fn closing_live_terminal_session_never_deadlocks_on_child_wait()
{
    let dir = tempfile::tempdir().unwrap();
    let events = EventLog::new("test-host", 64);
    let mgr = HostTerminalManager::new(events);

    let args = vec!["-c".to_owned(), "sleep 30".to_owned()];
    let (sid, _, _) = mgr.open_with_shell(&dir.path().to_string_lossy(), 80, 24, "/bin/sh", &args).expect("open live pty");
    std::thread::sleep(Duration::from_millis(120));

    let started = Instant::now();
    mgr.close(&sid).expect("close live pty");
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "closing a live PTY terminal must not deadlock waiting for child exit"
    );
}

#[test]
fn unix_pty_strips_inherited_direnv_session_vars_and_sets_pwd()
{
    let dir = tempfile::tempdir().unwrap();
    let canonical_dir = std::fs::canonicalize(dir.path()).unwrap_or_else(|_| dir.path().to_path_buf());
    let dir_str = canonical_dir.to_string_lossy().into_owned();
    let events = EventLog::new("test-host", 128);
    let mgr = HostTerminalManager::new(events.clone());

    let prev_dir = std::env::var_os("DIRENV_DIR");
    let prev_diff = std::env::var_os("DIRENV_DIFF");
    // Safety: scoped to this unit test process and restored immediately after spawning the shell.
    unsafe {
        std::env::set_var("DIRENV_DIR", "-/tmp/fake-parent-direnv");
        std::env::set_var("DIRENV_DIFF", "eJyrVkrJTMpJBQALoALh");
    }
    let args = vec![
        "-c".to_owned(),
        "printf 'D=[%s] F=[%s] P=[%s]\\n' \"${DIRENV_DIR:-}\" \"${DIRENV_DIFF:-}\" \"${PWD:-}\"".to_owned(),
    ];
    let open_res = mgr.open_with_shell(&dir_str, 80, 24, "/bin/sh", &args);
    unsafe {
        match prev_dir {
            Some(v) => std::env::set_var("DIRENV_DIR", v),
            None => std::env::remove_var("DIRENV_DIR"),
        }
        match prev_diff {
            Some(v) => std::env::set_var("DIRENV_DIFF", v),
            None => std::env::remove_var("DIRENV_DIFF"),
        }
    }
    let (sid, _, _) = open_res.expect("open pty");

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut combined = String::new();
    let mut since = 0u64;
    while Instant::now() < deadline && !combined.contains("P=[") {
        let (cur, missed, _) = events.catch_up(since);
        since = cur;
        for env in missed {
            if let RpcEvent::TerminalOutput { session_id, data_base64 } = env.event {
                if session_id == sid {
                    if let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(data_base64) {
                        combined.push_str(&String::from_utf8_lossy(&raw));
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }

    assert!(combined.contains("D=[] F=[]"), "inherited DIRENV_* must be stripped, got: {combined:?}");
    assert!(
        combined.contains(&format!("P=[{dir_str}]")),
        "PWD should match resolved workspace cwd `{dir_str}`, got: {combined:?}"
    );
}
