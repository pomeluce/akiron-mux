//! Strict Chromium/extension/proxy validators, extension manifest parsing, and CDP keyboard event synthesis.

use std::path::{Path, PathBuf};

use akmux_protocol::{RpcError, RpcErrorCode};
use serde_json::{json, Value};

use super::ExtensionManifestMeta;

/// Strictly validates a user-configured Chromium binary path (`P0-2`):
/// must canonicalize to an existing regular file whose basename matches an allowlisted Chromium/Chrome/Edge/Brave binary.
pub fn validate_chromium_executable_path(raw: &str) -> Result<PathBuf, RpcError>
{
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, "invalid Chromium executable path"));
    }
    let canon = crate::storage::canonicalize_clean(Path::new(trimmed))
        .map_err(|e| RpcError::new(RpcErrorCode::InvalidRequest, format!("Chromium binary `{trimmed}` not accessible: {e}")))?;
    if !canon.is_file() {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, format!("Chromium path `{trimmed}` is not a file")));
    }
    let fname = canon.file_name().and_then(|s| s.to_str()).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
    let allowed = matches!(
        fname.as_str(),
        "chromium"
            | "chromium-browser"
            | "google-chrome"
            | "google-chrome-stable"
            | "google-chrome-beta"
            | "google-chrome-unstable"
            | "chrome"
            | "chrome.exe"
            | "google chrome"
            | "msedge"
            | "msedge.exe"
            | "microsoft-edge"
            | "microsoft-edge-stable"
            | "brave"
            | "brave-browser"
            | "brave.exe"
            | "chrome-headless-shell"
            | "headless_shell"
    ) || fname.starts_with(".chromium")
        || fname.starts_with("chromium-");
    if !allowed {
        return Err(RpcError::new(RpcErrorCode::Unauthorized, format!("refusing non-Chromium executable override `{fname}`")));
    }
    Ok(canon)
}

/// Strictly validates an unpacked browser extension directory (`P0-2`):
/// rejects commas (which split Chromium's `--load-extension` flag), control chars, and `..`,
/// canonicalizes, and requires a real `manifest.json` file inside the directory.
pub fn validate_extension_dir(raw: &str) -> Result<PathBuf, RpcError>
{
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains(',') || trimmed.chars().any(char::is_control) {
        return Err(RpcError::new(
            RpcErrorCode::InvalidRequest,
            "extension directory must not be empty or contain commas/control characters",
        ));
    }
    for comp in Path::new(trimmed).components() {
        if matches!(comp, std::path::Component::ParentDir) {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "extension directory must not contain `..`"));
        }
    }
    let canon = crate::storage::canonicalize_clean(Path::new(trimmed))
        .map_err(|e| RpcError::new(RpcErrorCode::InvalidRequest, format!("extension directory `{trimmed}` not accessible: {e}")))?;
    if !canon.is_dir() || !canon.join("manifest.json").is_file() {
        return Err(RpcError::new(
            RpcErrorCode::InvalidRequest,
            format!("extension directory `{trimmed}` must be a directory containing manifest.json"),
        ));
    }
    let canon_str = canon
        .to_str()
        .ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "extension directory path must be valid UTF-8"))?;
    if canon_str.contains(',') {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, "canonical extension path cannot contain commas"));
    }
    Ok(canon)
}

pub(crate) fn ensure_private_dir(path: &Path) -> std::io::Result<()>
{
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// Strictly validates a single Chromium `--proxy-server` URL, preventing multi-rule `;` / `,` injection.
pub fn validate_browser_proxy_url(raw: &str) -> bool
{
    let s = raw.trim();
    if s.is_empty() || s.len() > 256 || s.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, ';' | ',' | '=')) {
        return false;
    }
    let Ok(parsed) = url::Url::parse(s) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https" | "socks5" | "socks5h") {
        return false;
    }
    parsed.host_str().is_some_and(|h| !h.is_empty()) && parsed.query().is_none() && parsed.fragment().is_none() && (parsed.path().is_empty() || parsed.path() == "/")
}

pub fn extract_chrome_web_store_id(raw: &str) -> Option<String>
{
    let s = raw.trim();
    let is_cws_id = |cand: &str| cand.len() == 32 && cand.bytes().all(|b| (b'a'..=b'p').contains(&b));
    if is_cws_id(s) {
        return Some(s.to_owned());
    }
    if let Ok(parsed) = url::Url::parse(s) {
        let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
        if host.contains("chromewebstore.google.com") || host.contains("chrome.google.com") {
            if let Some(segs) = parsed.path_segments() {
                for seg in segs {
                    let lower = seg.to_ascii_lowercase();
                    if is_cws_id(&lower) {
                        return Some(lower);
                    }
                }
            }
        }
    }
    None
}

pub(crate) fn find_extension_manifest_dir(root: &Path) -> Option<PathBuf>
{
    if root.join("manifest.json").is_file() {
        return Some(root.to_path_buf());
    }
    let rd = std::fs::read_dir(root).ok()?;
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() && p.join("manifest.json").is_file() {
            return Some(p);
        }
    }
    None
}

