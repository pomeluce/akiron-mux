//! Turn-item grouping and activity summarization for Timeline display blocks.

use akmux_protocol::*;

use super::compact::{compact_label, compact_status_from_turn, ephemeral_cmd_status_label, format_compact_tokens, resolve_compact_status, upsert_compact_block};
use super::{
    clean_user_display_text, compact_inline_title, format_tool_step_label, is_denied_approval_option, localized_approval_resolution_label, ActivityStep, ActivityStepKind,
    CompactStatus, EditedFileEntry, TimelineDisplayBlock,
};
use crate::i18n::{self, Language};
use crate::preferences::ActivityDisplayMode;

/// Transforms a `Turn`'s raw items into clean ChatGPT/Codex-style display blocks.
pub fn group_turn_items(turn: &Turn, mode: ActivityDisplayMode, lang: Language) -> Vec<TimelineDisplayBlock>
{
    let mut blocks = Vec::new();
    let mut pending_steps: Vec<ActivityStep> = Vec::new();
    let mut edited_files: Vec<EditedFileEntry> = Vec::new();
    let mut group_idx = 0usize;
    let total_items = turn.items.len();

    let flush_steps = |steps: &mut Vec<ActivityStep>, blocks: &mut Vec<TimelineDisplayBlock>, gidx: &mut usize| {
        if steps.is_empty() {
            return;
        }
        if mode == ActivityDisplayMode::FinalResponseOnly {
            steps.clear();
            return;
        }
        *gidx += 1;
        let taken = std::mem::take(steps);
        let is_running = taken.iter().any(|s| s.is_running);
        let summary_label = summarize_activity_group(&taken, lang);
        blocks.push(TimelineDisplayBlock::ActivityGroup {
            group_id: format!("act-{}-{}", turn.id, *gidx),
            summary_label,
            is_running,
            steps: taken,
        });
    };

    for (item_idx, item) in turn.items.iter().enumerate() {
        match item {
            CanonicalTimelineItem::Reasoning {
                id, summary, content_markdown, ..
            } => {
                // Reasoning is actively in progress only while the turn is running AND no subsequent
                // tool call, question, approval, or assistant response has started after it.
                let is_running = turn.status == TurnStatus::Running && item_idx + 1 == total_items;
                let heading = if !summary.trim().is_empty() {
                    summary.clone()
                } else if is_running {
                    i18n::pick(lang, "正在思考…", "Thinking…").to_owned()
                } else {
                    i18n::text(lang, "timeline.reasoning").to_owned()
                };
                pending_steps.push(ActivityStep {
                    id: id.clone(),
                    label: heading,
                    is_running,
                    is_error: false,
                    detail: ActivityStepKind::Reasoning {
                        summary: summary.clone(),
                        content_markdown: content_markdown.clone(),
                    },
                });
            }
            CanonicalTimelineItem::ToolCall {
                id,
                tool_name,
                tool_kind,
                title,
                args,
                output,
                status,
                duration_ms,
            } => {
                let label = format_tool_step_label(tool_name, *tool_kind, title, args, lang);
                let args_pretty = if args.is_null() {
                    String::new()
                } else if let Some(s) = args.as_str() {
                    s.to_owned()
                } else {
                    serde_json::to_string_pretty(args).unwrap_or_else(|_| args.to_string())
                };
                pending_steps.push(ActivityStep {
                    id: id.clone(),
                    label,
                    is_running: matches!(status, ToolCallStatus::Running | ToolCallStatus::Pending),
                    is_error: *status == ToolCallStatus::Failed,
                    detail: ActivityStepKind::ToolCall {
                        tool_name: tool_name.clone(),
                        tool_kind: *tool_kind,
                        args_pretty,
                        output: output.clone(),
                        status: *status,
                        duration_ms: *duration_ms,
                    },
                });
            }
            CanonicalTimelineItem::SubagentRun { id, role, status, summary, .. } => {
                let role_label = if role.trim().is_empty() { "Subagent" } else { role.as_str() };
                let label = match lang {
                    Language::ZhCn => format!("子代理 · {role_label}"),
                    Language::English => format!("Subagent · {role_label}"),
                };
                pending_steps.push(ActivityStep {
                    id: id.clone(),
                    label,
                    is_running: matches!(status, ToolCallStatus::Running | ToolCallStatus::Pending),
                    is_error: *status == ToolCallStatus::Failed,
                    detail: ActivityStepKind::SubagentRun {
                        role: role_label.to_owned(),
                        status: *status,
                        summary: summary.clone(),
                    },
                });
            }
            CanonicalTimelineItem::UserMessage {
                id,
                text,
                attachments,
                browser_annotations,
            } => {
                flush_steps(&mut pending_steps, &mut blocks, &mut group_idx);
                let cleaned = clean_user_display_text(text);
                if cleaned.is_empty() && attachments.is_empty() && browser_annotations.is_empty() {
                    continue;
                }
                if attachments.is_empty() && browser_annotations.is_empty() {
                    match classify_ephemeral_control_command(&cleaned) {
                        Some(EphemeralCommandKind::Compact) => {
                            let status = compact_status_from_turn(turn.status);
                            let detail = if status == CompactStatus::Failed { turn.error.clone() } else { None };
                            upsert_compact_block(
                                &mut blocks,
                                format!("cmp-{id}"),
                                status,
                                compact_label(status, lang),
                                detail,
                                matches!(status, CompactStatus::Cancelled | CompactStatus::Failed).then(|| cleaned.clone()),
                            );
                            continue;
                        }
                        Some(EphemeralCommandKind::Hidden) => {
                            if !matches!(turn.status, TurnStatus::Completed) {
                                let status = compact_status_from_turn(turn.status);
                                let cmd_word = cleaned.split_whitespace().next().unwrap_or(&cleaned);
                                let label = ephemeral_cmd_status_label(cmd_word, status, lang);
                                let detail = if status == CompactStatus::Failed { turn.error.clone() } else { None };
                                blocks.push(TimelineDisplayBlock::CompactDivider {
                                    id: format!("cmd-{id}"),
                                    status,
                                    label,
                                    detail,
                                    retry_command: matches!(status, CompactStatus::Cancelled | CompactStatus::Failed).then(|| cleaned.clone()),
                                });
                            }
                            continue;
                        }
                        None => {}
                    }
                }
                blocks.push(TimelineDisplayBlock::UserMessage {
                    id: id.clone(),
                    turn_id: turn.id.clone(),
                    text: cleaned,
                    attachments: attachments.clone(),
                    browser_annotations: browser_annotations.clone(),
                    branch_info: turn.branch_info.clone(),
                });
            }
            CanonicalTimelineItem::AssistantMarkdown { id, markdown } => {
                if markdown.trim().is_empty() {
                    continue;
                }
                flush_steps(&mut pending_steps, &mut blocks, &mut group_idx);
                blocks.push(TimelineDisplayBlock::AssistantMarkdown {
                    id: id.clone(),
                    markdown: markdown.clone(),
                });
            }
            CanonicalTimelineItem::FileDiff {
                path,
                patch_unified,
                additions,
                deletions,
                ..
            } => {
                if let Some(existing) = edited_files.iter_mut().find(|f| f.path == *path) {
                    existing.additions = *additions;
                    existing.deletions = *deletions;
                    if !patch_unified.is_empty() {
                        existing.patch_unified = patch_unified.clone();
                    }
                } else {
                    edited_files.push(EditedFileEntry {
                        path: path.clone(),
                        patch_unified: patch_unified.clone(),
                        additions: *additions,
                        deletions: *deletions,
                    });
                }
            }
            CanonicalTimelineItem::ApprovalRequest {
                id,
                scope,
                title,
                command_or_diff,
                resolution,
                ..
            } => {
                // Unresolved approvals float above the Composer (`approval_card.rs`); resolved
                // approvals fold directly into the active thinking/activity chain so multiple
                // mid-turn approvals converge cleanly instead of fragmenting the timeline (`#22`).
                if let Some(res) = resolution {
                    let is_denied = is_denied_approval_option(&res.option_id);
                    let res_label = localized_approval_resolution_label(&res.option_id, lang);
                    let short_title = compact_inline_title(title, 64);
                    let label = if short_title.is_empty() { res_label } else { format!("{res_label} · {short_title}") };
                    pending_steps.push(ActivityStep {
                        id: id.clone(),
                        label,
                        is_running: false,
                        is_error: is_denied,
                        detail: ActivityStepKind::Approval {
                            scope: scope.clone(),
                            title: title.clone(),
                            command_or_diff: command_or_diff.clone(),
                            option_id: res.option_id.clone(),
                            is_denied,
                        },
                    });
                }
            }
            CanonicalTimelineItem::UserQuestionRequest {
                id, title, questions, resolution, ..
            } => {
                flush_steps(&mut pending_steps, &mut blocks, &mut group_idx);
                // Active/unresolved questions float cleanly above the composer; once answered or
                // skipped they appear inline in the timeline as a compact resolved Q&A summary.
                if let Some(res) = resolution {
                    blocks.push(TimelineDisplayBlock::QuestionSummary {
                        id: id.clone(),
                        title: title.clone(),
                        questions: questions.clone(),
                        resolution: res.clone(),
                    });
                }
            }
            CanonicalTimelineItem::BrowserSnapshot {
                id,
                tab_id,
                url,
                image_ref,
                console_errors_count,
            } => {
                flush_steps(&mut pending_steps, &mut blocks, &mut group_idx);
                blocks.push(TimelineDisplayBlock::BrowserSnapshot {
                    id: id.clone(),
                    tab_id: tab_id.clone(),
                    url: url.clone(),
                    image_ref: image_ref.clone(),
                    console_errors_count: *console_errors_count,
                });
            }
            CanonicalTimelineItem::SystemNotice { id, level, message, code } => {
                flush_steps(&mut pending_steps, &mut blocks, &mut group_idx);
                blocks.push(TimelineDisplayBlock::SystemNotice {
                    id: id.clone(),
                    level: *level,
                    message: message.clone(),
                    code: *code,
                });
            }
            CanonicalTimelineItem::ContextCompaction {
                id,
                status,
                tokens_before,
                tokens_after,
                error,
            } => {
                flush_steps(&mut pending_steps, &mut blocks, &mut group_idx);
                let resolved = resolve_compact_status(*status, turn.status);
                let detail = match resolved {
                    CompactStatus::Failed => error.clone().or_else(|| turn.error.clone()),
                    CompactStatus::Completed => format_compact_tokens(*tokens_before, *tokens_after),
                    _ => None,
                };
                upsert_compact_block(
                    &mut blocks,
                    id.clone(),
                    resolved,
                    compact_label(resolved, lang),
                    detail,
                    matches!(resolved, CompactStatus::Cancelled | CompactStatus::Failed).then(|| "/compact".to_owned()),
                );
            }
        }
    }
    flush_steps(&mut pending_steps, &mut blocks, &mut group_idx);
    if !edited_files.is_empty() {
        let total_additions = edited_files.iter().fold(0u32, |acc, f| acc.saturating_add(f.additions));
        let total_deletions = edited_files.iter().fold(0u32, |acc, f| acc.saturating_add(f.deletions));
        blocks.push(TimelineDisplayBlock::EditedFilesCard {
            turn_id: turn.id.clone(),
            files: edited_files,
            total_additions,
            total_deletions,
        });
    }
    blocks
}

