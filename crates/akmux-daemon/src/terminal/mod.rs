//! Host-Native Interactive PTY Terminal Manager (`#4`, `#10`).
//!
//! Runs inside `akmuxd` on the target Host (Local, WSL2, Remote SSH, or Remote E2EE)
//! so opening a Right Sidebar terminal always launches the Host's real native shell
//! in the active workspace directory, streaming output via `RpcEvent::TerminalOutput`
//! and emitting `RpcEvent::TerminalExited` immediately on `exit` for auto-closing tabs.

#[cfg(not(unix))]
mod piped;
#[cfg(all(test, unix))]
mod tests;
#[cfg(unix)]
mod unix_pty;

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use akmux_protocol::{RpcError, RpcErrorCode};
use base64::Engine;

use crate::drivers::EventLog;
#[cfg(not(unix))]
use piped::spawn_piped_shell;
#[cfg(unix)]
use unix_pty::spawn_unix_pty;

pub const MAX_HOST_TERMINALS: usize = 16;
const MAX_WRITE_BYTES: usize = 64 * 1024;
const MIN_COLS: u16 = 20;
const MAX_COLS: u16 = 500;
const MIN_ROWS: u16 = 5;
const MAX_ROWS: u16 = 200;

pub(super) struct HostTerminalSession
{
    pub(super) writer: Mutex<Option<Box<dyn Write + Send>>>,
    #[cfg(unix)]
    pub(super) master_fd: Option<std::os::unix::io::RawFd>,
    pub(super) child: Mutex<Option<Child>>,
    pub(super) closing: Arc<AtomicBool>,
}

