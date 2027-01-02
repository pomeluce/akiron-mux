//! Loopback JSON-lines control socket server and IPC command dispatch.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::raw::c_int;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use serde_json::{json, Value};

use crate::handlers::SharedHostState;
use crate::input;
use crate::loader::CefApi;
use crate::session;

const MAX_CONTROL_LINE_BYTES: usize = 1024 * 1024;
const CONTROL_CHANNEL_CAPACITY: usize = 128;

pub struct PendingControlRequest
{
    pub payload: Value,
    pub reply_tx: mpsc::Sender<Value>,
}

pub struct ControlServer
{
    pub port: u16,
    pub rx: mpsc::Receiver<PendingControlRequest>,
}

impl ControlServer
{
    pub fn bind(shutdown_flag: Arc<AtomicBool>) -> std::io::Result<Self>
    {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
        let (cmd_tx, cmd_rx) = mpsc::sync_channel::<PendingControlRequest>(CONTROL_CHANNEL_CAPACITY);
        let active_conns = Arc::new(AtomicUsize::new(0));

        std::thread::spawn(move || {
            for conn in listener.incoming() {
                if shutdown_flag.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = conn else { continue };
                let _ = stream.set_nodelay(true);
                let tx = cmd_tx.clone();
                let stop = shutdown_flag.clone();
                let conns = active_conns.clone();
                conns.fetch_add(1, Ordering::SeqCst);
                std::thread::spawn(move || {
                    let Ok(mut writer) = stream.try_clone() else {
                        conns.fetch_sub(1, Ordering::SeqCst);
                        return;
                    };
                    let mut reader = BufReader::new(stream);
                    let mut saw_valid_command = false;
                    loop {
                        if stop.load(Ordering::SeqCst) {
                            break;
                        }
                        let mut buf = Vec::new();
                        let read_res = reader.by_ref().take((MAX_CONTROL_LINE_BYTES + 1) as u64).read_until(b'\n', &mut buf);
                        let Ok(n) = read_res else { break };
                        if n == 0 {
                            break;
                        }
                        if buf.len() > MAX_CONTROL_LINE_BYTES {
                            let _ = writeln!(writer, "{}", json!({ "ok": false, "error": "control command exceeds 1 MiB limit" }));
                            let _ = writer.flush();
                            break;
                        }
                        let line = String::from_utf8_lossy(&buf);
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let payload: Value = match serde_json::from_str(trimmed) {
                            Ok(v) => {
                                saw_valid_command = true;
                                v
                            }
                            Err(e) => {
                                let _ = writeln!(writer, "{}", json!({ "ok": false, "error": format!("invalid json: {e}") }));
                                let _ = writer.flush();
                                continue;
                            }
                        };
                        let (rtx, rrx) = mpsc::channel();
                        if tx.send(PendingControlRequest { payload, reply_tx: rtx }).is_err() {
                            break;
                        }
                        let resp = rrx
                            .recv_timeout(Duration::from_secs(8))
                            .unwrap_or_else(|_| json!({ "ok": false, "error": "CEF main thread timed out" }));
                        if writeln!(writer, "{resp}").is_err() || writer.flush().is_err() {
                            break;
                        }
                    }
                    // Shut down CEF cleanly only when the last active parent control client disconnects
                    // (a stray empty probe connecting while parent is alive cannot kill the host, `L7`).
                    let remaining = conns.fetch_sub(1, Ordering::SeqCst).saturating_sub(1);
                    if remaining == 0 && saw_valid_command {
                        stop.store(true, Ordering::SeqCst);
                    }
                });
            }
        });

        Ok(Self { port, rx: cmd_rx })
    }
}

