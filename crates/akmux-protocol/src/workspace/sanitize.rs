/// Classification of slash control commands that should not appear as ordinary
/// user chat bubbles in the conversation timeline (matching ChatGPT / Codex / Orca / Paseo).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EphemeralCommandKind
{
    /// Context compaction command (`/compact ...`) — renders as a subtle centered divider.
    Compact,
    /// Pure control/meta command (`/model`, `/clear`, `/thinking`, `/status`, `/help`, etc.) — hidden from chat bubbles.
    Hidden,
}

/// Returns `Some(kind)` if `raw` is a standalone slash control command that should not
/// be rendered as a normal user message bubble.
pub fn classify_ephemeral_control_command(raw: &str) -> Option<EphemeralCommandKind>
{
    let trimmed = raw.trim();
    let rest = trimmed.strip_prefix('/')?;
    if rest.is_empty() || rest.starts_with('/') {
        return None;
    }
    let first_line = rest.lines().next().unwrap_or("");
    let cmd = first_line.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    if cmd.is_empty() || cmd.contains('/') {
        return None;
    }
    match cmd.as_str() {
        "compact" => Some(EphemeralCommandKind::Compact),
        "model" | "clear" | "thinking" | "effort" | "name" | "reload" | "status" | "help" | "cost" | "context" | "permissions" | "login" | "logout" | "mcp" | "exit" | "quit"
        | "new" | "fork" | "clone" | "files" | "diff" | "browser" | "terminal" | "side" | "schedule" => Some(EphemeralCommandKind::Hidden),
        _ => None,
    }
}

/// Parses a standalone `/compact [instructions]` command.
/// Returns `None` if `raw` is not a `/compact` command, `Some(None)` for bare `/compact`,
/// or `Some(Some(instructions))` when optional compaction instructions follow.
pub fn extract_compact_instructions(raw: &str) -> Option<Option<String>>
{
    if classify_ephemeral_control_command(raw) != Some(EphemeralCommandKind::Compact) {
        return None;
    }
    let rest = raw.trim().strip_prefix('/')?;
    let after_cmd = rest.split_once(char::is_whitespace).map(|(_, tail)| tail.trim()).filter(|s| !s.is_empty());
    Some(after_cmd.map(ToOwned::to_owned))
}

/// Single authoritative user-message sanitizer shared across Daemon, Desktop, and Mobile (`TL-05`).
pub fn sanitize_user_message(raw: &str) -> Option<String>
{
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let lower_trimmed = trimmed.to_ascii_lowercase();
    for prefix in [
        "# agents.md instructions",
        "<instructions>",
        "<environment_context>",
        "<permissions instructions>",
        "<collaboration_mode>",
        "<turn_aborted>",
    ] {
        if lower_trimmed.starts_with(prefix) {
            return None;
        }
    }

    let mut out = if let Some(inner) = extract_envelope_user_request(trimmed) {
        inner
    } else {
        trimmed.to_owned()
    };

    for tag in [
        "ADDITIONAL_METADATA",
        "CONTEXT_SUMMARY",
        "SYSTEM_MESSAGE",
        "INSTRUCTIONS",
        "environment_context",
        "permissions instructions",
        "collaboration_mode",
        "turn_aborted",
    ] {
        out = strip_closed_tag_ci(&out, tag);
    }
    out = strip_closed_prefix_tags_ci(&out, "USER_SELECTED_");

    let cleaned = out.trim();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned.to_owned())
    }
}

/// Only unwraps `<USER_REQUEST>...</USER_REQUEST>` when it acts as a CLI protocol wrapper at the
/// start of the message (optionally preceded by `<CONTEXT_SUMMARY>...</CONTEXT_SUMMARY>`).
/// Ordinary user prompts that merely mention `<USER_REQUEST>` mid-sentence are preserved intact (`#34`).
fn extract_envelope_user_request(input: &str) -> Option<String>
{
    let after_ctx = strip_closed_tag_ci(input, "CONTEXT_SUMMARY");
    let trimmed = after_ctx.trim_start();
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("<user_request>") && !lower.starts_with("<user_request ") {
        return None;
    }
    let gt_rel = lower.find('>')?;
    let content_start = gt_rel + 1;
    let close = "</user_request>";
    let content_end = lower[content_start..].find(close).map(|rel| content_start + rel)?;
    Some(trimmed[content_start..content_end].to_owned())
}

fn strip_closed_tag_ci(input: &str, tag: &str) -> String
{
    let mut out = input.to_owned();
    let open = format!("<{}", tag.to_ascii_lowercase());
    let close = format!("</{}>", tag.to_ascii_lowercase());
    loop {
        let lower = out.to_ascii_lowercase();
        let Some(start) = lower.find(&open) else { break };
        let after = start + open.len();
        let valid_boundary = lower.as_bytes().get(after).is_some_and(|b| matches!(b, b'>' | b' ' | b'\t' | b'\n' | b'\r'));
        if !valid_boundary {
            break;
        }
        let Some(rel_end) = lower[after..].find(&close) else {
            break;
        };
        let end = after + rel_end + close.len();
        out.replace_range(start..end, "");
    }
    out
}

