use crate::core::command::{CommandError, CommandOutput};

pub(super) fn redact_probe_string(raw: &str) -> String
{
    crate::core::redaction::redact_user_segments_in_text(&crate::core::redaction::redact_text(raw))
}

fn format_probe_preview(raw: &str) -> String
{
    let redacted = redact_probe_string(raw);
    let collapsed = redacted.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut count = collapsed.chars();
    let preview: String = count.by_ref().take(120).collect();
    if count.next().is_some() {
        format!("{preview}...")
    } else {
        preview
    }
}

pub(super) fn format_probe_note(label: &str, result: &std::result::Result<CommandOutput, CommandError>) -> String
{
    match result {
        Err(error) => redact_probe_string(&format!("{label}: error={error}")),
        Ok(output) => {
            let stdout_text = decode_output_text(&output.stdout, &output.stdout_bytes);
            let stderr_text = decode_output_text(&output.stderr, &output.stderr_bytes);
            let stdout_preview = format_probe_preview(&stdout_text);
            let stderr_preview = format_probe_preview(&stderr_text);
            let stdout_len = if !output.stdout_bytes.is_empty() {
                output.stdout_bytes.len()
            } else {
                output.stdout.len()
            };
            let stderr_len = if !output.stderr_bytes.is_empty() {
                output.stderr_bytes.len()
            } else {
                output.stderr.len()
            };
            format!(
                "{label}: status={:?}, stdout_bytes={stdout_len}, stderr_bytes={stderr_len}, stdout={stdout_preview:?}, stderr={stderr_preview:?}",
                output.status
            )
        }
    }
}

pub(super) fn is_utf16_bytes(bytes: &[u8]) -> bool
{
    bytes.starts_with(&[0xff, 0xfe]) || (bytes.len() >= 2 && bytes.iter().skip(1).step_by(2).any(|byte| *byte == 0))
}

pub(super) fn decode_output_text(text: &str, bytes: &[u8]) -> String
{
    if bytes.is_empty() {
        return text.to_owned();
    }
    if is_utf16_bytes(bytes) {
        crate::targets::discovery::decode_wsl_output(bytes)
    } else {
        text.to_owned()
    }
}

fn strip_ansi_sequences(input: &str) -> String
{
    let mut cleaned = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if ('@'..='~').contains(&next) {
                    break;
                }
            }
        } else {
            cleaned.push(ch);
        }
    }
    cleaned
}

pub(super) fn extract_version_from_output(output: &CommandOutput) -> Option<String>
{
    if !output.success() {
        return None;
    }
    let stdout = decode_output_text(&output.stdout, &output.stdout_bytes);
    if let Some(version) = parse_version(&stdout) {
        return Some(version);
    }
    let stderr = decode_output_text(&output.stderr, &output.stderr_bytes);
    parse_version(&stderr)
}

pub fn parse_version(output: &str) -> Option<String>
{
    let clean = strip_ansi_sequences(output);
    for token in clean.split(|ch: char| !(ch.is_ascii_digit() || ch == '.')) {
        let trimmed = token.trim_matches('.');
        if trimmed.is_empty() {
            continue;
        }
        let parts: Vec<_> = trimmed.split('.').collect();
        if parts.len() >= 2 && parts.iter().all(|part| !part.is_empty() && part.chars().all(|ch| ch.is_ascii_digit())) {
            return Some(trimmed.to_owned());
        }
    }
    None
}

pub fn version_at_least(found: &str, minimum: &str) -> bool
{
    let parse = |value: &str| -> Vec<u64> { value.split('.').map(|part| part.parse::<u64>().unwrap_or(0)).collect() };
    let found = parse(found);
    let minimum = parse(minimum);
    let length = found.len().max(minimum.len());
    for index in 0..length {
        let found_part = found.get(index).copied().unwrap_or(0);
        let minimum_part = minimum.get(index).copied().unwrap_or(0);
        if found_part != minimum_part {
            return found_part > minimum_part;
        }
    }
    true
}
