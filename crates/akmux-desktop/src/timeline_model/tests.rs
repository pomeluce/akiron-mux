use serde_json::json;

use super::*;

fn test_turn(id: &str, status: TurnStatus, items: Vec<CanonicalTimelineItem>) -> Turn
{
    Turn {
        id: id.into(),
        parent_turn_id: None,
        branch_info: None,
        status,
        started_at: "2026-12-28T00:00:00Z".into(),
        completed_at: None,
        items,
        error: None,
    }
}

#[test]
fn groups_consecutive_reasoning_and_tool_calls_and_hides_ephemeral_commands()
{
    let turns = vec![
        test_turn(
            "t0",
            TurnStatus::Completed,
            vec![
                CanonicalTimelineItem::UserMessage {
                    id: "u0".into(),
                    text: "/model gpt-5.4".into(),
                    attachments: vec![],
                    browser_annotations: vec![],
                },
                CanonicalTimelineItem::UserMessage {
                    id: "u0c".into(),
                    text: "/compact".into(),
                    attachments: vec![],
                    browser_annotations: vec![],
                },
            ],
        ),
        test_turn(
            "t1",
            TurnStatus::Completed,
            vec![
                CanonicalTimelineItem::UserMessage {
                    id: "u1".into(),
                    text: "<USER_REQUEST>\nFix bug\n</USER_REQUEST>\n<ADDITIONAL_METADATA>now</ADDITIONAL_METADATA>".into(),
                    attachments: vec![],
                    browser_annotations: vec![],
                },
                CanonicalTimelineItem::Reasoning {
                    id: "r1".into(),
                    summary: String::new(),
                    content_markdown: "Investigating...".into(),
                    collapsed_by_default: true,
                },
                CanonicalTimelineItem::ToolCall {
                    id: "tc1".into(),
                    tool_name: "read_file".into(),
                    tool_kind: ToolCallKind::FileRead,
                    title: "/home/dev/akmux/src/main.rs".into(),
                    args: json!({"Path": "/home/dev/akmux/src/main.rs"}),
                    output: String::new(),
                    status: ToolCallStatus::Completed,
                    duration_ms: Some(10),
                },
                CanonicalTimelineItem::ToolCall {
                    id: "tc2".into(),
                    tool_name: "run_command".into(),
                    tool_kind: ToolCallKind::Command,
                    title: "cargo test".into(),
                    args: json!({"CommandLine": "cargo test"}),
                    output: "ok".into(),
                    status: ToolCallStatus::Completed,
                    duration_ms: Some(50),
                },
                CanonicalTimelineItem::AssistantMarkdown {
                    id: "a1".into(),
                    markdown: "Fixed!".into(),
                },
            ],
        ),
    ];

    let blocks = build_thread_display_blocks(&turns, ActivityDisplayMode::CompactCollapsed, Language::ZhCn);
    assert_eq!(blocks.len(), 4);
    assert!(matches!(
        &blocks[0],
        TimelineDisplayBlock::CompactDivider {
            status: CompactStatus::Completed,
            label,
            ..
        } if label == "上下文已压缩"
    ));
    assert!(matches!(&blocks[1], TimelineDisplayBlock::UserMessage { text, .. } if text == "Fix bug"));
    match &blocks[2] {
        TimelineDisplayBlock::ActivityGroup { summary_label, steps, .. } => {
            assert_eq!(steps.len(), 3);
            assert!(summary_label.contains("已思考"));
            assert!(summary_label.contains("查阅 1 个文件"));
            assert!(summary_label.contains("执行 1 条命令"));
            assert_eq!(steps[1].label, "读取 src/main.rs");
        }
        other => panic!("expected ActivityGroup, got {other:?}"),
    }
    let anchors = extract_user_anchors(&blocks);
    assert_eq!(anchors.len(), 1);
    assert_eq!(anchors[0].block_index, 1);
    assert_eq!(anchors[0].preview, "Fix bug");
}

