mod paths;

#[cfg(test)]
mod tests;

pub use paths::{redact_path, redact_user_segments_in_text};

const MASK: &str = "••••••••";
const SENSITIVE_KEYS: [&str; 19] = [
    "apikey",
    "api_key",
    "api-key",
    "authorization",
    "auth_token",
    "anthropic_auth_token",
    "anthropic_api_key",
    "agy_llm_gateway_api_key",
    "openai_api_key",
    "gemini_api_key",
    "google_api_key",
    "x-api-key",
    "x-goog-api-key",
    "x_api_key",
    "password",
    "secret",
    "access_token",
    "refresh_token",
    "id_token",
];

/// Removes credential-shaped material from text that may be logged or shown in
/// a diagnostic export.
///
/// This is a best-effort filter; the primary defense is never passing secrets
/// to these APIs in the first place.
pub fn redact_text(input: &str) -> String
{
    let mut output = String::with_capacity(input.len());
    for line in input.split_inclusive('\n') {
        output.push_str(&redact_line(line));
    }
    output
}

fn redact_line(line: &str) -> String
{
    let mut result = line.to_owned();

    // Authorization headers and common API key prefixes first, so a header
    // value is masked as a whole rather than only up to its first space.
    result = redact_after_header(&result, "Bearer");
    result = redact_after_header(&result, "Basic");
    result = redact_after_header(&result, "x-goog-api-key:");
    result = redact_after_header(&result, "x-api-key:");
    result = redact_url_credentials(&result);
    result = redact_api_key_assignments(&result, "AGY_LLM_GATEWAY_API_KEY=");
    result = redact_api_key_assignments(&result, "ANTHROPIC_AUTH_TOKEN=");
    result = redact_api_key_assignments(&result, "ANTHROPIC_API_KEY=");
    result = redact_api_key_assignments(&result, "OPENAI_API_KEY=");
    result = redact_api_key_assignments(&result, "GEMINI_API_KEY=");
    result = redact_api_key_assignments(&result, "GOOGLE_API_KEY=");
    result = redact_prefixed_tokens(&result);

    // JSON / TOML style values for known sensitive keys + suffix-matched keys (`_secret`, `_token`, `_password`, `_api_key`).
    for key in SENSITIVE_KEYS {
        result = redact_keyed_value(&result, key);
    }
    result = redact_suffix_keyed_values(&result);
    result = redact_jwt_tokens(&result);

    result = redact_long_tokens(&result);
    result
}

fn redact_keyed_value(line: &str, key: &str) -> String
{
    let lower = line.to_ascii_lowercase();
    let mut output = String::with_capacity(line.len());
    let mut cursor = 0;
    let mut search = 0;
    while let Some(relative) = lower[search..].find(key) {
        let start = search + relative;
        let after_key = start + key.len();
        let before_ok = start == 0 || !line[..start].chars().next_back().is_some_and(is_identifier_char);
        let after_ok = !line[after_key..].chars().next().is_some_and(is_identifier_char);
        let value_range = if before_ok && after_ok { keyed_value_range(line, after_key) } else { None };
        if let Some((value_start, value_end)) = value_range {
            if value_start >= cursor {
                output.push_str(&line[cursor..value_start]);
                output.push_str(MASK);
                cursor = value_end;
                search = value_end;
                continue;
            }
        }
        search = after_key;
    }
    output.push_str(&line[cursor..]);
    output
}

fn is_identifier_char(ch: char) -> bool
{
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'
}

fn keyed_value_range(line: &str, after_key: usize) -> Option<(usize, usize)>
{
    let remaining = &line[after_key..];
    let separator = remaining.find([':', '='])?;
    if !remaining[..separator].chars().all(|ch| ch.is_ascii_whitespace() || ch == '"' || ch == '\'') {
        return None;
    }
    let raw_start = after_key + separator + 1;
    let value_start = raw_start
        + line[raw_start..]
            .char_indices()
            .find(|(_, ch)| !ch.is_whitespace())
            .map(|(offset, _)| offset)
            .unwrap_or(line.len() - raw_start);
    if value_start >= line.len() {
        return None;
    }
    match line[value_start..].chars().next() {
        Some(quote @ ('"' | '\'')) => {
            let content_start = value_start + quote.len_utf8();
            let mut escaped = false;
            for (offset, ch) in line[content_start..].char_indices() {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == quote {
                    let end = content_start + offset;
                    return (end > content_start).then_some((content_start, end));
                }
            }
            // Unterminated quoted value (for example truncated command stderr): redact through end of line.
            let end = line[content_start..].find(['\r', '\n']).map(|offset| content_start + offset).unwrap_or(line.len());
            (end > content_start).then_some((content_start, end))
        }
        Some(_) => {
            let end = line[value_start..]
                .find(|ch: char| ch.is_whitespace() || matches!(ch, ',' | ';' | '}' | ']' | '\n'))
                .map(|offset| value_start + offset)
                .unwrap_or(line.len());
            (end > value_start).then_some((value_start, end))
        }
        None => None,
    }
}

