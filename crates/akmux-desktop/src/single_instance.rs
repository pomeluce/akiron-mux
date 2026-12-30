//! Cross-platform Single-Instance Desktop Guard (`#4`).
//!
//! Ensures launching `akmux` a second time (e.g. from desktop launcher, taskbar, or CLI while
//! already running or minimized to the system tray) activates the existing window and exits
//! immediately instead of spawning a second process with a duplicate tray icon.

#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::Duration;

pub enum SingleInstanceGuard
{
    /// This process is the primary Desktop instance; keep the listener alive until app exit.
    Primary(SingleInstanceListener),
    /// An existing Desktop instance was found and signaled to show/focus its window.
    SecondaryActivated,
}

pub struct SingleInstanceListener
{
    rx: Receiver<()>,
    shutdown: Arc<AtomicBool>,
    lock_path: PathBuf,
}

impl SingleInstanceListener
{
    pub fn try_recv_activate(&self) -> bool
    {
        let mut received = false;
        while self.rx.try_recv().is_ok() {
            received = true;
        }
        received
    }
}

impl Drop for SingleInstanceListener
{
    fn drop(&mut self)
    {
        self.shutdown.store(true, Ordering::SeqCst);
        let _ = std::fs::remove_file(&self.lock_path);
    }
}

pub fn default_instance_lock_path() -> PathBuf
{
    #[cfg(unix)]
    {
        if let Ok(runtime_dir) = std::env::var("XDG_RUNTIME_DIR") {
            let trimmed = runtime_dir.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed).join("akmux").join("desktop.sock");
            }
        }
        dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(".")).join("akmux").join("desktop.sock")
    }
    #[cfg(not(unix))]
    {
        dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(".")).join("akmux").join("desktop-instance.port")
    }
}

/// Acquires the single-instance lock at the default path, or activates the running instance.
pub fn acquire_or_activate() -> SingleInstanceGuard
{
    acquire_or_activate_at(default_instance_lock_path())
}

pub fn acquire_or_activate_at(lock_path: PathBuf) -> SingleInstanceGuard
{
    if let Some(parent) = lock_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    #[cfg(unix)]
    {
        acquire_unix(lock_path)
    }
    #[cfg(not(unix))]
    {
        acquire_loopback(lock_path)
    }
}

#[cfg(unix)]
fn acquire_unix(sock_path: PathBuf) -> SingleInstanceGuard
{
    use std::io::{Read, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    if try_signal_unix(&sock_path) {
        return SingleInstanceGuard::SecondaryActivated;
    }

    let _ = std::fs::remove_file(&sock_path);
    let listener = match UnixListener::bind(&sock_path) {
        Ok(l) => l,
        Err(_) => {
            if try_signal_unix(&sock_path) {
                return SingleInstanceGuard::SecondaryActivated;
            }
            let (_tx, rx) = mpsc::channel();
            return SingleInstanceGuard::Primary(SingleInstanceListener {
                rx,
                shutdown: Arc::new(AtomicBool::new(false)),
                lock_path: sock_path,
            });
        }
    };
    let _ = std::fs::set_permissions(&sock_path, std::fs::Permissions::from_mode(0o600));
    let _ = listener.set_nonblocking(true);

    let (tx, rx) = mpsc::channel();
    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_bg = shutdown.clone();
    let _ = std::thread::Builder::new().name("akmux-single-instance".into()).spawn(move || {
        while !shutdown_bg.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
                    let mut buf = [0u8; 32];
                    if let Ok(n) = stream.read(&mut buf) {
                        if std::str::from_utf8(&buf[..n]).is_ok_and(|s| s.trim() == "SHOW") {
                            let _ = tx.send(());
                            let _ = stream.write_all(b"OK\n");
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(80));
                }
                Err(_) => break,
            }
        }
    });

    SingleInstanceGuard::Primary(SingleInstanceListener {
        rx,
        shutdown,
        lock_path: sock_path,
    })
}

#[cfg(unix)]
fn try_signal_unix(sock_path: &Path) -> bool
{
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    let Ok(mut stream) = UnixStream::connect(sock_path) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(350)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(350)));
    if stream.write_all(b"SHOW\n").is_err() {
        return false;
    }
    let mut ack = [0u8; 8];
    stream.read(&mut ack).ok().is_some_and(|n| std::str::from_utf8(&ack[..n]).is_ok_and(|s| s.trim() == "OK"))
}

#[cfg(not(unix))]
fn acquire_loopback(lock_path: PathBuf) -> SingleInstanceGuard
{
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    if let Ok(raw) = std::fs::read_to_string(&lock_path) {
        if let Some((port_str, token)) = raw.trim().split_once(':') {
            if let Ok(port) = port_str.parse::<u16>() {
                if let Ok(mut stream) = TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(300)) {
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(350)));
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(350)));
                    if stream.write_all(format!("SHOW {token}\n").as_bytes()).is_ok() {
                        let mut ack = [0u8; 8];
                        if stream.read(&mut ack).ok().is_some_and(|n| std::str::from_utf8(&ack[..n]).is_ok_and(|s| s.trim() == "OK")) {
                            return SingleInstanceGuard::SecondaryActivated;
                        }
                    }
                }
            }
        }
    }

    let listener = match TcpListener::bind(("127.0.0.1", 0)) {
        Ok(l) => l,
        Err(_) => {
            let (_tx, rx) = mpsc::channel();
            return SingleInstanceGuard::Primary(SingleInstanceListener {
                rx,
                shutdown: Arc::new(AtomicBool::new(false)),
                lock_path,
            });
        }
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    let token = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
    );
    let _ = std::fs::write(&lock_path, format!("{port}:{token}"));
    let _ = listener.set_nonblocking(true);

    let (tx, rx) = mpsc::channel();
    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_bg = shutdown.clone();
    let expected = format!("SHOW {token}");
    let _ = std::thread::Builder::new().name("akmux-single-instance".into()).spawn(move || {
        while !shutdown_bg.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
                    let mut buf = [0u8; 128];
                    if let Ok(n) = stream.read(&mut buf) {
                        if std::str::from_utf8(&buf[..n]).is_ok_and(|s| s.trim() == expected) {
                            let _ = tx.send(());
                            let _ = stream.write_all(b"OK\n");
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(80));
                }
                Err(_) => break,
            }
        }
    });

    SingleInstanceGuard::Primary(SingleInstanceListener { rx, shutdown, lock_path })
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn second_instance_activates_primary_and_does_not_duplicate()
    {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("desktop-test.sock");
        let SingleInstanceGuard::Primary(primary) = acquire_or_activate_at(sock.clone()) else {
            panic!("first acquire must become primary");
        };
        assert!(!primary.try_recv_activate());

        let second = acquire_or_activate_at(sock);
        assert!(matches!(second, SingleInstanceGuard::SecondaryActivated));

        let mut received = false;
        for _ in 0..50 {
            if primary.try_recv_activate() {
                received = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(received, "primary instance must receive activation signal");
    }
}
