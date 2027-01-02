//! Pure headless Timeline presentation model (`docs/desktop-ui-spec.md` `TL-05`, `TL-08`; `D5`, `D9`).
//!
//! Responsibilities:
//! - Defensively cleans residual protocol wrapper tags from UserMessage text.
//! - Filters out ephemeral slash control commands (`/model`, `/clear`, `/thinking`, etc.)
//!   and collapses `/compact` into a subtle divider instead of noisy user chat bubbles.
//! - Groups consecutive `Reasoning`, `ToolCall`, and `SubagentRun` items into a single
//!   Codex/ChatGPT-style collapsible `ActivityGroup` with concise human-readable summaries.
//! - Extracts ordered user-message anchors for the ChatGPT-style left-edge conversation minimap.

mod builder;
mod compact;
mod signature;
#[cfg(test)]
mod tests;

use akmux_protocol::*;

use crate::i18n::Language;
use crate::preferences::ActivityDisplayMode;

pub use builder::group_turn_items;
pub use signature::compute_turns_signature;

#[derive(Clone, Debug, PartialEq)]
pub enum ActivityStepKind
{
    Reasoning
    {
        summary: String, content_markdown: String
    },
    ToolCall
    {
        tool_name: String,
        tool_kind: ToolCallKind,
        args_pretty: String,
        output: String,
        status: ToolCallStatus,
        duration_ms: Option<u64>,
    },
    SubagentRun
    {
        role: String, status: ToolCallStatus, summary: String
    },
    /// Resolved mid-turn approval folded into the thinking chain so multiple approvals never
    /// fragment reasoning & tool calls into dozens of vertical rows (`#22`).
    Approval
    {
        scope: String,
        title: String,
        command_or_diff: String,
        option_id: String,
        is_denied: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActivityStep
{
    pub id: String,
    pub label: String,
    pub is_running: bool,
    pub is_error: bool,
    pub detail: ActivityStepKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditedFileEntry
{
    pub path: String,
    pub patch_unified: String,
    pub additions: u32,
    pub deletions: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompactStatus
{
    Queued,
    Running,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TimelineDisplayBlock
{
    UserMessage
    {
        id: String,
        turn_id: String,
        text: String,
        attachments: Vec<AttachmentRef>,
        browser_annotations: Vec<BrowserAnnotation>,
        branch_info: Option<TurnBranchInfo>,
    },
    CompactDivider
    {
        id: String,
        status: CompactStatus,
        label: String,
        detail: Option<String>,
        retry_command: Option<String>,
    },
    ActivityGroup
    {
        group_id: String,
        summary_label: String,
        is_running: bool,
        steps: Vec<ActivityStep>,
    },
    AssistantMarkdown
    {
        id: String, markdown: String
    },
    /// ChatGPT/Codex-style aggregated per-turn Edited Files card (`2h`).
    EditedFilesCard
    {
        turn_id: String,
        files: Vec<EditedFileEntry>,
        total_additions: u32,
        total_deletions: u32,
    },
    QuestionSummary
    {
        id: String,
        title: String,
        questions: Vec<UserQuestionItem>,
        resolution: QuestionResolution,
    },
    BrowserSnapshot
    {
        id: String,
        tab_id: String,
        url: String,
        image_ref: Option<String>,
        console_errors_count: u32,
    },
    SystemNotice
    {
        id: String,
        level: NoticeLevel,
        message: String,
        code: Option<DiagnosticCode>,
    },
    TurnError
    {
        id: String, message: String
    },
}

/// Entry for the ChatGPT-style left-edge Conversation Timeline Minimap (`D9`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimelineUserAnchor
{
    pub block_index: usize,
    pub ordinal: usize,
    pub preview: String,
}

/// Active unresolved approval request surfaced as a floating card docked above the Composer (`#1`, `#2`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingApprovalView
{
    pub approval_id: String,
    pub scope: String,
    pub title: String,
    pub command_or_diff: String,
    pub options: Vec<ApprovalOption>,
    pub pending_count: usize,
}

/// Returns the earliest unresolved approval request in `turns` (FIFO) so the user can approve/deny
/// directly above the Composer without expanding any collapsed thinking/activity group (`#1`, `#2`).
pub fn find_pending_approval_request(turns: &[Turn]) -> Option<PendingApprovalView>
{
    let mut first: Option<PendingApprovalView> = None;
    let mut count = 0usize;
    for turn in turns {
        if !matches!(turn.status, TurnStatus::Running | TurnStatus::WaitingApproval) {
            continue;
        }
        for item in &turn.items {
            if let CanonicalTimelineItem::ApprovalRequest {
                approval_id,
                scope,
                title,
                command_or_diff,
                options,
                resolution: None,
                ..
            } = item
            {
                count += 1;
                if first.is_none() {
                    first = Some(PendingApprovalView {
                        approval_id: approval_id.clone(),
                        scope: scope.clone(),
                        title: title.clone(),
                        command_or_diff: command_or_diff.clone(),
                        options: options.clone(),
                        pending_count: 1,
                    });
                }
            }
        }
    }
    first.map(|mut v| {
        v.pending_count = count;
        v
    })
}

/// Soft-wraps any unbroken line segment longer than `max_col` characters (UTF-8 safe) so long
/// shell commands, file paths, or minified JSON outputs never overflow GPUI flex cards (`#1`).
pub fn wrap_long_unbroken_lines(text: &str, max_col: usize) -> String
{
    let limit = max_col.max(16);
    let mut out = String::with_capacity(text.len() + text.len() / limit);
    for (line_idx, line) in text.split('\n').enumerate() {
        if line_idx > 0 {
            out.push('\n');
        }
        let mut run = 0usize;
        for ch in line.chars() {
            if ch.is_whitespace() {
                run = 0;
                out.push(ch);
            } else {
                if run >= limit {
                    out.push('\n');
                    run = 0;
                }
                out.push(ch);
                run += 1;
            }
        }
    }
    out
}

/// Returns the latest unresolved interactive question request in `turns` (for the floating card above the composer).
pub fn find_pending_question_request(turns: &[Turn]) -> Option<(String, String, Vec<UserQuestionItem>)>
{
    for turn in turns.iter().rev() {
        if !matches!(turn.status, TurnStatus::Running | TurnStatus::WaitingApproval) {
            continue;
        }
        for item in turn.items.iter().rev() {
            if let CanonicalTimelineItem::UserQuestionRequest {
                question_request_id,
                title,
                questions,
                resolution: None,
                ..
            } = item
            {
                if !questions.is_empty() {
                    return Some((question_request_id.clone(), title.clone(), questions.clone()));
                }
            }
        }
    }
    None
}

/// Flattens an entire `Thread`'s turns into clean display blocks ready for 1:1 indexed scrolling.
pub fn build_thread_display_blocks(turns: &[Turn], mode: ActivityDisplayMode, lang: Language) -> Vec<TimelineDisplayBlock>
{
    let mut out = Vec::new();
    for turn in turns {
        let turn_blocks = group_turn_items(turn, mode, lang);
        let error_handled_by_compact = turn_blocks.iter().any(|b| {
            matches!(
                b,
                TimelineDisplayBlock::CompactDivider {
                    status: CompactStatus::Failed,
                    ..
                }
            )
        });
        out.extend(turn_blocks);
        if let Some(err) = &turn.error {
            if !error_handled_by_compact {
                out.push(TimelineDisplayBlock::TurnError {
                    id: format!("err-{}", turn.id),
                    message: err.clone(),
                });
            }
        }
    }
    out
}

/// Extracts all user message positions in the flat display block list for quick-jump minimap navigation (`D9`).
pub fn extract_user_anchors(blocks: &[TimelineDisplayBlock]) -> Vec<TimelineUserAnchor>
{
    let mut out = Vec::new();
    let mut ordinal = 0usize;
    for (idx, blk) in blocks.iter().enumerate() {
        if let TimelineDisplayBlock::UserMessage { text, .. } = blk {
            ordinal += 1;
            let first_line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or(text).trim();
            let preview = truncate_middle(first_line, 44);
            out.push(TimelineUserAnchor {
                block_index: idx,
                ordinal,
                preview,
            });
        }
    }
    out
}

pub fn format_tool_step_label(tool_name: &str, kind: ToolCallKind, title: &str, args: &serde_json::Value, lang: Language) -> String
{
    let target = extract_target_hint(title, tool_name, args);
    let short_target = truncate_middle(&target, 52);
    let verb = match kind {
        ToolCallKind::FileRead => match lang {
            Language::ZhCn => "读取",
            Language::English => "Read",
        },
        ToolCallKind::FileWrite => match lang {
            Language::ZhCn => "修改",
            Language::English => "Edit",
        },
        ToolCallKind::Command => match lang {
            Language::ZhCn => "运行",
            Language::English => "Ran",
        },
        ToolCallKind::Search => match lang {
            Language::ZhCn => "搜索",
            Language::English => "Searched",
        },
        ToolCallKind::Browser => match lang {
            Language::ZhCn => "浏览器",
            Language::English => "Browser",
        },
        ToolCallKind::Mcp => "MCP",
        ToolCallKind::Other => match tool_name.to_ascii_lowercase().as_str() {
            "read_file" | "read" => match lang {
                Language::ZhCn => "读取",
                Language::English => "Read",
            },
            "write_file" | "edit_file" | "edit" | "write" => match lang {
                Language::ZhCn => "修改",
                Language::English => "Edit",
            },
            "run_command" | "bash" => match lang {
                Language::ZhCn => "运行",
                Language::English => "Ran",
            },
            _ => match lang {
                Language::ZhCn => "调用",
                Language::English => "Called",
            },
        },
    };
    if short_target.is_empty() {
        format!("{verb} {tool_name}")
    } else {
        format!("{verb} {short_target}")
    }
}

fn extract_target_hint(title: &str, tool_name: &str, args: &serde_json::Value) -> String
{
    if !title.trim().is_empty() && title != tool_name {
        return shorten_path_hint(title.trim());
    }
    for key in ["Path", "path", "CommandLine", "command", "cmd", "query", "url"] {
        if let Some(v) = args.get(key).and_then(|x| x.as_str()).filter(|s| !s.trim().is_empty()) {
            return shorten_path_hint(v.trim());
        }
    }
    String::new()
}

fn shorten_path_hint(raw: &str) -> String
{
    let first_line = raw.lines().next().unwrap_or(raw).trim();
    let b = first_line.as_bytes();
    let is_win_abs = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/');
    if (first_line.starts_with('/') || is_win_abs) && !first_line.contains(' ') {
        let parts: Vec<&str> = first_line.split(['/', '\\']).filter(|s| !s.is_empty()).collect();
        if parts.len() > 2 {
            return format!("{}/{}", parts[parts.len() - 2], parts[parts.len() - 1]);
        }
    }
    first_line.to_owned()
}

fn truncate_middle(s: &str, max_chars: usize) -> String
{
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_owned();
    }
    let prefix: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{prefix}…")
}

pub fn clean_user_display_text(raw: &str) -> String
{
    akmux_protocol::sanitize_user_message(raw).unwrap_or_default()
}

pub fn is_denied_approval_option(option_id: &str) -> bool
{
    matches!(
        option_id.trim(),
        "deny" | "deny_once" | "deny_always" | "decline" | "reject_once" | "reject_always" | "cancel"
    )
}

pub fn localized_approval_resolution_label(option_id: &str, lang: Language) -> String
{
    match option_id.trim() {
        "allow" | "allow_once" | "accept" => crate::i18n::pick(lang, "已允许本次", "Allowed once").to_owned(),
        "allow_always" | "acceptForSession" => crate::i18n::pick(lang, "本会话始终允许", "Allowed for session").to_owned(),
        "deny" | "deny_once" | "decline" | "reject_once" => crate::i18n::pick(lang, "已拒绝", "Denied").to_owned(),
        "deny_always" | "reject_always" => crate::i18n::pick(lang, "始终拒绝", "Always denied").to_owned(),
        "cancel" => crate::i18n::pick(lang, "已取消", "Cancelled").to_owned(),
        other => other.to_owned(),
    }
}

pub(super) fn compact_inline_title(raw: &str, max_chars: usize) -> String
{
    let first = raw.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    truncate_middle(first, max_chars)
}

/// Computes a turn-aligned tail slice start index so long conversations never cut off a turn's
/// opening `UserMessage` at the top of the viewport (`#34`).
pub fn compute_aligned_timeline_window_start(blocks: &[TimelineDisplayBlock], tail_limit: usize) -> usize
{
    let mut start = blocks.len().saturating_sub(tail_limit.max(40));
    if start > 0 && !matches!(blocks[start], TimelineDisplayBlock::UserMessage { .. }) {
        let floor = start.saturating_sub(24);
        if let Some(u_idx) = (floor..start).rev().find(|&idx| matches!(blocks[idx], TimelineDisplayBlock::UserMessage { .. })) {
            start = u_idx;
        }
    }
    start
}

/// Detects whether a notice or error text reports a subscription quota exhaustion / HTTP 429 rate limit (`#23`).
pub fn is_quota_or_rate_limit_text(raw: &str) -> bool
{
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    lower.contains("individual quota reached")
        || lower.contains("quota exceeded")
        || lower.contains("insufficient_quota")
        || lower.contains("usage limit")
        || lower.contains("rate limit exceeded")
        || lower.contains("rate limit reached")
        || lower.contains("too many requests")
        || (lower.contains("resource_exhausted") && (lower.contains("429") || lower.contains("quota") || lower.contains("limit")))
        || (lower.contains("code 429") && (lower.contains("quota") || lower.contains("limit") || lower.contains("resets in")))
}

/// Conservative predicate for standalone CLI/provider quota alerts emitted as assistant text chunks:
/// requires a short, non-code-fenced message (`<= 420` chars, `<= 4` non-empty lines) so ordinary
/// multi-paragraph explanations or code mentioning rate limits stay normal Markdown (`#23`).
pub fn is_standalone_quota_alert_markdown(markdown: &str) -> bool
{
    let trimmed = markdown.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 420 || trimmed.contains("```") {
        return false;
    }
    let non_empty_lines = trimmed.lines().filter(|l| !l.trim().is_empty()).count();
    non_empty_lines <= 4 && is_quota_or_rate_limit_text(trimmed)
}