#[test]
fn aggregates_turn_file_diffs_into_chatgpt_edited_files_card()
{
    let turn = test_turn(
        "turn-edit-1",
        TurnStatus::Completed,
        vec![
            CanonicalTimelineItem::AssistantMarkdown {
                id: "a1".into(),
                markdown: "Updated two files.".into(),
            },
            CanonicalTimelineItem::FileDiff {
                id: "d1".into(),
                path: "src/main.rs".into(),
                patch_unified: String::new(),
                additions: 9,
                deletions: 0,
            },
            CanonicalTimelineItem::FileDiff {
                id: "d2".into(),
                path: "src/lib.rs".into(),
                patch_unified: String::new(),
                additions: 141,
                deletions: 28,
            },
        ],
    );
    let blocks = group_turn_items(&turn, ActivityDisplayMode::CompactCollapsed, Language::ZhCn);
    assert_eq!(blocks.len(), 2);
    match &blocks[1] {
        TimelineDisplayBlock::EditedFilesCard {
            turn_id,
            files,
            total_additions,
            total_deletions,
        } => {
            assert_eq!(turn_id, "turn-edit-1");
            assert_eq!(files.len(), 2);
            assert_eq!(*total_additions, 150);
            assert_eq!(*total_deletions, 28);
        }
        other => panic!("expected EditedFilesCard, got {other:?}"),
    }
}

#[test]
fn compact_divider_tracks_dynamic_running_completed_cancelled_and_failed_states()
{
    let turns = vec![
        test_turn(
            "t-run",
            TurnStatus::Running,
            vec![CanonicalTimelineItem::ContextCompaction {
                id: "cmp-run".into(),
                status: ToolCallStatus::Running,
                tokens_before: None,
                tokens_after: None,
                error: None,
            }],
        ),
        test_turn(
            "t-done",
            TurnStatus::Completed,
            vec![CanonicalTimelineItem::ContextCompaction {
                id: "cmp-done".into(),
                status: ToolCallStatus::Completed,
                tokens_before: Some(150_000),
                tokens_after: Some(32_000),
                error: None,
            }],
        ),
        test_turn(
            "t-cancel",
            TurnStatus::Cancelled,
            vec![CanonicalTimelineItem::UserMessage {
                id: "u-cancel".into(),
                text: "/compact focus on tests".into(),
                attachments: vec![],
                browser_annotations: vec![],
            }],
        ),
        Turn {
            id: "t-fail".into(),
            parent_turn_id: None,
            branch_info: None,
            status: TurnStatus::Failed,
            started_at: "2026-12-28T00:03:00Z".into(),
            completed_at: None,
            items: vec![CanonicalTimelineItem::ContextCompaction {
                id: "cmp-fail".into(),
                status: ToolCallStatus::Failed,
                tokens_before: None,
                tokens_after: None,
                error: Some("network reset".into()),
            }],
            error: Some("network reset".into()),
        },
    ];

    let blocks = build_thread_display_blocks(&turns, ActivityDisplayMode::CompactCollapsed, Language::ZhCn);
    // Exactly 4 blocks: failed compaction absorbs turn.error without duplicating a TurnError box.
    assert_eq!(blocks.len(), 4);
    assert!(matches!(
        &blocks[0],
        TimelineDisplayBlock::CompactDivider {
            status: CompactStatus::Running,
            label,
            retry_command: None,
            ..
        } if label == "正在压缩上下文…"
    ));
    assert!(matches!(
        &blocks[1],
        TimelineDisplayBlock::CompactDivider {
            status: CompactStatus::Completed,
            label,
            detail: Some(tok),
            retry_command: None,
            ..
        } if label == "上下文已压缩" && tok == "150.0K → 32.0K"
    ));
    assert!(matches!(
        &blocks[2],
        TimelineDisplayBlock::CompactDivider {
            status: CompactStatus::Cancelled,
            label,
            retry_command: Some(cmd),
            ..
        } if label == "上下文压缩已中断" && cmd == "/compact focus on tests"
    ));
    assert!(matches!(
        &blocks[3],
        TimelineDisplayBlock::CompactDivider {
            status: CompactStatus::Failed,
            label,
            detail: Some(err),
            retry_command: Some(cmd),
            ..
        } if label == "上下文压缩失败" && err == "network reset" && cmd == "/compact"
    ));
}