impl HostTerminalSession
{
    fn write_bytes(&self, bytes: &[u8]) -> Result<(), RpcError>
    {
        let mut guard = self.writer.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "terminal writer lock poisoned"))?;
        let Some(writer) = guard.as_mut() else {
            return Err(RpcError::new(RpcErrorCode::NotFound, "terminal stdin closed"));
        };
        writer
            .write_all(bytes)
            .and_then(|_| writer.flush())
            .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("terminal write failed: {e}")))
    }

    fn resize(&self, cols: u16, rows: u16)
    {
        let cols = cols.clamp(MIN_COLS, MAX_COLS);
        let rows = rows.clamp(MIN_ROWS, MAX_ROWS);
        #[cfg(unix)]
        {
            // Hold `self.writer` across `ioctl` so `terminate()` cannot close `master_fd` concurrently (`D3`).
            let Ok(writer_guard) = self.writer.lock() else {
                return;
            };
            if writer_guard.is_none() || self.closing.load(Ordering::SeqCst) {
                return;
            }
            if let Some(fd) = self.master_fd {
                let ws = libc::winsize {
                    ws_row: rows as libc::c_ushort,
                    ws_col: cols as libc::c_ushort,
                    ws_xpixel: 0,
                    ws_ypixel: 0,
                };
                unsafe {
                    #[allow(clippy::useless_conversion)]
                    let _ = libc::ioctl(fd, libc::TIOCSWINSZ.into(), &ws);
                }
            }
        }
        #[cfg(not(unix))]
        let _ = (cols, rows);
    }

    fn terminate(&self)
    {
        self.closing.store(true, Ordering::SeqCst);
        let child_opt = self.child.lock().ok().and_then(|mut g| g.take());
        if let Ok(mut w) = self.writer.lock() {
            w.take();
        }
        if let Some(mut child) = child_opt {
            #[cfg(unix)]
            {
                let raw_pid = child.id();
                if raw_pid > 1 && raw_pid <= libc::pid_t::MAX as u32 {
                    let pgid = -(raw_pid as libc::pid_t);
                    unsafe {
                        libc::kill(pgid, libc::SIGHUP);
                        libc::kill(pgid, libc::SIGKILL);
                    }
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for HostTerminalSession
{
    fn drop(&mut self)
    {
        self.terminate();
    }
}

pub struct HostTerminalManager
{
    sessions: Arc<Mutex<HashMap<String, Arc<HostTerminalSession>>>>,
    events: EventLog,
}

impl HostTerminalManager
{
    pub fn new(events: EventLog) -> Self
    {
        Self {
            sessions: Arc::new(Mutex::new(HashMap::new())),
            events,
        }
    }

    pub fn open(&self, cwd: &str, cols: u16, rows: u16) -> Result<(String, String, String), RpcError>
    {
        let (shell_bin, shell_args) = default_host_shell();
        self.open_with_shell(cwd, cols, rows, &shell_bin, &shell_args)
    }

    pub(crate) fn open_with_shell(&self, cwd: &str, cols: u16, rows: u16, shell_bin: &str, shell_args: &[String]) -> Result<(String, String, String), RpcError>
    {
        {
            let map = self.sessions.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "terminal map poisoned"))?;
            if map.len() >= MAX_HOST_TERMINALS {
                return Err(RpcError::new(
                    RpcErrorCode::Conflict,
                    format!("maximum concurrent terminal sessions ({MAX_HOST_TERMINALS}) reached"),
                ));
            }
        }

        let resolved_cwd = Path::new(cwd)
            .is_dir()
            .then(|| cwd.to_owned())
            .or_else(|| dirs::home_dir().map(|p| p.to_string_lossy().into_owned()))
            .unwrap_or_else(|| ".".into());

        let cols = if cols == 0 { 100 } else { cols.clamp(MIN_COLS, MAX_COLS) };
        let rows = if rows == 0 { 30 } else { rows.clamp(MIN_ROWS, MAX_ROWS) };
        let shell_label = Path::new(shell_bin).file_name().and_then(|s| s.to_str()).unwrap_or("shell").to_owned();
        let session_id = format!("term-{}", uuid::Uuid::new_v4());
        let closing = Arc::new(AtomicBool::new(false));

        #[cfg(unix)]
        let session = spawn_unix_pty(
            &session_id,
            shell_bin,
            shell_args,
            &resolved_cwd,
            cols,
            rows,
            closing,
            self.sessions.clone(),
            self.events.clone(),
        )?;

        #[cfg(not(unix))]
        let session = {
            let _ = (cols, rows);
            spawn_piped_shell(&session_id, shell_bin, shell_args, &resolved_cwd, closing, self.sessions.clone(), self.events.clone())?
        };

        let mut map = self.sessions.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "terminal map poisoned"))?;
        if map.len() >= MAX_HOST_TERMINALS {
            drop(map);
            session.terminate();
            return Err(RpcError::new(
                RpcErrorCode::Conflict,
                format!("maximum concurrent terminal sessions ({MAX_HOST_TERMINALS}) reached"),
            ));
        }
        map.insert(session_id.clone(), session);
        Ok((session_id, shell_label, resolved_cwd))
    }

    pub fn write(&self, session_id: &str, data_base64: &str) -> Result<(), RpcError>
    {
        let raw = base64::engine::general_purpose::STANDARD
            .decode(data_base64)
            .map_err(|e| RpcError::new(RpcErrorCode::InvalidRequest, format!("invalid terminal data base64: {e}")))?;
        if raw.len() > MAX_WRITE_BYTES {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "terminal write exceeds 64 KB limit"));
        }
        let sess = self
            .sessions
            .lock()
            .ok()
            .and_then(|m| m.get(session_id).cloned())
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("terminal session {session_id}")))?;
        sess.write_bytes(&raw)
    }

    pub fn resize(&self, session_id: &str, cols: u16, rows: u16) -> Result<(), RpcError>
    {
        let sess = self
            .sessions
            .lock()
            .ok()
            .and_then(|m| m.get(session_id).cloned())
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("terminal session {session_id}")))?;
        sess.resize(cols, rows);
        Ok(())
    }

    pub fn close(&self, session_id: &str) -> Result<(), RpcError>
    {
        let removed = self.sessions.lock().ok().and_then(|mut m| m.remove(session_id));
        if let Some(sess) = removed {
            sess.terminate();
        }
        Ok(())
    }

    pub fn close_all(&self)
    {
        let drained: Vec<Arc<HostTerminalSession>> = self.sessions.lock().map(|mut m| m.drain().map(|(_, v)| v).collect()).unwrap_or_default();
        for sess in drained {
            sess.terminate();
        }
    }
}

impl Drop for HostTerminalManager
{
    fn drop(&mut self)
    {
        self.close_all();
    }
}

fn default_host_shell() -> (String, Vec<String>)
{
    #[cfg(unix)]
    {
        let shell = std::env::var("SHELL")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty() && Path::new(s).is_file())
            .unwrap_or_else(|| "/bin/sh".into());
        (shell, vec!["-i".into()])
    }
    #[cfg(windows)]
    {
        if std::env::var_os("COMSPEC").is_some() {
            ("powershell.exe".into(), vec!["-NoLogo".into()])
        } else {
            ("cmd.exe".into(), vec![])
        }
    }
}
