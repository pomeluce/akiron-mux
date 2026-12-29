use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use akmux_protocol::{RpcError, RpcErrorCode, RpcEvent};
use base64::Engine;

use super::HostTerminalSession;
use crate::drivers::EventLog;

pub(super) fn spawn_piped_shell(
    session_id: &str,
    shell_bin: &str,
    shell_args: &[String],
    resolved_cwd: &str,
    closing: Arc<AtomicBool>,
    sessions: Arc<Mutex<HashMap<String, Arc<HostTerminalSession>>>>,
    events: EventLog,
) -> Result<Arc<HostTerminalSession>, RpcError>
{
    let mut child = crate::process_util::std_background_command(shell_bin)
        .args(shell_args)
        .current_dir(resolved_cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to spawn `{shell_bin}`: {e}")))?;

    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let session = Arc::new(HostTerminalSession {
        writer: Mutex::new(stdin.map(|s| Box::new(s) as Box<dyn Write + Send>)),
        child: Mutex::new(Some(child)),
        closing: closing.clone(),
    });

    if let Some(mut err_r) = stderr {
        let sid_e = session_id.to_owned();
        let ev_e = events.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = err_r.read(&mut buf) {
                if n == 0 {
                    break;
                }
                ev_e.publish(RpcEvent::TerminalOutput {
                    session_id: sid_e.clone(),
                    data_base64: base64::engine::general_purpose::STANDARD.encode(&buf[..n]),
                });
            }
        });
    }

    if let Some(mut out_r) = stdout {
        let sid = session_id.to_owned();
        let sess_weak = Arc::downgrade(&session);
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = out_r.read(&mut buf) {
                if n == 0 {
                    break;
                }
                events.publish(RpcEvent::TerminalOutput {
                    session_id: sid.clone(),
                    data_base64: base64::engine::general_purpose::STANDARD.encode(&buf[..n]),
                });
            }
            drop(out_r);
            let was_closing = closing.load(Ordering::SeqCst);
            let exit_code = if !was_closing {
                let ch_opt = sess_weak.upgrade().and_then(|s| s.child.lock().ok()?.take());
                ch_opt.and_then(|mut ch| ch.wait().ok().and_then(|st| st.code()))
            } else {
                None
            };
            let was_closing = closing.load(Ordering::SeqCst);
            let removed = sessions.lock().ok().and_then(|mut map| map.remove(&sid));
            drop(removed);
            if !was_closing {
                events.publish(RpcEvent::TerminalExited { session_id: sid, exit_code });
            }
        });
    }

    Ok(session)
}