#[test]
fn streaming_reasoning_shows_thinking_while_in_progress_and_thought_once_finished()
{
    let mut turn = Turn {
        id: "t-think".into(),
        parent_turn_id: None,
        branch_info: None,
        status: TurnStatus::Running,
        started_at: "2026-12-28T00:00:00Z".into(),
        completed_at: None,
        items: vec![
            CanonicalTimelineItem::UserMessage {
                id: "u1".into(),
                text: "Explain this architecture".into(),
                attachments: vec![],
                browser_annotations: vec![],
            },
            CanonicalTimelineItem::Reasoning {
                id: "r1".into(),
                summary: String::new(),
                content_markdown: "Reading modules...".into(),
                collapsed_by_default: true,
            },
        ],
        error: None,
    };

    // 1. While turn is Running and reasoning is still trailing -> "正在思考…" (is_running = true).
    let running_blocks = group_turn_items(&turn, ActivityDisplayMode::CompactCollapsed, Language::ZhCn);
    assert!(matches!(
        &running_blocks[1],
        TimelineDisplayBlock::ActivityGroup {
            summary_label,
            is_running: true,
            ..
        } if summary_label == "正在思考…"
    ));

    // 2. Once assistant output begins (even while turn is still Running) -> transitions to "已思考" (is_running = false).
    turn.items.push(CanonicalTimelineItem::AssistantMarkdown {
        id: "a1".into(),
        markdown: "Here is how it works".into(),
    });
    let after_reply_blocks = group_turn_items(&turn, ActivityDisplayMode::CompactCollapsed, Language::ZhCn);
    assert!(matches!(
        &after_reply_blocks[1],
        TimelineDisplayBlock::ActivityGroup {
            summary_label,
            is_running: false,
            ..
        } if summary_label == "已思考"
    ));

    // 3. Turn completed with only reasoning also transitions to "已思考".
    turn.items.pop();
    turn.status = TurnStatus::Completed;
    let completed_blocks = group_turn_items(&turn, ActivityDisplayMode::CompactCollapsed, Language::ZhCn);
    assert!(matches!(
        &completed_blocks[1],
        TimelineDisplayBlock::ActivityGroup {
            summary_label,
            is_running: false,
            ..
        } if summary_label == "已思考"
    ));
}

#[test]
fn pending_question_floats_outside_timeline_and_resolved_question_renders_summary()
{
    let q = UserQuestionItem {
        id: "db".into(),
        header: "Storage".into(),
        question: "Which database?".into(),
        options: vec![QuestionOption {
            label: "SQLite".into(),
            description: "Embedded".into(),
        }],
        is_multi_select: false,
        allow_other: true,
        is_secret: false,
        placeholder: None,
        prefill: None,
    };
    let mut turns = vec![Turn {
        id: "t-q".into(),
        parent_turn_id: None,
        branch_info: None,
        status: TurnStatus::WaitingApproval,
        started_at: "2026-12-28T00:00:00Z".into(),
        completed_at: None,
        items: vec![CanonicalTimelineItem::UserQuestionRequest {
            id: "q-1".into(),
            question_request_id: "q-1".into(),
            title: "Storage".into(),
            questions: vec![q],
            resolution: None,
        }],
        error: None,
    }];

    // Unresolved -> returned for floating card above composer, not duplicated in timeline blocks.
    assert!(find_pending_question_request(&turns).is_some());
    assert!(build_thread_display_blocks(&turns, ActivityDisplayMode::CompactCollapsed, Language::ZhCn).is_empty());

    // Resolved -> leaves floating card and appears cleanly as a QuestionSummary block in timeline.
    if let CanonicalTimelineItem::UserQuestionRequest { resolution, .. } = &mut turns[0].items[0] {
        *resolution = Some(QuestionResolution {
            answers: vec![QuestionAnswerEntry {
                question_id: "db".into(),
                answers: vec!["SQLite".into()],
            }],
            cancelled: false,
            resolved_at: "2026-12-28T00:01:00Z".into(),
            resolved_by: Some("user".into()),
        });
    }
    assert!(find_pending_question_request(&turns).is_none());
    let blocks = build_thread_display_blocks(&turns, ActivityDisplayMode::CompactCollapsed, Language::ZhCn);
    assert_eq!(blocks.len(), 1);
    assert!(matches!(&blocks[0], TimelineDisplayBlock::QuestionSummary { title, .. } if title == "Storage"));
}