fn resolve_extension_i18n_msg(dir: &Path, raw: &str) -> String
{
    let trimmed = raw.trim();
    if !trimmed.starts_with("__MSG_") {
        return trimmed.to_owned();
    }
    let msg_key = trimmed.trim_start_matches("__MSG_").trim_end_matches("__");
    for loc in ["zh_CN", "en", "en_US"] {
        if let Ok(mraw) = std::fs::read_to_string(dir.join("_locales").join(loc).join("messages.json")) {
            if let Ok(mval) = serde_json::from_str::<Value>(&mraw) {
                if let Some(resolved) = mval
                    .as_object()
                    .and_then(|o| o.iter().find(|(k, _)| k.eq_ignore_ascii_case(msg_key)))
                    .and_then(|(_, v)| v.get("message").and_then(Value::as_str))
                {
                    return resolved.trim().to_owned();
                }
            }
        }
    }
    trimmed.to_owned()
}

pub(crate) fn read_extension_manifest_meta(dir: &Path) -> Option<ExtensionManifestMeta>
{
    let raw = std::fs::read_to_string(dir.join("manifest.json")).ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    let mut name = resolve_extension_i18n_msg(dir, val.get("name").and_then(Value::as_str).unwrap_or(""));
    let version = val.get("version").and_then(Value::as_str).unwrap_or("1.0").trim().to_owned();
    if name.is_empty() || name.starts_with("__MSG_") {
        name = dir.file_name().and_then(|s| s.to_str()).unwrap_or("Extension").to_owned();
    }
    let description = val
        .get("description")
        .and_then(Value::as_str)
        .map(|s| resolve_extension_i18n_msg(dir, s))
        .filter(|s| !s.is_empty() && !s.starts_with("__MSG_"));
    let options_page = val
        .get("options_page")
        .and_then(Value::as_str)
        .or_else(|| val.pointer("/options_ui/page").and_then(Value::as_str))
        .map(|s| s.trim().trim_start_matches('/').to_owned())
        .filter(|s| !s.is_empty() && !s.contains("..") && !s.chars().any(char::is_control));
    Some(ExtensionManifestMeta {
        name,
        version,
        description,
        options_page,
    })
}

/// Constructs valid Chromium CDP `Input.dispatchKeyEvent` payloads without ever emitting `"text": null` (`#6`).
pub(crate) fn build_cdp_key_events(key: &str, text: Option<&str>) -> Vec<Value>
{
    let (cdp_key, code, vk, enter_char): (&str, &str, u32, bool) = match key {
        "Enter" | "Return" => ("Enter", "Enter", 13, true),
        "Backspace" => ("Backspace", "Backspace", 8, false),
        "Delete" => ("Delete", "Delete", 46, false),
        "Tab" => ("Tab", "Tab", 9, false),
        "Escape" => ("Escape", "Escape", 27, false),
        "ArrowUp" => ("ArrowUp", "ArrowUp", 38, false),
        "ArrowDown" => ("ArrowDown", "ArrowDown", 40, false),
        "ArrowLeft" => ("ArrowLeft", "ArrowLeft", 37, false),
        "ArrowRight" => ("ArrowRight", "ArrowRight", 39, false),
        "Home" => ("Home", "Home", 36, false),
        "End" => ("End", "End", 35, false),
        "PageUp" => ("PageUp", "PageUp", 33, false),
        "PageDown" => ("PageDown", "PageDown", 34, false),
        " " | "Space" => (" ", "Space", 32, false),
        other => (other, other, 0, false),
    };

    let clean_text = text.filter(|t| !t.is_empty());
    let mut events = Vec::with_capacity(3);

    if enter_char {
        events.push(json!({
            "type": "rawKeyDown",
            "key": cdp_key,
            "code": code,
            "windowsVirtualKeyCode": vk,
            "nativeVirtualKeyCode": vk,
        }));
        events.push(json!({
            "type": "char",
            "key": cdp_key,
            "code": code,
            "text": "\r",
            "unmodifiedText": "\r",
            "windowsVirtualKeyCode": vk,
            "nativeVirtualKeyCode": vk,
        }));
        events.push(json!({
            "type": "keyUp",
            "key": cdp_key,
            "code": code,
            "windowsVirtualKeyCode": vk,
            "nativeVirtualKeyCode": vk,
        }));
        return events;
    }

    if let Some(txt) = clean_text {
        let mut down = serde_json::Map::new();
        down.insert("type".into(), json!("keyDown"));
        down.insert("key".into(), json!(cdp_key));
        down.insert("text".into(), json!(txt));
        down.insert("unmodifiedText".into(), json!(txt));
        if vk != 0 {
            down.insert("code".into(), json!(code));
            down.insert("windowsVirtualKeyCode".into(), json!(vk));
            down.insert("nativeVirtualKeyCode".into(), json!(vk));
        }
        events.push(Value::Object(down));
    } else {
        let mut down = serde_json::Map::new();
        down.insert("type".into(), json!("rawKeyDown"));
        down.insert("key".into(), json!(cdp_key));
        if vk != 0 {
            down.insert("code".into(), json!(code));
            down.insert("windowsVirtualKeyCode".into(), json!(vk));
            down.insert("nativeVirtualKeyCode".into(), json!(vk));
        }
        events.push(Value::Object(down));
    }

    let mut up = serde_json::Map::new();
    up.insert("type".into(), json!("keyUp"));
    up.insert("key".into(), json!(cdp_key));
    if vk != 0 {
        up.insert("code".into(), json!(code));
        up.insert("windowsVirtualKeyCode".into(), json!(vk));
        up.insert("nativeVirtualKeyCode".into(), json!(vk));
    }
    events.push(Value::Object(up));
    events
}