fn redact_after_header(line: &str, prefix: &str) -> String
{
    let lower = line.to_ascii_lowercase();
    let prefix_lower = prefix.to_ascii_lowercase();
    let mut output = String::with_capacity(line.len());
    let mut cursor = 0;
    let mut search = 0;
    while let Some(relative) = lower[search..].find(&prefix_lower) {
        let match_start = search + relative;
        let before_ok = match_start == 0 || !line[..match_start].chars().next_back().is_some_and(is_identifier_char);
        let after_prefix = match_start + prefix.len();
        if !before_ok {
            search = after_prefix;
            continue;
        }
        let ws_len = line[after_prefix..]
            .char_indices()
            .take_while(|(_, ch)| *ch == ' ' || *ch == '\t')
            .last()
            .map(|(offset, ch)| offset + ch.len_utf8())
            .unwrap_or(0);
        if !prefix.ends_with(':') && ws_len == 0 {
            search = after_prefix;
            continue;
        }
        let mut start = after_prefix + ws_len;
        if let Some(quote @ ('"' | '\'')) = line[start..].chars().next() {
            start += quote.len_utf8();
        }
        let end = line[start..]
            .find(|ch: char| ch.is_whitespace() || matches!(ch, '"' | '\'' | ',' | '}' | ']' | ';'))
            .map(|offset| start + offset)
            .unwrap_or(line.len());
        if end > start && start >= cursor {
            output.push_str(&line[cursor..start]);
            output.push_str(MASK);
            cursor = end;
            search = end;
        } else {
            search = after_prefix;
        }
    }
    output.push_str(&line[cursor..]);
    output
}

fn redact_url_credentials(line: &str) -> String
{
    let mut output = String::with_capacity(line.len());
    let mut cursor = 0;
    let mut search = 0;
    while let Some(relative) = line[search..].find("://") {
        let auth_start = search + relative + 3;
        let authority_end = line[auth_start..]
            .find(|ch: char| ch.is_whitespace() || matches!(ch, '/' | '?' | '#' | '"' | '\'' | ',' | ';'))
            .map(|offset| auth_start + offset)
            .unwrap_or(line.len());
        if let Some(at_rel) = line[auth_start..authority_end].rfind('@') {
            let at_pos = auth_start + at_rel;
            if at_pos > auth_start && auth_start >= cursor {
                output.push_str(&line[cursor..auth_start]);
                output.push_str(MASK);
                cursor = at_pos;
                search = at_pos + 1;
                continue;
            }
        }
        search = auth_start;
    }
    output.push_str(&line[cursor..]);
    output
}

fn redact_api_key_assignments(line: &str, marker: &str) -> String
{
    let mut output = String::with_capacity(line.len());
    let mut cursor = 0;
    let mut search = 0;
    while let Some(relative) = line[search..].find(marker) {
        let mut start = search + relative + marker.len();
        if let Some(quote @ ('"' | '\'')) = line[start..].chars().next() {
            start += quote.len_utf8();
        }
        let end = line[start..]
            .find(|ch: char| ch.is_whitespace() || matches!(ch, '"' | '\'' | ';' | '\n'))
            .map(|offset| start + offset)
            .unwrap_or(line.len());
        if end > start && start >= cursor {
            output.push_str(&line[cursor..start]);
            output.push_str(MASK);
            cursor = end;
            search = end;
        } else {
            search = start;
        }
    }
    output.push_str(&line[cursor..]);
    output
}

fn redact_prefixed_tokens(line: &str) -> String
{
    let mut result = line.to_owned();
    for (prefix, min_len) in [
        ("AIza", 24usize),
        ("sk-", 12),
        ("sk_", 12),
        ("gsk_", 12),
        ("xai-", 12),
        ("ghp_", 12),
        ("gho_", 12),
        ("ghu_", 12),
        ("ghs_", 12),
        ("glpat-", 12),
        ("AKIA", 20),
    ] {
        result = redact_token_prefix(&result, prefix, min_len);
    }
    result
}

