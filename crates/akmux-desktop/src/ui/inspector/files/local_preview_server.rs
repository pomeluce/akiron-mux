//! Scoped loopback-only HTTP file preview server for 1-click high-fidelity PDF/HTML viewing
//! in the built-in Chromium (CEF) browser without relaxing `file://` URL restrictions (`#28`).

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use sha2::{Digest, Sha256};

const MAX_REGISTERED_PREVIEWS: usize = 16;

struct PreviewEntry
{
    path: PathBuf,
    content_type: &'static str,
}

struct ServerHandle
{
    port: u16,
    entries: Arc<Mutex<HashMap<String, PreviewEntry>>>,
    order: Mutex<VecDeque<String>>,
}

fn preview_server() -> Option<&'static ServerHandle>
{
    static SERVER: OnceLock<Option<ServerHandle>> = OnceLock::new();
    SERVER
        .get_or_init(|| {
            let listener = TcpListener::bind("127.0.0.1:0").ok()?;
            let port = listener.local_addr().ok()?.port();
            let entries: Arc<Mutex<HashMap<String, PreviewEntry>>> = Arc::new(Mutex::new(HashMap::new()));
            let entries_bg = entries.clone();
            std::thread::Builder::new()
                .name("akmux-local-preview".into())
                .spawn(move || {
                    for stream in listener.incoming().flatten() {
                        let map = entries_bg.clone();
                        let _ = std::thread::Builder::new().name("akmux-preview-conn".into()).spawn(move || handle_connection(stream, &map));
                    }
                })
                .ok()?;
            Some(ServerHandle {
                port,
                entries,
                order: Mutex::new(VecDeque::new()),
            })
        })
        .as_ref()
}

fn handle_connection(mut stream: TcpStream, entries: &Mutex<HashMap<String, PreviewEntry>>)
{
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(15)));
    let mut req_bytes = Vec::with_capacity(512);
    let mut chunk = [0u8; 1024];
    while req_bytes.len() < 8192 {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                req_bytes.extend_from_slice(&chunk[..n]);
                if req_bytes.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    if req_bytes.is_empty() {
        return;
    }
    let req = String::from_utf8_lossy(&req_bytes);
    let Some(first_line) = req.lines().next() else { return };
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    if method != "GET" && method != "HEAD" {
        let _ = stream.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        let _ = stream.flush();
        let _ = stream.shutdown(std::net::Shutdown::Write);
        return;
    }
    let path_only = target.split('?').next().unwrap_or(target);
    let token = path_only.strip_prefix("/preview/").and_then(|rest| rest.split('/').next()).unwrap_or("");
    let lookup = entries.lock().ok().and_then(|g| g.get(token).map(|e| (e.path.clone(), e.content_type)));
    let Some((file_path, content_type)) = lookup else {
        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        let _ = stream.flush();
        let _ = stream.shutdown(std::net::Shutdown::Write);
        return;
    };
    let Ok(bytes) = std::fs::read(&file_path) else {
        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        let _ = stream.flush();
        let _ = stream.shutdown(std::net::Shutdown::Write);
        return;
    };
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    if stream.write_all(header.as_bytes()).is_ok() && method == "GET" {
        let _ = stream.write_all(&bytes);
    }
    let _ = stream.flush();
    let _ = stream.shutdown(std::net::Shutdown::Write);
}

/// Registers a single local PDF or HTML file on the scoped loopback server and returns its `http://127.0.0.1` URL.
pub(super) fn register_local_preview_file(path_str: &str) -> Option<String>
{
    let path = Path::new(path_str);
    if !path.is_file() {
        return None;
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let content_type = match ext.as_str() {
        "pdf" => "application/pdf",
        "html" | "htm" | "xhtml" => "text/html; charset=utf-8",
        _ => return None,
    };
    let srv = preview_server()?;
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let mut hasher = Sha256::new();
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(seq.to_le_bytes());
    hasher.update(chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0).to_le_bytes());
    hasher.update(path_str.as_bytes());
    let digest = hasher.finalize();
    let token: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();

    if let (Ok(mut map), Ok(mut order)) = (srv.entries.lock(), srv.order.lock()) {
        map.insert(
            token.clone(),
            PreviewEntry {
                path: path.to_path_buf(),
                content_type,
            },
        );
        order.push_back(token.clone());
        while order.len() > MAX_REGISTERED_PREVIEWS {
            if let Some(old) = order.pop_front() {
                map.remove(&old);
            }
        }
    }

    let raw_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("preview");
    let safe_name: String = raw_name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .collect();
    Some(format!("http://127.0.0.1:{}/preview/{token}/{safe_name}", srv.port))
}

#[cfg(test)]
mod tests
{
    use std::io::{Read, Write};
    use std::net::TcpStream;

    use super::register_local_preview_file;

    #[test]
    fn loopback_preview_serves_registered_html_and_rejects_wrong_token()
    {
        let dir = tempfile::tempdir().expect("tempdir");
        let html_path = dir.path().join("report.html");
        std::fs::write(&html_path, "<h1>Hi</h1>").expect("write html");

        let url = register_local_preview_file(&html_path.to_string_lossy()).expect("register");
        let parsed = url::Url::parse(&url).expect("url");
        let addr = format!("127.0.0.1:{}", parsed.port().unwrap());

        let mut ok_stream = TcpStream::connect(&addr).expect("connect");
        write!(ok_stream, "GET {} HTTP/1.1\r\nHost: localhost\r\n\r\n", parsed.path()).unwrap();
        let mut resp = String::new();
        ok_stream.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        assert!(resp.contains("text/html; charset=utf-8"));
        assert!(resp.contains("<h1>Hi</h1>"));

        let mut bad_stream = TcpStream::connect(&addr).expect("connect bad");
        bad_stream.write_all(b"GET /preview/wrongtoken/report.html HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
        let mut bad_resp = String::new();
        bad_stream.read_to_string(&mut bad_resp).unwrap();
        assert!(bad_resp.starts_with("HTTP/1.1 404 Not Found"));
    }
}
