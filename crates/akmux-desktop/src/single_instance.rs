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

const HANDSHAKE_IO_TIMEOUT: Duration = Duration::from_secs(2);
#[cfg(not(unix))]
const HANDSHAKE_CONNECT_TIMEOUT: Duration = Duration::from_secs(1);
const ACCEPT_POLL_INTERVAL: Duration = Duration::from_millis(20);

fn read_protocol_line<R: std::io::Read>(reader: &mut R, max_bytes: usize) -> Option<String>
{
    let mut out = Vec::with_capacity(max_bytes.min(64));
    let mut byte = [0u8; 1];
    while out.len() < max_bytes {
        match reader.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                if byte[0] == b'\n' {
                    break;
                }
                out.push(byte[0]);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    std::str::from_utf8(&out).ok().map(|s| s.trim().to_owned())
}

#[cfg(unix)]
fn acquire_unix(sock_path: PathBuf) -> SingleInstanceGuard
{
    use std::io::Write;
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
                    // macOS/BSD inherit `O_NONBLOCK` from a non-blocking listener onto accepted
                    // sockets; explicitly switch back to blocking so `read_timeout` is honored.
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(HANDSHAKE_IO_TIMEOUT));
                    let _ = stream.set_write_timeout(Some(HANDSHAKE_IO_TIMEOUT));
                    if read_protocol_line(&mut stream, 32).as_deref() == Some("SHOW") {
                        let _ = tx.send(());
                        let _ = stream.write_all(b"OK\n");
                        let _ = stream.flush();
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(ACCEPT_POLL_INTERVAL);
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
    use std::io::Write;
    use std::os::unix::net::UnixStream;

    let Ok(mut stream) = UnixStream::connect(sock_path) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(HANDSHAKE_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HANDSHAKE_IO_TIMEOUT));
    if stream.write_all(b"SHOW\n").is_err() || stream.flush().is_err() {
        return false;
    }
    read_protocol_line(&mut stream, 16).as_deref() == Some("OK")
}

#[cfg(not(unix))]
fn acquire_loopback(lock_path: PathBuf) -> SingleInstanceGuard
{
    use std::io::Write;
    use std::net::{TcpListener, TcpStream};

    if let Ok(raw) = std::fs::read_to_string(&lock_path) {
        if let Some((port_str, token)) = raw.trim().split_once(':') {
            if let Ok(port) = port_str.parse::<u16>() {
                if let Ok(mut stream) = TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), HANDSHAKE_CONNECT_TIMEOUT) {
                    let _ = stream.set_nodelay(true);
                    let _ = stream.set_read_timeout(Some(HANDSHAKE_IO_TIMEOUT));
                    let _ = stream.set_write_timeout(Some(HANDSHAKE_IO_TIMEOUT));
                    if stream.write_all(format!("SHOW {token}\n").as_bytes()).is_ok() && stream.flush().is_ok() && read_protocol_line(&mut stream, 16).as_deref() == Some("OK") {
                        return SingleInstanceGuard::SecondaryActivated;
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
                    // Windows Winsock inherits non-blocking mode from the listening socket onto
                    // accepted sockets; switch back to blocking so `read_timeout` is honored.
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_nodelay(true);
                    let _ = stream.set_read_timeout(Some(HANDSHAKE_IO_TIMEOUT));
                    let _ = stream.set_write_timeout(Some(HANDSHAKE_IO_TIMEOUT));
                    if read_protocol_line(&mut stream, 128).as_deref() == Some(expected.as_str()) {
                        let _ = tx.send(());
                        let _ = stream.write_all(b"OK\n");
                        let _ = stream.flush();
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(ACCEPT_POLL_INTERVAL);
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
        let sock = dir.path().join("s.sock");
        let SingleInstanceGuard::Primary(primary) = acquire_or_activate_at(sock.clone()) else {
            panic!("first acquire must become primary");
        };
        assert!(!primary.try_recv_activate());

        let second = acquire_or_activate_at(sock);
        assert!(matches!(second, SingleInstanceGuard::SecondaryActivated));

        let mut received = false;
        for _ in 0..100 {
            if primary.try_recv_activate() {
                received = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(received, "primary instance must receive activation signal");
    }

    #[test]
    fn primary_listener_waits_for_delayed_secondary_handshake()
    {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let lock_path = dir.path().join("d.sock");
        let SingleInstanceGuard::Primary(primary) = acquire_or_activate_at(lock_path.clone()) else {
            panic!("first acquire must become primary");
        };

        // Connect first and intentionally pause longer than `ACCEPT_POLL_INTERVAL` so the
        // primary listener calls `accept()` and enters `read()` before bytes arrive. On macOS
        // and Windows, forgetting `stream.set_nonblocking(false)` fails here deterministically.
        #[cfg(unix)]
        {
            let mut stream = std::os::unix::net::UnixStream::connect(&lock_path).unwrap();
            let _ = stream.set_read_timeout(Some(HANDSHAKE_IO_TIMEOUT));
            std::thread::sleep(Duration::from_millis(80));
            stream.write_all(b"SHOW\n").unwrap();
            stream.flush().unwrap();
            assert_eq!(read_protocol_line(&mut stream, 16).as_deref(), Some("OK"));
        }
        #[cfg(not(unix))]
        {
            let raw = std::fs::read_to_string(&lock_path).unwrap();
            let (port_str, token) = raw.trim().split_once(':').unwrap();
            let port: u16 = port_str.parse().unwrap();
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            let _ = stream.set_nodelay(true);
            let _ = stream.set_read_timeout(Some(HANDSHAKE_IO_TIMEOUT));
            std::thread::sleep(Duration::from_millis(80));
            stream.write_all(format!("SHOW {token}\n").as_bytes()).unwrap();
            stream.flush().unwrap();
            assert_eq!(read_protocol_line(&mut stream, 16).as_deref(), Some("OK"));
        }

        let mut received = false;
        for _ in 0..100 {
            if primary.try_recv_activate() {
                received = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(received, "primary instance must receive delayed activation signal");
    }
}
