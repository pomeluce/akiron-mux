use std::collections::HashMap;
use std::io::Read;
use std::os::unix::io::{AsRawFd, FromRawFd};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use akmux_protocol::{RpcError, RpcErrorCode, RpcEvent};
use base64::Engine;

use super::HostTerminalSession;
use crate::drivers::EventLog;

#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_unix_pty(
    session_id: &str,
    shell_bin: &str,
    shell_args: &[String],
    resolved_cwd: &str,
    cols: u16,
    rows: u16,
    closing: Arc<AtomicBool>,
    sessions: Arc<Mutex<HashMap<String, Arc<HostTerminalSession>>>>,
    events: EventLog,
) -> Result<Arc<HostTerminalSession>, RpcError>
{
    let mut master: libc::c_int = -1;
    let mut slave: libc::c_int = -1;
    let mut ws = libc::winsize {
        ws_row: rows as libc::c_ushort,
        ws_col: cols as libc::c_ushort,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // macOS `libc::openpty` takes `*mut libc::winsize` while glibc takes `*const libc::winsize`.
    #[allow(clippy::unnecessary_mut_passed)]
    let rc = unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), &mut ws) };
    if rc != 0 {
        return Err(RpcError::new(RpcErrorCode::Internal, format!("openpty failed: {}", std::io::Error::last_os_error())));
    }
    unsafe {
        libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC);
        libc::fcntl(slave, libc::F_SETFD, libc::FD_CLOEXEC);
    }

    let mut cmd = Command::new(shell_bin);
    cmd.args(shell_args)
        .current_dir(resolved_cwd)
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .env("PWD", resolved_cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Strip inherited direnv session-tracking state from `akmuxd`'s own launch environment so
    // interactive shells in unrelated workspaces do not emit `direnv: unloading` on startup.
    for stale_key in ["DIRENV_DIR", "DIRENV_FILE", "DIRENV_WATCHES", "DIRENV_DIFF", "OLDPWD"] {
        cmd.env_remove(stale_key);
    }

    let slave_fd = slave;
    unsafe {
        cmd.pre_exec(move || {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            #[allow(clippy::useless_conversion)]
            let _ = libc::ioctl(slave_fd, libc::TIOCSCTTY.into(), 0);
            libc::dup2(slave_fd, 0);
            libc::dup2(slave_fd, 1);
            libc::dup2(slave_fd, 2);
            if slave_fd > 2 {
                libc::close(slave_fd);
            }
            Ok(())
        });
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            unsafe {
                libc::close(master);
                libc::close(slave);
            }
            return Err(RpcError::new(RpcErrorCode::Internal, format!("failed to spawn `{shell_bin}`: {err}")));
        }
    };
    unsafe {
        libc::close(slave);
    }

    let read_fd = unsafe { libc::dup(master) };
    if read_fd < 0 {
        let raw_pid = child.id();
        unsafe {
            if raw_pid > 1 && raw_pid <= libc::pid_t::MAX as u32 {
                libc::kill(-(raw_pid as libc::pid_t), libc::SIGKILL);
            }
            libc::close(master);
        }
        let _ = child.kill();
        let _ = child.wait();
        return Err(RpcError::new(RpcErrorCode::Internal, "dup(master) failed"));
    }
    unsafe {
        libc::fcntl(read_fd, libc::F_SETFD, libc::FD_CLOEXEC);
    }

    let write_file = unsafe { std::fs::File::from_raw_fd(master) };
    let mut read_file = unsafe { std::fs::File::from_raw_fd(read_fd) };
    let session = Arc::new(HostTerminalSession {
        writer: Mutex::new(Some(Box::new(write_file))),
        master_fd: Some(master),
        child: Mutex::new(Some(child)),
        closing: closing.clone(),
    });

    let sid = session_id.to_owned();
    let sess_weak = Arc::downgrade(&session);
    let _ = std::thread::Builder::new().name(format!("akmuxd-pty-{sid}")).spawn(move || {
        let mut buf = [0u8; 4096];
        let mut exit_code: Option<i32> = None;
        let poll_fd = read_file.as_raw_fd();

        loop {
            if closing.load(Ordering::SeqCst) {
                break;
            }
            let mut pfd = libc::pollfd {
                fd: poll_fd,
                events: libc::POLLIN,
                revents: 0,
            };
            let prc = unsafe { libc::poll(&mut pfd, 1, 100) };
            if prc > 0 {
                if (pfd.revents & libc::POLLIN) != 0 {
                    match read_file.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            let b64 = base64::engine::general_purpose::STANDARD.encode(&buf[..n]);
                            events.publish(RpcEvent::TerminalOutput {
                                session_id: sid.clone(),
                                data_base64: b64,
                            });
                            continue;
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
                if (pfd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0 {
                    break;
                }
            }
            // Check whether the shell itself has exited even if a background child still holds the slave PTY fd (`#4a`).
            if let Some(s) = sess_weak.upgrade() {
                if let Ok(mut guard) = s.child.lock() {
                    if let Some(ch) = guard.as_mut() {
                        if let Ok(Some(status)) = ch.try_wait() {
                            exit_code = status.code();
                            *guard = None;
                            // Drain any buffered trailing bytes before closing
                            for _ in 0..8 {
                                let mut drain_pfd = libc::pollfd {
                                    fd: poll_fd,
                                    events: libc::POLLIN,
                                    revents: 0,
                                };
                                if unsafe { libc::poll(&mut drain_pfd, 1, 0) } > 0 && (drain_pfd.revents & libc::POLLIN) != 0 {
                                    if let Ok(n) = read_file.read(&mut buf) {
                                        if n > 0 {
                                            let b64 = base64::engine::general_purpose::STANDARD.encode(&buf[..n]);
                                            events.publish(RpcEvent::TerminalOutput {
                                                session_id: sid.clone(),
                                                data_base64: b64,
                                            });
                                            continue;
                                        }
                                    }
                                }
                                break;
                            }
                            break;
                        }
                    } else {
                        break;
                    }
                }
            } else {
                break;
            }
        }
        // Close dup'd master fd before reaping so slave PTY receives EOF/SIGHUP immediately.
        drop(read_file);
        let was_closing = closing.load(Ordering::SeqCst);
        if exit_code.is_none() && !was_closing {
            // Release `s.child` lock before waiting so `terminate()` can never deadlock against this thread.
            let ch_opt = sess_weak.upgrade().and_then(|s| s.child.lock().ok()?.take());
            if let Some(mut ch) = ch_opt {
                let wait_deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
                loop {
                    match ch.try_wait() {
                        Ok(Some(st)) => {
                            exit_code = st.code();
                            break;
                        }
                        Ok(None) if std::time::Instant::now() < wait_deadline && !closing.load(Ordering::SeqCst) => {
                            std::thread::sleep(std::time::Duration::from_millis(20));
                        }
                        _ => {
                            let _ = ch.kill();
                            let _ = ch.wait();
                            break;
                        }
                    }
                }
            }
        }
        let was_closing = closing.load(Ordering::SeqCst);
        let removed = sessions.lock().ok().and_then(|mut map| map.remove(&sid));
        drop(removed);
        if !was_closing {
            events.publish(RpcEvent::TerminalExited { session_id: sid, exit_code });
        }
    });

    Ok(session)
}