fn strip_closed_prefix_tags_ci(input: &str, prefix: &str) -> String
{
    let mut out = input.to_owned();
    let needle = format!("<{}", prefix.to_ascii_lowercase());
    let mut cursor = 0usize;
    loop {
        let lower = out.to_ascii_lowercase();
        if cursor >= lower.len() {
            break;
        }
        let Some(rel_start) = lower[cursor..].find(&needle) else { break };
        let start = cursor + rel_start;
        let name_start = start + 1;
        let Some(gt_rel) = lower[name_start..].find('>') else { break };
        let tag_header = &lower[name_start..name_start + gt_rel];
        let tag_name = tag_header.split_whitespace().next().unwrap_or("");
        if tag_name.is_empty() {
            cursor = name_start + gt_rel + 1;
            continue;
        }
        let close = format!("</{tag_name}>");
        if let Some(rel_close) = lower[name_start + gt_rel + 1..].find(&close) {
            let end = name_start + gt_rel + 1 + rel_close + close.len();
            out.replace_range(start..end, "");
            cursor = start;
        } else {
            cursor = name_start + gt_rel + 1;
        }
    }
    out
}

#[cfg(test)]
mod tests
{
    use super::super::{resolve_browser_target, validate_origin_url};
    use super::*;

    #[test]
    fn sanitize_user_message_handles_nested_wildcard_and_unclosed_tags_safely()
    {
        assert_eq!(
            sanitize_user_message("<USER_REQUEST>\nFix bug<USER_SELECTED_LINES>x</USER_SELECTED_LINES>\n</USER_REQUEST>\n<ADDITIONAL_METADATA>ts</ADDITIONAL_METADATA>").as_deref(),
            Some("Fix bug")
        );
        assert_eq!(
            sanitize_user_message("Explain what <SYSTEM_MESSAGE> means in prompts").as_deref(),
            Some("Explain what <SYSTEM_MESSAGE> means in prompts")
        );
        assert_eq!(sanitize_user_message("# AGENTS.md instructions for /repo"), None);
        assert_eq!(sanitize_user_message("<ENVIRONMENT_CONTEXT>cwd=/tmp</ENVIRONMENT_CONTEXT>"), None);
        assert_eq!(
            sanitize_user_message("Hello <environment_context>cwd=/tmp</environment_context> world").as_deref(),
            Some("Hello  world")
        );
        assert_eq!(
            sanitize_user_message("Why does mentioning <USER_REQUEST> in my prompt break?").as_deref(),
            Some("Why does mentioning <USER_REQUEST> in my prompt break?")
        );
        assert_eq!(
            sanitize_user_message("<CONTEXT_SUMMARY>old</CONTEXT_SUMMARY>\n<USER_REQUEST>\nReal prompt\n</USER_REQUEST>").as_deref(),
            Some("Real prompt")
        );
    }

    #[test]
    fn classify_ephemeral_control_commands_hides_meta_commands_and_keeps_prompts()
    {
        assert_eq!(classify_ephemeral_control_command("/compact"), Some(EphemeralCommandKind::Compact));
        assert_eq!(classify_ephemeral_control_command("/compact focus on tests"), Some(EphemeralCommandKind::Compact));
        assert_eq!(extract_compact_instructions("/compact"), Some(None));
        assert_eq!(extract_compact_instructions("/compact focus on tests"), Some(Some("focus on tests".into())));
        assert_eq!(extract_compact_instructions("Explain /compact"), None);
        assert_eq!(classify_ephemeral_control_command("/model gpt-5.4"), Some(EphemeralCommandKind::Hidden));
        assert_eq!(classify_ephemeral_control_command("/clear"), Some(EphemeralCommandKind::Hidden));
        assert_eq!(classify_ephemeral_control_command("/thinking high"), Some(EphemeralCommandKind::Hidden));
        assert_eq!(classify_ephemeral_control_command("/plan build auth"), None);
        assert_eq!(classify_ephemeral_control_command("/review"), None);
        assert_eq!(classify_ephemeral_control_command("/usr/bin/env"), None);
        assert_eq!(classify_ephemeral_control_command("Explain /compact"), None);
    }

    #[test]
    fn resolve_browser_target_distinguishes_urls_loopback_and_search_queries()
    {
        let tpl = "https://www.google.com/search?q={query}";
        assert_eq!(resolve_browser_target("https://example.com/a", tpl), "https://example.com/a");
        assert_eq!(resolve_browser_target("localhost:5173", tpl), "http://localhost:5173");
        assert_eq!(resolve_browser_target("127.0.0.1:3000/app", tpl), "http://127.0.0.1:3000/app");
        assert_eq!(resolve_browser_target("rust-lang.org/learn", tpl), "https://rust-lang.org/learn");
        assert_eq!(resolve_browser_target("gpui rust tutorial", tpl), "https://www.google.com/search?q=gpui+rust+tutorial");
    }

    #[test]
    fn validate_origin_url_accepts_only_clean_http_origins()
    {
        assert!(validate_origin_url("http://127.0.0.1:5173"));
        assert!(validate_origin_url("https://preview.local.test"));
        assert!(validate_origin_url("http://[::1]:3000"));
        assert!(!validate_origin_url("https://preview.local.test/path"));
        assert!(!validate_origin_url("https://user:pass@preview.local.test"));
        assert!(!validate_origin_url("javascript:alert(1)"));
        assert!(!validate_origin_url("http://"));
    }
}
