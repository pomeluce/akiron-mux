//! Content-accurate timeline cache signature (`L2`).
//!
//! Hashes turn metadata, branch info, and item content (not just byte lengths) so equal-length
//! edits, tool output replacements, or approval `option_id` changes always invalidate cached
//! `TimelineDisplayBlock`s.

use std::hash::{DefaultHasher, Hash, Hasher};

use akmux_protocol::{CanonicalTimelineItem, Turn};

pub fn compute_turns_signature(turns: &[Turn]) -> u64
{
    let mut h = DefaultHasher::new();
    turns.len().hash(&mut h);
    for turn in turns {
        turn.id.hash(&mut h);
        turn.parent_turn_id.hash(&mut h);
        if let Some(ref bi) = turn.branch_info {
            1u8.hash(&mut h);
            bi.sibling_index.hash(&mut h);
            bi.sibling_count.hash(&mut h);
            bi.prev_turn_id.hash(&mut h);
            bi.next_turn_id.hash(&mut h);
        } else {
            0u8.hash(&mut h);
        }
        (turn.status as u8).hash(&mut h);
        turn.error.hash(&mut h);
        turn.items.len().hash(&mut h);
        for item in &turn.items {
            item.id().hash(&mut h);
            match item {
                CanonicalTimelineItem::UserMessage {
                    text,
                    attachments,
                    browser_annotations,
                    ..
                } => {
                    1u8.hash(&mut h);
                    text.hash(&mut h);
                    attachments.len().hash(&mut h);
                    for a in attachments {
                        a.id.hash(&mut h);
                        a.file_name.hash(&mut h);
                    }
                    browser_annotations.len().hash(&mut h);
                    for b in browser_annotations {
                        b.selector.hash(&mut h);
                    }
                }
                CanonicalTimelineItem::Reasoning { summary, content_markdown, .. } => {
                    2u8.hash(&mut h);
                    summary.hash(&mut h);
                    content_markdown.hash(&mut h);
                }
                CanonicalTimelineItem::AssistantMarkdown { markdown, .. } => {
                    3u8.hash(&mut h);
                    markdown.hash(&mut h);
                }
                CanonicalTimelineItem::ToolCall {
                    tool_name,
                    title,
                    status,
                    output,
                    duration_ms,
                    ..
                } => {
                    4u8.hash(&mut h);
                    tool_name.hash(&mut h);
                    title.hash(&mut h);
                    (*status as u8).hash(&mut h);
                    output.hash(&mut h);
                    duration_ms.hash(&mut h);
                }
                CanonicalTimelineItem::FileDiff { path, additions, deletions, .. } => {
                    5u8.hash(&mut h);
                    path.hash(&mut h);
                    additions.hash(&mut h);
                    deletions.hash(&mut h);
                }
                CanonicalTimelineItem::ApprovalRequest {
                    scope,
                    title,
                    command_or_diff,
                    resolution,
                    ..
                } => {
                    6u8.hash(&mut h);
                    scope.hash(&mut h);
                    title.hash(&mut h);
                    command_or_diff.hash(&mut h);
                    match resolution {
                        Some(res) => {
                            1u8.hash(&mut h);
                            res.option_id.hash(&mut h);
                            res.resolved_at.hash(&mut h);
                        }
                        None => 0u8.hash(&mut h),
                    }
                }
                CanonicalTimelineItem::SubagentRun { role, status, summary, .. } => {
                    7u8.hash(&mut h);
                    role.hash(&mut h);
                    (*status as u8).hash(&mut h);
                    summary.hash(&mut h);
                }
                CanonicalTimelineItem::BrowserSnapshot { url, console_errors_count, .. } => {
                    8u8.hash(&mut h);
                    url.hash(&mut h);
                    console_errors_count.hash(&mut h);
                }
                CanonicalTimelineItem::SystemNotice { level, message, .. } => {
                    9u8.hash(&mut h);
                    (*level as u8).hash(&mut h);
                    message.hash(&mut h);
                }
                CanonicalTimelineItem::ContextCompaction {
                    status,
                    tokens_before,
                    tokens_after,
                    error,
                    ..
                } => {
                    10u8.hash(&mut h);
                    (*status as u8).hash(&mut h);
                    tokens_before.hash(&mut h);
                    tokens_after.hash(&mut h);
                    error.hash(&mut h);
                }
                CanonicalTimelineItem::UserQuestionRequest {
                    question_request_id,
                    questions,
                    resolution,
                    ..
                } => {
                    11u8.hash(&mut h);
                    question_request_id.hash(&mut h);
                    questions.len().hash(&mut h);
                    resolution.hash(&mut h);
                }
            }
        }
    }
    h.finish()
}

#[cfg(test)]
mod tests
{
    use akmux_protocol::*;

    use super::compute_turns_signature;

    #[test]
    fn signature_invalidates_on_equal_length_content_edits_and_approval_option_changes()
    {
        let mut turns = vec![Turn {
            id: "t1".into(),
            parent_turn_id: None,
            branch_info: None,
            status: TurnStatus::Completed,
            started_at: "2026-12-30T00:00:00Z".into(),
            completed_at: None,
            items: vec![
                CanonicalTimelineItem::AssistantMarkdown {
                    id: "a1".into(),
                    markdown: "hello world".into(),
                },
                CanonicalTimelineItem::ApprovalRequest {
                    id: "apr1".into(),
                    approval_id: "apr1".into(),
                    scope: "cmd".into(),
                    title: "Run".into(),
                    command_or_diff: "ls".into(),
                    options: vec![],
                    resolution: Some(ApprovalResolution {
                        option_id: "accept".into(),
                        resolved_at: "2026-12-30T00:00:01Z".into(),
                        resolved_by: None,
                        note: None,
                    }),
                },
            ],
            error: None,
        }];
        let sig1 = compute_turns_signature(&turns);

        // Same byte length (11 bytes) but different text MUST change signature.
        if let CanonicalTimelineItem::AssistantMarkdown { markdown, .. } = &mut turns[0].items[0] {
            *markdown = "world hello".into();
        }
        let sig2 = compute_turns_signature(&turns);
        assert_ne!(sig1, sig2);

        // Same `resolution.is_some()` but different `option_id` MUST change signature.
        if let CanonicalTimelineItem::ApprovalRequest { resolution: Some(res), .. } = &mut turns[0].items[1] {
            res.option_id = "decline".into();
        }
        let sig3 = compute_turns_signature(&turns);
        assert_ne!(sig2, sig3);
    }
}
