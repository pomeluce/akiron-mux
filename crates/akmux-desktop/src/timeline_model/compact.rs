//! Compaction & ephemeral slash-command status helpers for the Timeline presentation model.

use akmux_protocol::*;

use super::{CompactStatus, TimelineDisplayBlock};
use crate::i18n::{self, Language};

pub(super) fn compact_status_from_turn(status: TurnStatus) -> CompactStatus
{
    match status {
        TurnStatus::Queued => CompactStatus::Queued,
        TurnStatus::Running | TurnStatus::WaitingApproval => CompactStatus::Running,
        TurnStatus::Completed => CompactStatus::Completed,
        TurnStatus::Cancelled => CompactStatus::Cancelled,
        TurnStatus::Failed => CompactStatus::Failed,
    }
}

pub(super) fn resolve_compact_status(item: ToolCallStatus, turn: TurnStatus) -> CompactStatus
{
    match item {
        ToolCallStatus::Completed => CompactStatus::Completed,
        ToolCallStatus::Cancelled => CompactStatus::Cancelled,
        ToolCallStatus::Failed => CompactStatus::Failed,
        ToolCallStatus::Pending => match turn {
            TurnStatus::Queued => CompactStatus::Queued,
            TurnStatus::Running | TurnStatus::WaitingApproval => CompactStatus::Running,
            TurnStatus::Completed => CompactStatus::Completed,
            TurnStatus::Cancelled => CompactStatus::Cancelled,
            TurnStatus::Failed => CompactStatus::Failed,
        },
        ToolCallStatus::Running => match turn {
            TurnStatus::Completed => CompactStatus::Completed,
            TurnStatus::Cancelled => CompactStatus::Cancelled,
            TurnStatus::Failed => CompactStatus::Failed,
            TurnStatus::Queued | TurnStatus::Running | TurnStatus::WaitingApproval => CompactStatus::Running,
        },
    }
}

pub(super) fn compact_label(status: CompactStatus, lang: Language) -> String
{
    let key = match status {
        CompactStatus::Queued => "timeline.compact_queued",
        CompactStatus::Running => "timeline.compacting_divider",
        CompactStatus::Completed => "timeline.compacted_divider",
        CompactStatus::Cancelled => "timeline.compact_cancelled",
        CompactStatus::Failed => "timeline.compact_failed",
    };
    i18n::text(lang, key).to_owned()
}

pub(super) fn ephemeral_cmd_status_label(cmd: &str, status: CompactStatus, lang: Language) -> String
{
    match (lang, status) {
        (Language::ZhCn, CompactStatus::Queued) => format!("等待执行 {cmd}…"),
        (Language::English, CompactStatus::Queued) => format!("Queued {cmd}…"),
        (Language::ZhCn, CompactStatus::Running) => format!("正在执行 {cmd}…"),
        (Language::English, CompactStatus::Running) => format!("Running {cmd}…"),
        (Language::ZhCn, CompactStatus::Cancelled) => format!("{cmd} 已中断"),
        (Language::English, CompactStatus::Cancelled) => format!("{cmd} cancelled"),
        (Language::ZhCn, CompactStatus::Failed) => format!("{cmd} 执行失败"),
        (Language::English, CompactStatus::Failed) => format!("{cmd} failed"),
        (Language::ZhCn, CompactStatus::Completed) => format!("{cmd} 已完成"),
        (Language::English, CompactStatus::Completed) => format!("{cmd} completed"),
    }
}

pub(super) fn format_compact_tokens(before: Option<u64>, after: Option<u64>) -> Option<String>
{
    let fmt = |n: u64| -> String {
        if n >= 1_000_000 {
            format!("{:.1}M", n as f64 / 1_000_000.0)
        } else if n >= 1_000 {
            format!("{:.1}K", n as f64 / 1_000.0)
        } else {
            n.to_string()
        }
    };
    match (before.filter(|&v| v > 0), after.filter(|&v| v > 0)) {
        (Some(b), Some(a)) => Some(format!("{} → {}", fmt(b), fmt(a))),
        (Some(b), None) => Some(format!("{} tokens", fmt(b))),
        _ => None,
    }
}

/// Coalesces adjacent duplicate compaction blocks within a single turn (e.g. a legacy
/// `UserMessage("/compact")` followed immediately by a protocol `ContextCompaction` item).
pub(super) fn upsert_compact_block(blocks: &mut Vec<TimelineDisplayBlock>, id: String, status: CompactStatus, label: String, detail: Option<String>, retry_command: Option<String>)
{
    if let Some(TimelineDisplayBlock::CompactDivider {
        status: prev_status,
        label: prev_label,
        detail: prev_detail,
        retry_command: prev_retry,
        ..
    }) = blocks.last_mut()
    {
        *prev_status = status;
        *prev_label = label;
        if detail.is_some() {
            *prev_detail = detail;
        }
        if prev_retry.is_none() {
            *prev_retry = retry_command;
        }
        return;
    }
    blocks.push(TimelineDisplayBlock::CompactDivider {
        id,
        status,
        label,
        detail,
        retry_command,
    });
}
