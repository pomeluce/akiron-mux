use std::path::Path;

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

    // JSON / TOML style values for known sensitive keys.
    for key in SENSITIVE_KEYS {
        result = redact_keyed_value(&result, key);
    }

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
    for (prefix, min_len) in [("AIza", 24usize), ("sk-", 12), ("sk_", 12), ("gsk_", 12), ("xai-", 12), ("ghp_", 12)] {
        result = redact_token_prefix(&result, prefix, min_len);
    }
    result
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

/// Removes the user's home directory and username from a path for diagnostics.
pub fn redact_path(path: &Path, home: Option<&Path>) -> String
{
    let mut text = path.to_string_lossy().into_owned();
    if let Some(home) = home {
        let home_text = home.to_string_lossy();
        let trimmed = home_text.trim_end_matches(['/', '\\']);
        if !trimmed.is_empty() {
            let mut result = String::with_capacity(text.len());
            let mut cursor = 0;
            let mut search = 0;
            while let Some(relative) = text[search..].find(trimmed) {
                let start = search + relative;
                let end = start + trimmed.len();
                let before_ok = start == 0 || matches!(text[..start].chars().next_back(), Some(ch) if ch.is_whitespace() || matches!(ch, '"' | '\'' | '=' | ':' | ',' | '('));
                let after_ok = end == text.len() || matches!(text[end..].chars().next(), Some('/' | '\\'));
                if before_ok && after_ok && start >= cursor {
                    result.push_str(&text[cursor..start]);
                    result.push('~');
                    cursor = end;
                    search = end;
                } else {
                    search = start + trimmed.len();
                }
            }
            if cursor > 0 {
                result.push_str(&text[cursor..]);
                text = result;
            }
        }
    }
    redact_user_segments(&text)
}

pub fn redact_user_segments_in_text(text: &str) -> String
{
    redact_user_segments(text)
}

fn is_user_segment_terminator(ch: char) -> bool
{
    ch.is_whitespace() || matches!(ch, '/' | '\\' | '"' | '\'' | ',' | ';' | '}' | ']' | ')' | '>' | '\n' | '\r')
}

fn redact_user_segments(text: &str) -> String
{
    let mut result = text.to_owned();
    for prefix in ["/home/", "/Users/"] {
        let mut search_from = 0;
        while search_from < result.len() {
            let Some(relative) = result[search_from..].find(prefix) else {
                break;
            };
            let start = search_from + relative + prefix.len();
            if start >= result.len() {
                break;
            }
            let end = result[start..].find(is_user_segment_terminator).map(|offset| start + offset).unwrap_or(result.len());
            if end > start {
                result.replace_range(start..end, "~");
                search_from = (start + 1).min(result.len());
            } else {
                search_from = start;
            }
        }
    }
    // C:\Users\<name> (handles multiple occurrences and either separator)
    let mut search_from = 0;
    while search_from < result.len() {
        let lower = result[search_from..].to_ascii_lowercase();
        let Some(relative) = lower.find(":\\users\\") else {
            break;
        };
        let start = search_from + relative + ":\\users\\".len();
        if start >= result.len() {
            break;
        }
        let end = result[start..].find(is_user_segment_terminator).map(|offset| start + offset).unwrap_or(result.len());
        if end > start {
            result.replace_range(start..end, "~");
            search_from = (start + 1).min(result.len());
        } else {
            search_from = start;
        }
    }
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

#[cfg(test)]
mod tests
{
    use super::*;
    use std::path::Path;

    #[test]
    fn masks_json_keys_headers_and_prefixed_tokens()
    {
        let text = r#"{"apiKey":"abcd1234","ANTHROPIC_AUTH_TOKEN":"token-value"}
Authorization: Bearer abc.def.ghi
API sk-1234567890abcdef
"#;
        let redacted = redact_text(text);
        assert!(!redacted.contains("abcd1234"));
        assert!(!redacted.contains("token-value"));
        assert!(!redacted.contains("abc.def.ghi"));
        assert!(!redacted.contains("sk-1234567890abcdef"));
        assert!(redacted.contains(MASK));
    }

    #[test]
    fn masks_environment_assignments()
    {
        let redacted = redact_text("AGY_LLM_GATEWAY_API_KEY=super-secret-value\n");
        assert!(!redacted.contains("super-secret-value"));
    }

    #[test]
    fn redacts_home_and_user_segments_from_paths()
    {
        let home = Path::new("/home/alice");
        assert_eq!(redact_path(Path::new("/home/alice/.codex/config.toml"), Some(home)), "~/.codex/config.toml");
        let windows = redact_path(Path::new(r"C:\Users\alice\.codex\config.toml"), None);
        assert!(!windows.contains("alice"));
    }

    #[test]
    fn leaves_ordinary_text_alone()
    {
        let text = "model_provider = \"akmux\"\ncontext_window = 128000\n";
        assert_eq!(redact_text(text), text);
    }

    #[test]
    fn masks_google_keys_escaped_quotes_and_multiple_windows_users()
    {
        let text = r#"{"apiKey":"abc\"def12345"} AIzaSyD1234567890abcdefghijk C:\Users\alice\a and C:\Users\bob\b"#;
        let redacted = redact_user_segments_in_text(&redact_text(text));
        assert!(!redacted.contains("def12345"));
        assert!(!redacted.contains("AIzaSyD"));
        assert!(!redacted.contains("alice"));
        assert!(!redacted.contains("bob"));
    }

    #[test]
    fn trailing_user_prefixes_never_panic_and_redact_quoted_assignments()
    {
        assert_eq!(redact_user_segments_in_text("/home/"), "/home/");
        assert_eq!(redact_user_segments_in_text("/Users/"), "/Users/");
        assert_eq!(redact_user_segments_in_text(r"C:\Users\"), r"C:\Users\");

        let quoted = r#"ANTHROPIC_API_KEY="my-short-secret" AGY_LLM_GATEWAY_API_KEY="gw-secret" x-api-key:headerval https://u:pw123@example.com/v1"#;
        let out = redact_text(quoted);
        assert!(!out.contains("my-short-secret"));
        assert!(!out.contains("gw-secret"));
        assert!(!out.contains("headerval"));
        assert!(!out.contains("pw123"));
    }
}
