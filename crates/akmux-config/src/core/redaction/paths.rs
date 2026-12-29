use std::path::Path;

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
    // C:\Users\<name> and C:/Users/<name> (handles multiple occurrences and either separator)
    for win_prefix in [":\\users\\", ":/users/"] {
        let mut search_from = 0;
        while search_from < result.len() {
            let lower = result[search_from..].to_ascii_lowercase();
            let Some(relative) = lower.find(win_prefix) else {
                break;
            };
            let start = search_from + relative + win_prefix.len();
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
    result
}
