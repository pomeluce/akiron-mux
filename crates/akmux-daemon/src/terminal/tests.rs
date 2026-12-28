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
    let cmd = base64::engine::general_purpose::STANDARD.encode(b"echo AKMUX_HOST_PTY_OK\r\nexit\r\n");
    mgr.write(&sid, &cmd).expect("write shell command");

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut combined = String::new();
    let mut saw_exit = false;
    let mut since = 0u64;
    while Instant::now() < deadline && (!combined.contains("AKMUX_HOST_PTY_OK") || !saw_exit) {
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