pub fn handle_control_command(api: &Arc<CefApi>, state: &Arc<SharedHostState>, cmd: &Value, chrome_win_seq: &mut u64, shutdown_flag: &Arc<AtomicBool>) -> Value
{
    let op = cmd.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "navigate" => {
            let tab_id = cmd.get("tab_id").and_then(Value::as_str);
            let url = cmd.get("url").and_then(Value::as_str).unwrap_or("about:blank");
            session::navigate_active_or_tab(api, state, tab_id, url);
            json!({ "ok": true })
        }
        "new_tab" => {
            let tab_id = cmd.get("tab_id").and_then(Value::as_str).unwrap_or("tab-new");
            let url = cmd.get("url").and_then(Value::as_str).unwrap_or("about:blank");
            session::open_tab(api, state, tab_id, url);
            json!({ "ok": true })
        }
        "select_tab" => {
            let tab_id = cmd.get("tab_id").and_then(Value::as_str).unwrap_or("tab-1");
            session::select_tab(state, tab_id);
            json!({ "ok": true })
        }
        "close_tab" => {
            let tab_id = cmd.get("tab_id").and_then(Value::as_str).unwrap_or("");
            let next_id = cmd.get("next_tab_id").and_then(Value::as_str);
            session::close_tab(state, tab_id, next_id);
            json!({ "ok": true })
        }
        "go_back" => {
            session::go_back(state, cmd.get("tab_id").and_then(Value::as_str));
            json!({ "ok": true })
        }
        "go_forward" => {
            session::go_forward(state, cmd.get("tab_id").and_then(Value::as_str));
            json!({ "ok": true })
        }
        "reload" => {
            session::reload(state, cmd.get("tab_id").and_then(Value::as_str));
            json!({ "ok": true })
        }
        "resize" => {
            let w = cmd.get("width").and_then(Value::as_u64).unwrap_or(960).clamp(320, 2560) as u32;
            let h = cmd.get("height").and_then(Value::as_u64).unwrap_or(760).clamp(240, 2160) as u32;
            session::resize_viewport(state, w, h);
            json!({ "ok": true })
        }
        "mouse_click" => {
            let x = cmd.get("x").and_then(Value::as_f64).unwrap_or(0.0).round() as c_int;
            let y = cmd.get("y").and_then(Value::as_f64).unwrap_or(0.0).round() as c_int;
            let button = cmd.get("button").and_then(Value::as_str).unwrap_or("left");
            input::send_mouse_click(state, x, y, button);
            json!({ "ok": true })
        }
        "mouse_move" => {
            let x = cmd.get("x").and_then(Value::as_f64).unwrap_or(0.0).round() as c_int;
            let y = cmd.get("y").and_then(Value::as_f64).unwrap_or(0.0).round() as c_int;
            input::send_mouse_move(state, x, y);
            json!({ "ok": true })
        }
        "mouse_wheel" => {
            let x = cmd.get("x").and_then(Value::as_f64).unwrap_or(0.0).round() as c_int;
            let y = cmd.get("y").and_then(Value::as_f64).unwrap_or(0.0).round() as c_int;
            let dx = cmd.get("delta_x").and_then(Value::as_f64).unwrap_or(0.0).round() as c_int;
            // CEF wheel deltaY uses positive = scroll up (opposite of browser deltaY).
            let dy = -(cmd.get("delta_y").and_then(Value::as_f64).unwrap_or(0.0).round() as c_int);
            input::send_mouse_wheel(state, x, y, dx, dy);
            json!({ "ok": true })
        }
        "key_down" => {
            let key = cmd.get("key").and_then(Value::as_str).unwrap_or("");
            let text = cmd.get("text").and_then(Value::as_str);
            input::send_key_down(state, key, text);
            json!({ "ok": true })
        }
        "insert_text" => {
            let text = cmd.get("text").and_then(Value::as_str).unwrap_or("");
            input::commit_ime_text(api, state, text);
            json!({ "ok": true })
        }
        "set_zoom" => {
            let factor = cmd.get("zoom_factor").and_then(Value::as_f64).unwrap_or(1.0).clamp(0.5, 2.5);
            session::set_zoom_factor(state, factor);
            json!({ "ok": true })
        }
        "open_chrome_window" => {
            let url = cmd.get("url").and_then(Value::as_str).unwrap_or("chrome://settings");
            let win_id = format!("chrome-win-{}", *chrome_win_seq);
            *chrome_win_seq += 1;
            session::create_chrome_window(api, state, &win_id, url);
            json!({ "ok": true })
        }
        "list_tabs" => {
            let list: Vec<Value> = session::list_osr_tabs(state)
                .into_iter()
                .map(|s| {
                    json!({
                        "tab_id": s.tab_id,
                        "url": s.url,
                        "title": s.title,
                        "active": s.active,
                    })
                })
                .collect();
            json!({ "ok": true, "tabs": list })
        }
        "shutdown" => {
            shutdown_flag.store(true, Ordering::SeqCst);
            json!({ "ok": true })
        }
        other => json!({ "ok": false, "error": format!("unknown CEF control op `{other}`") }),
    }
}

#[cfg(test)]
mod tests
{
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpStream;

    use super::*;

    #[test]
    fn control_server_handles_invalid_json_roundtrips_valid_commands_and_shuts_down_on_disconnect()
    {
        let shutdown = Arc::new(AtomicBool::new(false));
        let server = ControlServer::bind(shutdown.clone()).unwrap();
        assert_ne!(server.port, 0);

        let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());

        // 1. Malformed JSON returns structured error without dropping connection.
        writeln!(stream, "{{not-json").unwrap();
        stream.flush().unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let err_val: Value = serde_json::from_str(line.trim()).unwrap();
        assert_eq!(err_val["ok"], false);
        assert!(err_val["error"].as_str().unwrap_or("").contains("invalid json"));

        // 2. Valid JSON command forwards through channel and returns handler reply.
        let handle = std::thread::spawn(move || {
            let req = server.rx.recv_timeout(Duration::from_secs(2)).unwrap();
            assert_eq!(req.payload["op"], "list_tabs");
            let _ = req.reply_tx.send(json!({ "ok": true, "tabs": [] }));
        });
        writeln!(stream, r#"{{"op":"list_tabs"}}"#).unwrap();
        stream.flush().unwrap();
        line.clear();
        reader.read_line(&mut line).unwrap();
        let ok_val: Value = serde_json::from_str(line.trim()).unwrap();
        assert_eq!(ok_val["ok"], true);
        handle.join().unwrap();

        // 3. Disconnecting parent client flips shutdown_flag so zero orphan CEF processes linger.
        drop(reader);
        drop(stream);
        for _ in 0..200 {
            if shutdown.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(shutdown.load(Ordering::SeqCst));
    }
}
