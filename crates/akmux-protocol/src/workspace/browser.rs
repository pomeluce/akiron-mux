use serde::{Deserialize, Serialize};

/// On-demand standalone embedded Chromium (CEF) runtime status (`#9`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserRuntimeStatus
{
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub downloading: bool,
    #[serde(default)]
    pub progress_pct: u8,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub executable_path: Option<String>,
    /// `"managed_cef"` or `"override"`.
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    /// Resolved host default download directory (honoring XDG user-dirs / OS standard).
    #[serde(default)]
    pub default_download_dir: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UrlOpenTarget
{
    #[default]
    BuiltIn,
    System,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserSitePermission
{
    #[default]
    Ask,
    Allow,
    Block,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserSitePermissions
{
    #[serde(default)]
    pub camera: BrowserSitePermission,
    #[serde(default)]
    pub microphone: BrowserSitePermission,
    #[serde(default)]
    pub location: BrowserSitePermission,
    #[serde(default)]
    pub notifications: BrowserSitePermission,
    #[serde(default)]
    pub clipboard: BrowserSitePermission,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserExtensionEntry
{
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    pub path: String,
    #[serde(default)]
    pub source_url: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub options_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserPasswordEntry
{
    pub id: String,
    pub origin: String,
    pub username: String,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserContactEntry
{
    pub id: String,
    #[serde(default)]
    pub full_name: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub address: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserAgentPermissionMode
{
    #[default]
    LocalhostOnly,
    AskEveryTime,
    Allowlist,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserProfileDiskInfo
{
    pub scope_id: String,
    pub path: String,
    #[serde(default)]
    pub size_bytes: u64,
}

fn default_true() -> bool
{
    true
}

/// Validates a browser search engine URL template (must be `http(s)://...{query}...` with no whitespace/control chars).
pub fn validate_search_engine_template(raw: &str) -> bool
{
    let s = raw.trim();
    if s.is_empty() || s.len() > 512 || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://")) && s.contains("{query}")
}

/// Resolves user input in the Built-in Browser search/address bar into either a direct
/// `http(s)://` URL or a search engine query URL (`2b`).
///
/// Security invariant (`P0-3`): explicit non-http(s) URI schemes (`javascript:`, `file:`,
/// `data:`, `chrome:`, etc.) are returned verbatim (NOT rewritten into search queries) so
/// `BrowserManager`'s URL validator strictly rejects them without exfiltrating local URIs.
pub fn resolve_browser_target(raw: &str, search_engine_template: &str) -> String
{
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "about:blank".into();
    }
    let has_space = trimmed.chars().any(char::is_whitespace);

    if let Some(colon_pos) = trimmed.find(':') {
        let prefix = &trimmed[..colon_pos];
        let after_colon = &trimmed[colon_pos + 1..];
        let valid_scheme = !prefix.is_empty() && prefix.as_bytes()[0].is_ascii_alphabetic() && prefix.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
        if valid_scheme && !prefix.chars().any(|c| matches!(c, '/' | '?' | '#' | ' ')) {
            let lower_scheme = prefix.to_ascii_lowercase();
            if lower_scheme == "http" || lower_scheme == "https" {
                return format!("{lower_scheme}{}", &trimmed[colon_pos..]);
            }
            if lower_scheme == "about" {
                return format!("about{}", &trimmed[colon_pos..]);
            }
            let looks_like_port = !has_space
                && !after_colon.starts_with("//")
                && (lower_scheme == "localhost" || prefix.contains('.'))
                && after_colon
                    .split(['/', '?', '#'])
                    .next()
                    .is_some_and(|p| !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()));
            if !looks_like_port {
                return trimmed.to_owned();
            }
        }
    }

    if !has_space {
        let lower = trimmed.to_ascii_lowercase();
        let is_loopback =
            lower == "localhost" || lower.starts_with("localhost:") || lower.starts_with("localhost/") || lower.starts_with("127.0.0.1") || lower.starts_with("[::1]");
        if is_loopback {
            return format!("http://{trimmed}");
        }
        let host_part = trimmed.split(['/', '?', '#']).next().unwrap_or("");
        let host_no_port = host_part.split(':').next().unwrap_or(host_part);
        if host_no_port.contains('.') && !host_no_port.starts_with('.') && !host_no_port.ends_with('.') {
            return format!("https://{trimmed}");
        }
    }
    let tpl = if validate_search_engine_template(search_engine_template) {
        search_engine_template.trim()
    } else {
        "https://www.google.com/search?q={query}"
    };
    let encoded = percent_encode_query(trimmed);
    tpl.replace("{query}", &encoded)
}

fn percent_encode_query(input: &str) -> String
{
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            other => {
                out.push('%');
                out.push(char::from_digit(u32::from(other >> 4), 16).unwrap_or('0').to_ascii_uppercase());
                out.push(char::from_digit(u32::from(other & 0x0f), 16).unwrap_or('0').to_ascii_uppercase());
            }
        }
    }
    out
}

/// Strictly validates a browser preview origin as `http(s)://host[:port]` with no path, query, fragment, or userinfo (`ST-WS-06`).
pub fn validate_origin_url(raw: &str) -> bool
{
    let s = raw.trim();
    let rest = if let Some(r) = s.strip_prefix("http://") {
        r
    } else if let Some(r) = s.strip_prefix("https://") {
        r
    } else {
        return false;
    };
    if rest.is_empty() || rest.contains('/') || rest.contains('?') || rest.contains('#') || rest.contains('@') || rest.chars().any(char::is_whitespace) {
        return false;
    }
    let (host, port) = if let Some(after_bracket) = rest.strip_prefix('[') {
        let Some((ipv6, tail)) = after_bracket.split_once(']') else {
            return false;
        };
        if ipv6.is_empty() {
            return false;
        }
        if tail.is_empty() {
            (ipv6, None)
        } else if let Some(p) = tail.strip_prefix(':') {
            (ipv6, Some(p))
        } else {
            return false;
        }
    } else if let Some((h, p)) = rest.rsplit_once(':') {
        (h, Some(p))
    } else {
        (rest, None)
    };
    if host.is_empty() || host.starts_with('.') || host.ends_with('.') {
        return false;
    }
    if let Some(p) = port {
        if p.is_empty() || p.parse::<u16>().ok().filter(|&n| n > 0).is_none() {
            return false;
        }
    }
    true
}