#[test]
fn pending_approval_floats_above_composer_even_during_reasoning_and_wraps_long_tokens()
{
    let mut turns = vec![test_turn(
        "t-apr",
        TurnStatus::WaitingApproval,
        vec![
            CanonicalTimelineItem::Reasoning {
                id: "r-1".into(),
                summary: String::new(),
                content_markdown: "Planning shell execution".into(),
                collapsed_by_default: true,
            },
            CanonicalTimelineItem::ApprovalRequest {
                id: "apr-1".into(),
                approval_id: "apr-1".into(),
                scope: "item/commandExecution/requestApproval".into(),
                title: "Execute command: cargo test".into(),
                command_or_diff: "cargo test --workspace".into(),
                options: vec![
                    ApprovalOption {
                        option_id: "accept".into(),
                        label: "Allow once".into(),
                        kind: ApprovalOptionKind::AllowOnce,
                    },
                    ApprovalOption {
                        option_id: "decline".into(),
                        label: "Deny".into(),
                        kind: ApprovalOptionKind::DenyOnce,
                    },
                ],
                resolution: None,
            },
        ],
    )];

    // Unresolved approval MUST be surfaced by `find_pending_approval_request` and NOT trapped in timeline blocks.
    let pending = find_pending_approval_request(&turns).expect("pending approval detected");
    assert_eq!(pending.approval_id, "apr-1");
    assert_eq!(pending.pending_count, 1);
    let blocks = build_thread_display_blocks(&turns, ActivityDisplayMode::CompactCollapsed, Language::ZhCn);
    assert_eq!(blocks.len(), 1);
    assert!(matches!(&blocks[0], TimelineDisplayBlock::ActivityGroup { .. }));

    // Resolved approval leaves the floating card and converges into the SAME ActivityGroup
    // along with subsequent tool calls & further approvals so the thinking chain stays 1 compact row (`#22`).
    if let CanonicalTimelineItem::ApprovalRequest { resolution, .. } = &mut turns[0].items[1] {
        *resolution = Some(ApprovalResolution {
            option_id: "accept".into(),
            resolved_at: "2026-12-28T00:01:00Z".into(),
            resolved_by: Some("user".into()),
            note: None,
        });
    }
    turns[0].items.push(CanonicalTimelineItem::ToolCall {
        id: "tc-after-apr".into(),
        tool_name: "run_command".into(),
        tool_kind: ToolCallKind::Command,
        title: "cargo test --workspace".into(),
        args: json!({"command": "cargo test --workspace"}),
        output: "ok".into(),
        status: ToolCallStatus::Completed,
        duration_ms: Some(120),
    });
    turns[0].items.push(CanonicalTimelineItem::ApprovalRequest {
        id: "apr-2".into(),
        approval_id: "apr-2".into(),
        scope: "item/fileChange/requestApproval".into(),
        title: "Approve file changes".into(),
        command_or_diff: "src/lib.rs".into(),
        options: vec![],
        resolution: Some(ApprovalResolution {
            option_id: "acceptForSession".into(),
            resolved_at: "2026-12-28T00:01:05Z".into(),
            resolved_by: Some("user".into()),
            note: None,
        }),
    });
    turns[0].items.push(CanonicalTimelineItem::ToolCall {
        id: "tc-edit".into(),
        tool_name: "edit_file".into(),
        tool_kind: ToolCallKind::FileWrite,
        title: "src/lib.rs".into(),
        args: json!({"path": "src/lib.rs"}),
        output: String::new(),
        status: ToolCallStatus::Completed,
        duration_ms: Some(25),
    });
    turns[0].status = TurnStatus::Completed;

    assert!(find_pending_approval_request(&turns).is_none());
    let resolved_blocks = build_thread_display_blocks(&turns, ActivityDisplayMode::CompactCollapsed, Language::ZhCn);
    assert_eq!(resolved_blocks.len(), 1, "reasoning + approvals + tool calls must converge into 1 ActivityGroup");
    match &resolved_blocks[0] {
        TimelineDisplayBlock::ActivityGroup { summary_label, steps, .. } => {
            assert_eq!(steps.len(), 5);
            assert!(summary_label.contains("已思考"));
            assert!(summary_label.contains("修改 1 个文件"));
            assert!(summary_label.contains("执行 1 条命令"));
            assert!(summary_label.contains("已审批 2 项"));
            assert!(matches!(steps[1].detail, ActivityStepKind::Approval { is_denied: false, .. }));
        }
        other => panic!("expected converged ActivityGroup, got {other:?}"),
    }

    // Unbroken long command / path wrapping must split cleanly without panicking on UTF-8.
    let long_path = format!("/nix/store/{}-超长路径测试", "a".repeat(90));
    let wrapped = wrap_long_unbroken_lines(&long_path, 40);
    assert!(wrapped.contains('\n'));
    assert!(wrapped.lines().all(|l| l.chars().count() <= 40));
}