/// Redacts standard 3-segment base64url JWTs (`eyJ... . eyJ... . ...`, `C3`).
fn redact_jwt_tokens(line: &str) -> String
{
    let mut output = String::with_capacity(line.len());
    let mut cursor = 0usize;
    let mut search = 0usize;
    while let Some(rel) = line[search..].find("eyJ") {
        let start = search + rel;
        let end = line[start..]
            .char_indices()
            .find(|(_, ch)| !(ch.is_ascii_alphanumeric() || matches!(*ch, '-' | '_' | '.')))
            .map(|(off, _)| start + off)
            .unwrap_or(line.len());
        let token = &line[start..end];
        let mut segs = token.split('.');
        let valid_jwt = match (segs.next(), segs.next(), segs.next(), segs.next()) {
            (Some(a), Some(b), Some(c), None) => a.len() >= 8 && b.len() >= 8 && c.len() >= 8,
            _ => false,
        };
        if valid_jwt && start >= cursor {
            output.push_str(&line[cursor..start]);
            output.push_str(MASK);
            cursor = end;
            search = end;
        } else {
            search = start + 3;
        }
    }
    output.push_str(&line[cursor..]);
    output
}

/// Redacts key-value assignments whose key ends with `_api_key`, `_auth_token`, `_secret`, `_token`, or `_password` (`C3`).
fn redact_suffix_keyed_values(line: &str) -> String
{
    let lower = line.to_ascii_lowercase();
    let mut output = String::with_capacity(line.len());
    let mut cursor = 0usize;
    let mut search = 0usize;
    let suffixes = ["_api_key", "_auth_token", "_secret", "_token", "_password"];
    while search < line.len() {
        let next_match = suffixes
            .iter()
            .filter_map(|suf| lower[search..].find(suf).map(|rel| (search + rel, suf.len())))
            .min_by_key(|(pos, _)| *pos);
        let Some((pos, len)) = next_match else { break };
        let after_key = pos + len;
        let after_ok = !line[after_key..].chars().next().is_some_and(is_identifier_char);
        if after_ok {
            if let Some((value_start, value_end)) = keyed_value_range(line, after_key) {
                if value_start >= cursor {
                    output.push_str(&line[cursor..value_start]);
                    output.push_str(MASK);
                    cursor = value_end;
                    search = value_end;
                    continue;
                }
            }
        }
        search = after_key;
    }
    output.push_str(&line[cursor..]);
    output
}

fn redact_token_prefix(line: &str, prefix: &str, min_len: usize) -> String
{
    let mut output = String::with_capacity(line.len());
    let mut cursor = 0;
    let mut search = 0;
    while let Some(relative) = line[search..].find(prefix) {
        let start = search + relative;
        let end = line[start..]
            .char_indices()
            .find(|(_, ch)| !(ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_'))
            .map(|(offset, _)| start + offset)
            .unwrap_or(line.len());
        if end - start >= min_len {
            output.push_str(&line[cursor..start]);
            output.push_str(MASK);
            cursor = end;
            search = end;
        } else {
            search = start + prefix.len();
        }
    }
    output.push_str(&line[cursor..]);
    output
}

/// Catches opaque tokens that do not use a known prefix (for example keys
/// copied from a provider dashboard). Hashes and fingerprints are redacted too,
/// which is acceptable in diagnostics.
fn redact_long_tokens(line: &str) -> String
{
    let mut result = String::with_capacity(line.len());
    let mut run = String::new();
    let flush = |run: &mut String, result: &mut String| {
        if run.len() >= 40 && run.chars().any(|ch| ch.is_ascii_digit()) && run.chars().any(|ch| ch.is_ascii_alphabetic()) {
            result.push_str(MASK);
        } else {
            result.push_str(run);
        }
        run.clear();
    };
    for ch in line.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            run.push(ch);
        } else {
            flush(&mut run, &mut result);
            result.push(ch);
        }
    }
    flush(&mut run, &mut result);
    result
}

pub fn mask_secret(_secret: &str) -> &'static str
{
    MASK
}

pub fn contains_secret_marker(text: &str) -> bool
{
    redact_text(text) != text
}