fn summarize_activity_group(steps: &[ActivityStep], lang: Language) -> String
{
    if let Some(running) = steps.iter().rev().find(|s| s.is_running) {
        if let ActivityStepKind::Reasoning { summary, .. } = &running.detail {
            let trimmed = summary.trim();
            return match (lang, trimmed.is_empty()) {
                (Language::ZhCn, true) => "正在思考…".to_owned(),
                (Language::English, true) => "Thinking…".to_owned(),
                (Language::ZhCn, false) => format!("正在思考 · {trimmed}…"),
                (Language::English, false) => format!("Thinking · {trimmed}…"),
            };
        }
        return match lang {
            Language::ZhCn => format!("正在执行 · {}…", running.label),
            Language::English => format!("Working · {}…", running.label),
        };
    }

    let mut reasoned = 0usize;
    let mut reads = 0usize;
    let mut edits = 0usize;
    let mut cmds = 0usize;
    let mut searches = 0usize;
    let mut subagents = 0usize;
    let mut approvals_allowed = 0usize;
    let mut approvals_denied = 0usize;
    let mut others = 0usize;

    for s in steps {
        match &s.detail {
            ActivityStepKind::Reasoning { .. } => reasoned += 1,
            ActivityStepKind::SubagentRun { .. } => subagents += 1,
            ActivityStepKind::Approval { is_denied, .. } => {
                if *is_denied {
                    approvals_denied += 1;
                } else {
                    approvals_allowed += 1;
                }
            }
            ActivityStepKind::ToolCall { tool_kind, tool_name, .. } => match tool_kind {
                ToolCallKind::FileRead => reads += 1,
                ToolCallKind::FileWrite => edits += 1,
                ToolCallKind::Command => cmds += 1,
                ToolCallKind::Search => searches += 1,
                _ => match tool_name.to_ascii_lowercase().as_str() {
                    "read_file" | "read" => reads += 1,
                    "write_file" | "edit_file" | "edit" | "write" => edits += 1,
                    "run_command" | "bash" => cmds += 1,
                    "search_web" | "grep" | "find" => searches += 1,
                    _ => others += 1,
                },
            },
        }
    }

    if steps.len() == 1 && matches!(steps[0].detail, ActivityStepKind::Approval { .. }) {
        return steps[0].label.clone();
    }

    let mut parts = Vec::new();
    match lang {
        Language::ZhCn => {
            if reasoned > 0 {
                parts.push("已思考".to_owned());
            }
            if reads > 0 {
                parts.push(format!("查阅 {reads} 个文件"));
            }
            if edits > 0 {
                parts.push(format!("修改 {edits} 个文件"));
            }
            if cmds > 0 {
                parts.push(format!("执行 {cmds} 条命令"));
            }
            if searches > 0 {
                parts.push(format!("检索 {searches} 次"));
            }
            if subagents > 0 {
                parts.push(format!("{subagents} 个子代理"));
            }
            if approvals_allowed > 0 {
                parts.push(format!("已审批 {approvals_allowed} 项"));
            }
            if approvals_denied > 0 {
                parts.push(format!("已拒绝 {approvals_denied} 项"));
            }
            if others > 0 {
                parts.push(format!("{others} 次工具调用"));
            }
            if parts.is_empty() {
                format!("{} 个步骤", steps.len())
            } else {
                parts.join(" · ")
            }
        }
        Language::English => {
            if reasoned > 0 {
                parts.push("Thought".to_owned());
            }
            if reads > 0 {
                parts.push(format!("read {reads} file{}", if reads == 1 { "" } else { "s" }));
            }
            if edits > 0 {
                parts.push(format!("edited {edits} file{}", if edits == 1 { "" } else { "s" }));
            }
            if cmds > 0 {
                parts.push(format!("ran {cmds} command{}", if cmds == 1 { "" } else { "s" }));
            }
            if searches > 0 {
                parts.push(format!("{searches} search{}", if searches == 1 { "" } else { "es" }));
            }
            if subagents > 0 {
                parts.push(format!("{subagents} subagent{}", if subagents == 1 { "" } else { "s" }));
            }
            if approvals_allowed > 0 {
                parts.push(format!("{approvals_allowed} approval{}", if approvals_allowed == 1 { "" } else { "s" }));
            }
            if approvals_denied > 0 {
                parts.push(format!("{approvals_denied} denied"));
            }
            if others > 0 {
                parts.push(format!("{others} tool call{}", if others == 1 { "" } else { "s" }));
            }
            if parts.is_empty() {
                format!("{} steps", steps.len())
            } else {
                parts.join(" · ")
            }
        }
    }
}
