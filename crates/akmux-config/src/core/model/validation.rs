use super::ToolId;
use crate::core::error::{Error, Result};
use crate::core::redaction::redact_text;

pub fn validate_url(value: &str, require_https: bool) -> Result<()>
{
    if value.trim() != value || value.chars().any(char::is_control) {
        return Err(Error::invalid("URL must not contain leading/trailing whitespace or control characters".to_owned()));
    }
    let url = url::Url::parse(value).map_err(|error| Error::invalid(format!("invalid URL {}: {error}", redact_text(value))))?;
    match url.scheme() {
        "https" => {}
        "http" if !require_https => {}
        scheme => {
            return Err(Error::invalid(format!(
                "unsupported URL scheme {scheme}; expected https{}",
                if require_https { "" } else { " or http" }
            )))
        }
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::invalid("URL must not contain embedded credentials".to_owned()));
    }
    if url.host_str().is_none() {
        return Err(Error::invalid("URL must contain a host".to_owned()));
    }
    Ok(())
}

pub fn credential_ref(target_id: &str, tool: ToolId, profile_id: &str) -> String
{
    format!("credential://{}/{}/{}", slug(target_id), tool.key(), slug(profile_id))
}

pub fn validate_credential_ref(reference: &str) -> Result<()>
{
    let rest = reference
        .strip_prefix("credential://")
        .ok_or_else(|| Error::invalid("credential reference must start with credential://"))?;
    let parts: Vec<_> = rest.split('/').collect();
    if parts.len() != 3 || parts.iter().any(|part| part.is_empty() || part.contains(char::is_whitespace)) {
        return Err(Error::invalid(format!("invalid credential reference: {}", redact_text(reference))));
    }
    Ok(())
}

/// Turns a target/profile identifier into a directory and keyring-safe slug.
pub fn slug(value: &str) -> String
{
    let mut result = String::with_capacity(value.len());
    let mut last_dash = false;
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            result.push(ch);
            last_dash = false;
        } else if !last_dash {
            result.push('-');
            last_dash = true;
        }
    }
    let trimmed = result.trim_matches('-');
    if trimmed.is_empty() {
        let digest = crate::core::fingerprint::sha256_hex(value.as_bytes());
        format!("item-{}", &digest[..12])
    } else {
        trimmed.to_owned()
    }
}

pub fn now_rfc3339() -> String
{
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}
