//! GPUI keystroke to VT100/xterm control-byte encoder.

/// Maps a GPUI keystroke into VT100/xterm control bytes for PTY forwarding.
pub fn encode_terminal_key(key: &str, key_char: Option<&str>, ctrl: bool, alt: bool) -> Option<Vec<u8>>
{
    if ctrl && !alt && key.len() == 1 {
        let b = key.as_bytes()[0].to_ascii_lowercase();
        if b.is_ascii_lowercase() {
            return Some(vec![b - b'a' + 1]);
        }
        match b {
            b'[' => return Some(vec![0x1b]),
            b'\\' => return Some(vec![0x1c]),
            b']' => return Some(vec![0x1d]),
            _ => {}
        }
    }
    match key.to_ascii_lowercase().as_str() {
        "enter" | "return" => return Some(vec![b'\r']),
        "backspace" => return Some(vec![0x7f]),
        "tab" => return Some(vec![b'\t']),
        "escape" => return Some(vec![0x1b]),
        "up" => return Some(b"\x1b[A".to_vec()),
        "down" => return Some(b"\x1b[B".to_vec()),
        "right" => return Some(b"\x1b[C".to_vec()),
        "left" => return Some(b"\x1b[D".to_vec()),
        "home" => return Some(b"\x1b[H".to_vec()),
        "end" => return Some(b"\x1b[F".to_vec()),
        "delete" => return Some(b"\x1b[3~".to_vec()),
        "pageup" => return Some(b"\x1b[5~".to_vec()),
        "pagedown" => return Some(b"\x1b[6~".to_vec()),
        "space" => return Some(vec![b' ']),
        _ => {}
    }
    if let Some(ch) = key_char {
        if !ch.is_empty() && !ch.chars().all(|c| c.is_control()) {
            let mut out = Vec::new();
            if alt {
                out.push(0x1b);
            }
            out.extend_from_slice(ch.as_bytes());
            return Some(out);
        }
    }
    None
}
