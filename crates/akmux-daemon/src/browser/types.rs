//! Browser domain errors, security policy, URL validation, and pure filesystem/string helpers.

use std::path::Path;
use std::time::Duration;

use akmux_protocol::*;
use thiserror::Error;

pub const DEFAULT_MAX_BROWSER_INSTANCES: usize = 3;
pub const DEFAULT_IDLE_TTL: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Error)]
pub enum BrowserError
{
    #[error("no managed Chromium (CEF) runtime installed on this Host; download it in Settings -> Browser")]
    ExecutableNotFound,
    #[error("built-in browser runtime is disabled; enable and download Embedded Chromium (CEF) in Settings -> Browser")]
    RuntimeDisabled,
    #[error("browser session `{0}` not found")]
    SessionNotFound(String),
    #[error("maximum concurrent browser instances ({0}) reached")]
    CapacityExceeded(usize),
    #[error("navigation blocked by security policy: {0}")]
    OriginBlocked(String),
    #[error("browser_eval requires explicit authorization")]
    EvalNotAuthorized,
    #[error("browser session is currently under human takeover")]
    HumanTakeoverActive,
    #[error("CDP protocol error: {0}")]
    Cdp(String),
    #[error("invalid parameter: {0}")]
    Invalid(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

pub type BrowserDiagnosticsTuple = (Vec<BrowserConsoleEntry>, Vec<String>, Option<String>, Option<String>, Option<String>);

pub type BrowserResult<T> = Result<T, BrowserError>;

/// Validates a browser URL for both RPC and MCP callers (allows only `http://`, `https://`, `about:blank`).
pub fn validate_browser_url(raw_url: &str) -> BrowserResult<String>
{
    let trimmed = raw_url.trim();
    if trimmed.is_empty() || trimmed == "about:blank" {
        return Ok("about:blank".into());
    }
    if trimmed.starts_with('-') || trimmed.chars().any(char::is_control) {
        return Err(BrowserError::OriginBlocked(format!("rejected unsafe URL `{trimmed}`")));
    }
    let parsed = url::Url::parse(trimmed).map_err(|e| BrowserError::Invalid(format!("invalid URL `{trimmed}`: {e}")))?;
    match parsed.scheme() {
        "http" | "https" => Ok(parsed.to_string()),
        scheme => Err(BrowserError::OriginBlocked(format!("unsupported URL scheme `{scheme}`"))),
    }
}

/// Security policy governing Agent-driven Browser MCP operations (`spec.md` §8.4, `#29`).
#[derive(Clone, Debug, Default)]
pub struct BrowserSecurityPolicy
{
    pub unattended: bool,
    pub allow_eval: bool,
    pub permission_mode: BrowserAgentPermissionMode,
    /// Full normalized origins (`scheme://host[:port]`, e.g. `https://preview.local.test`).
    pub allowed_origins: Vec<String>,
}

impl BrowserSecurityPolicy
{
    /// Enforces configured `BrowserAgentPermissionMode` (`LocalhostOnly` / `Allowlist` / `AskEveryTime`).
    pub fn check_navigation_allowed(&self, raw_url: &str) -> BrowserResult<()>
    {
        let validated = validate_browser_url(raw_url)?;
        if validated == "about:blank" {
            return Ok(());
        }
        let parsed = url::Url::parse(&validated).map_err(|e| BrowserError::Invalid(e.to_string()))?;
        let target_origin = parsed.origin().ascii_serialization().to_ascii_lowercase();
        let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
        let is_loopback = matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1" | "[::1]");

        match self.permission_mode {
            BrowserAgentPermissionMode::AskEveryTime => {
                return Err(BrowserError::OriginBlocked(format!(
                    "origin `{target_origin}` requires explicit approval (permission mode: ask_every_time)"
                )));
            }
            BrowserAgentPermissionMode::LocalhostOnly => {
                if is_loopback {
                    return Ok(());
                }
                return Err(BrowserError::OriginBlocked(format!(
                    "origin `{target_origin}` blocked: browser permission is restricted to localhost only"
                )));
            }
            BrowserAgentPermissionMode::Allowlist => {
                if is_loopback {
                    return Ok(());
                }
                if self.allowed_origins.iter().any(|allowed| {
                    url::Url::parse(allowed.trim())
                        .ok()
                        .is_some_and(|u| u.origin().ascii_serialization().to_ascii_lowercase() == target_origin)
                }) {
                    return Ok(());
                }
            }
        }
        if self.unattended {
            return Err(BrowserError::OriginBlocked(format!(
                "origin `{target_origin}` is outside unattended allowlist (approval required)"
            )));
        }
        Err(BrowserError::OriginBlocked(format!(
            "external origin `{target_origin}` requires explicit approval or preview allowlist"
        )))
    }
}

pub(super) fn fallback_title_from_url(url: &str) -> String
{
    if url == "about:blank" || url.trim().is_empty() {
        return "New Tab".into();
    }
    if let Ok(parsed) = url::Url::parse(url) {
        if let Some(host) = parsed.host_str() {
            if let Some(port) = parsed.port() {
                return format!("{host}:{port}");
            }
            return host.to_owned();
        }
    }
    url.to_owned()
}

pub(super) fn sanitize_scope_id(raw: &str) -> BrowserResult<String>
{
    let cleaned: String = raw.chars().filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_').collect();
    if cleaned.is_empty() {
        return Err(BrowserError::Invalid(format!("invalid browser scope_id: {raw}")));
    }
    Ok(cleaned)
}

pub(super) fn dir_size_bytes(path: &Path) -> u64
{
    let mut total = 0u64;
    let Ok(rd) = std::fs::read_dir(path) else {
        return 0;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if let Ok(m) = std::fs::symlink_metadata(&p) {
            if m.is_dir() {
                total = total.saturating_add(dir_size_bytes(&p));
            } else {
                total = total.saturating_add(m.len());
            }
        }
    }
    total
}
