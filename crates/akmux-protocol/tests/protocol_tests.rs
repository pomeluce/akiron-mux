use akmux_protocol::*;
use serde_json::{json, Map};

#[test]
fn all_nine_canonical_timeline_items_roundtrip_json()
{
    let items = vec![
        CanonicalTimelineItem::UserMessage {
            id: "i1".into(),
            text: "Hello world".into(),
            attachments: vec![AttachmentRef {
                id: "a1".into(),
                file_name: "notes.md".into(),
                host_path: "/tmp/notes.md".into(),
                mime_type: "text/markdown".into(),
                size_bytes: 128,
                sha256: "abc".into(),
            }],
            browser_annotations: vec![BrowserAnnotation {
                url: "http://127.0.0.1:3000".into(),
                selector: "#submit".into(),
                tag_name: "button".into(),
                text_snippet: "Submit".into(),
                screenshot_ref: None,
                styles: Map::new(),
            }],
        },
        CanonicalTimelineItem::Reasoning {
            id: "i2".into(),
            summary: "Planning".into(),
            content_markdown: "Step 1".into(),
            collapsed_by_default: true,
        },
        CanonicalTimelineItem::AssistantMarkdown {
            id: "i3".into(),
            markdown: "```rust\nfn main() {}\n```".into(),
        },
        CanonicalTimelineItem::ToolCall {
            id: "i4".into(),
            tool_name: "run_command".into(),
            tool_kind: ToolCallKind::Command,
            title: "cargo test".into(),
            args: json!({"cmd": "cargo test"}),
            output: "ok".into(),
            status: ToolCallStatus::Completed,
            duration_ms: Some(420),
        },
        CanonicalTimelineItem::FileDiff {
            id: "i5".into(),
            path: "src/lib.rs".into(),
            patch_unified: "@@ -1 +1 @@\n-old\n+new\n".into(),
            additions: 1,
            deletions: 1,
        },
        CanonicalTimelineItem::ApprovalRequest {
            id: "i6".into(),
            approval_id: "apr-1".into(),
            scope: "command".into(),
            title: "Run echo".into(),
            command_or_diff: "echo hi".into(),
            options: vec![
                ApprovalOption {
                    option_id: "allow".into(),
                    label: "Allow".into(),
                    kind: ApprovalOptionKind::AllowOnce,
                },
                ApprovalOption {
                    option_id: "deny".into(),
                    label: "Deny".into(),
                    kind: ApprovalOptionKind::DenyOnce,
                },
            ],
            resolution: None,
        },
        CanonicalTimelineItem::SubagentRun {
            id: "i7".into(),
            subagent_id: "sub-1".into(),
            role: "Code Reviewer".into(),
            status: ToolCallStatus::Running,
            summary: "Checking seams".into(),
        },
        CanonicalTimelineItem::BrowserSnapshot {
            id: "i8".into(),
            tab_id: "tab-1".into(),
            url: "http://127.0.0.1:5173".into(),
            image_ref: Some("shot-1.png".into()),
            console_errors_count: 0,
        },
        CanonicalTimelineItem::SystemNotice {
            id: "i9".into(),
            level: NoticeLevel::Warning,
            message: "Schedule paused".into(),
            code: Some(DiagnosticCode::SchedulePausedOrphan),
        },
        CanonicalTimelineItem::ContextCompaction {
            id: "i10".into(),
            status: ToolCallStatus::Completed,
            tokens_before: Some(150_000),
            tokens_after: Some(32_000),
            error: None,
        },
        CanonicalTimelineItem::UserQuestionRequest {
            id: "i11".into(),
            question_request_id: "qreq-1".into(),
            title: "Clarify database".into(),
            questions: vec![UserQuestionItem {
                id: "q1".into(),
                header: "Storage".into(),
                question: "Which database?".into(),
                options: vec![QuestionOption {
                    label: "SQLite".into(),
                    description: "Embedded local file".into(),
                }],
                is_multi_select: false,
                allow_other: true,
                is_secret: false,
                placeholder: None,
                prefill: None,
            }],
            resolution: None,
        },
    ];

    assert_eq!(items.len(), 11);
    let json = serde_json::to_string(&items).unwrap();
    let decoded: Vec<CanonicalTimelineItem> = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, items);
    for (idx, item) in decoded.iter().enumerate() {
        assert_eq!(item.id(), format!("i{}", idx + 1));
    }
}

#[test]
fn framing_roundtrip_and_invalid_inputs_rejected()
{
    assert_eq!(BRIDGE_MAGIC, b"AKMXBRG1");
    assert_eq!(E2EE_PROLOGUE, b"akmux-e2ee/1");

    let ctrl = BridgeFrame::control(br#"{"id":1}"#.to_vec());
    let encoded = ctrl.encode().unwrap();
    let (decoded, consumed) = BridgeFrame::decode(&encoded).unwrap();
    assert_eq!(consumed, encoded.len());
    assert_eq!(decoded, ctrl);

    // Invalid channel
    assert_eq!(BridgeFrame::decode(&[9, 0, 0, 0, 0, 0, 0, 0]), Err(FramingError::InvalidChannel(9)));
    // Truncated header
    assert_eq!(BridgeFrame::decode(&[0, 0, 0]), Err(FramingError::TruncatedHeader));
    // Oversized frame rejected
    assert_eq!(
        BridgeFrame::decode(&[0, 0, 0, 0, 0x02, 0x00, 0x00, 0x00]),
        Err(FramingError::FrameTooLarge { size: 33_554_432 })
    );
}

#[test]
fn pairing_offer_fragment_uri_roundtrip_and_validation()
{
    let offer = PairingOffer {
        protocol_version: PROTOCOL_VERSION,
        host_id: "host-linux-1".into(),
        host_display_name: "Dev Workstation".into(),
        host_static_pubkey: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".into(),
        pairing_token: "tok-one-time".into(),
        direct_endpoints: vec!["192.168.1.50:48291".into(), "100.64.0.10:48291".into()],
        relay_url: Some("wss://relay.example.com".into()),
        expires_at: "2026-12-25T16:00:00Z".into(),
    };

    let uri = offer.encode_uri().unwrap();
    assert!(uri.starts_with("akmux://pair#offer="));
    assert!(!uri.contains("?offer="), "offer must live in URL fragment");
    let decoded = PairingOffer::decode_uri(&uri).unwrap();
    assert_eq!(decoded, offer);
    assert!(PairingOffer::decode_uri("https://example.com/pair").is_err());
}

#[test]
fn rpc_envelopes_tolerate_unknown_fields_and_redact_transient_secret()
{
    let secret = TransientSecretPayload {
        value: "sk-super-secret-value-12345".into(),
    };
    let debug = format!("{secret:?}");
    assert!(!debug.contains("sk-super-secret"));

    let raw_req = json!({
        "protocol_version": 1,
        "id": "req-abc",
        "request": {
            "method": "subscribe_events",
            "params": {
                "since_seq": 42,
                "future_field": true
            }
        }
    });
    let env: RpcRequestEnvelope = serde_json::from_value(raw_req).unwrap();
    assert_eq!(env.id, RpcId::String("req-abc".into()));
    assert_eq!(env.request, RpcRequest::SubscribeEvents { since_seq: 42 });

    // Reject unknown agent kind (specifically Claude Code must not parse)
    let claude_attempt: Result<AgentKind, _> = serde_json::from_str("\"claude_code\"");
    assert!(claude_attempt.is_err());

    // Multi-field boxed *Params variants MUST preserve exact `{"method": ..., "params": {...}}` wire format
    let raw_create = json!({
        "protocol_version": 3,
        "id": 7,
        "request": {
            "method": "create_thread",
            "params": {
                "agent": "codex",
                "space": "session",
                "title": "hello"
            }
        }
    });
    let decoded: RpcRequestEnvelope = serde_json::from_value(raw_create).unwrap();
    match decoded.request {
        RpcRequest::CreateThread(ref p) => {
            assert_eq!(p.agent, AgentKind::Codex);
            assert_eq!(p.title.as_deref(), Some("hello"));
        }
        other => panic!("unexpected request: {other:?}"),
    }
    let re_val = serde_json::to_value(&decoded).unwrap();
    assert_eq!(re_val["request"]["method"], "create_thread");
    assert_eq!(re_val["request"]["params"]["agent"], "codex");
}

#[test]
fn all_rpc_event_variants_roundtrip_json()
{
    let now = "2026-12-26T00:00:00Z".to_owned();
    let events = vec![
        RpcEvent::HostStatusChanged {
            status: HostStatus::Online,
            reason: Some("ready".into()),
        },
        RpcEvent::SessionGroupsUpdated {
            groups: vec![SessionGroup {
                id: "g1".into(),
                name: "Daily".into(),
                sort_order: 0,
                collapsed: false,
                created_at: now.clone(),
                updated_at: now.clone(),
            }],
        },
        RpcEvent::ProjectsUpdated {
            projects: vec![Project {
                id: "p1".into(),
                name: "akmux".into(),
                root_path: "/work/akmux".into(),
                alias: None,
                pinned: true,
                default_branch: Some("main".into()),
                current_branch: Some("main".into()),
                is_dirty: false,
                setup_hook: None,
                created_at: now.clone(),
                updated_at: now.clone(),
            }],
        },
        RpcEvent::ThreadUpdated(ThreadSummary {
            id: "t1".into(),
            host_id: "h1".into(),
            agent: AgentKind::Codex,
            native_session_id: None,
            title: "Test".into(),
            cwd: "/work".into(),
            space: ThreadSpace::Session,
            group_id: None,
            project_id: None,
            worktree_id: None,
            pinned: false,
            archived: false,
            read_only_history: false,
            is_live: false,
            active_turn_status: None,
            attention: AttentionState::None,
            pending_interaction: None,
            scheduled_task_count: 0,
            next_schedule_run_at: None,
            additions: 0,
            deletions: 0,
            updated_at: now.clone(),
        }),
        RpcEvent::ThreadDeleted { thread_id: "t1".into() },
        RpcEvent::TurnStarted {
            thread_id: "t1".into(),
            turn: Turn {
                id: "turn-1".into(),
                parent_turn_id: None,
                branch_info: None,
                status: TurnStatus::Running,
                started_at: now.clone(),
                completed_at: None,
                items: vec![],
                error: None,
            },
        },
        RpcEvent::TimelineItemUpserted {
            thread_id: "t1".into(),
            turn_id: "turn-1".into(),
            item: CanonicalTimelineItem::AssistantMarkdown {
                id: "a1".into(),
                markdown: "ok".into(),
            },
        },
        RpcEvent::TimelineTextDelta {
            thread_id: "t1".into(),
            turn_id: "turn-1".into(),
            item_id: "a1".into(),
            is_reasoning: false,
            delta: "hi".into(),
        },
        RpcEvent::TurnFinished {
            thread_id: "t1".into(),
            turn_id: "turn-1".into(),
            status: TurnStatus::Completed,
            error: None,
        },
        RpcEvent::ThreadQueueUpdated {
            thread_id: "t1".into(),
            queued_turns: vec![QueuedTurnPreview {
                turn_id: "turn-2".into(),
                text: "follow up".into(),
                attachments: vec![],
                browser_annotations: vec![],
            }],
        },
        RpcEvent::AttentionChanged {
            thread_id: "t1".into(),
            attention: AttentionState::Interaction,
        },
        RpcEvent::ProviderSnapshotsUpdated { snapshots: vec![] },
        RpcEvent::AutomationInboxUpdated {
            items: vec![AutomationInboxItem {
                id: "auto-1".into(),
                kind: AutomationInboxKind::ScheduleRun,
                title: "Daily".into(),
                status: ScheduleRunStatus::Completed,
                summary: "Done".into(),
                thread_id: None,
                task_id: None,
                needs_attention: false,
                updated_at: now,
            }],
        },
        RpcEvent::EnabledAgentsUpdated {
            agents: vec![AgentKind::Codex, AgentKind::Pi],
        },
        RpcEvent::SkillsUpdated { skills: vec![] },
        RpcEvent::ThreadsSnapshotReplaced { threads: vec![] },
        RpcEvent::ThreadUsageUpdated {
            thread_id: "t1".into(),
            usage: ThreadContextUsage {
                used_tokens: 1200,
                context_window: Some(128_000),
                input_tokens: Some(800),
                output_tokens: Some(400),
                cached_tokens: Some(200),
                estimated: false,
            },
        },
        RpcEvent::AntigravityModelConfigUpdated {
            config: AntigravityGlobalModelConfig {
                model: Some("gemini-2.5-pro".into()),
                reasoning_effort: Some("high".into()),
                native_model: None,
                orchestrator: None,
            },
        },
        RpcEvent::TerminalOutput {
            session_id: "term-1".into(),
            data_base64: "aGkK".into(),
        },
        RpcEvent::TerminalExited {
            session_id: "term-1".into(),
            exit_code: Some(0),
        },
        RpcEvent::WorkspaceFilesChanged { cwd: "/work/akmux".into() },
    ];

    for (idx, ev) in events.into_iter().enumerate() {
        let env = RpcEventEnvelope {
            event_seq: (idx + 1) as u64,
            host_id: "h1".into(),
            timestamp: "2026-12-26T00:00:00Z".into(),
            event: ev,
        };
        let encoded = serde_json::to_string(&env).expect("every RpcEvent variant must serialize in serde_json");
        let decoded: RpcEventEnvelope = serde_json::from_str(&encoded).expect("every RpcEvent variant must deserialize");
        assert_eq!(decoded, env);
    }
}

#[test]
fn typescript_definitions_cover_core_protocol_symbols_and_have_zero_drift()
{
    let ts = ts_export::generate_typescript_definitions();
    for expected in [
        "export const PROTOCOL_VERSION = 3",
        "export type ApprovalPermissionMode = \"plan\" | \"ask\" | \"auto_edit\" | \"full_access\";",
        "export const BRIDGE_MAGIC = \"AKMXBRG1\"",
        "export const E2EE_PROLOGUE = \"akmux-e2ee/1\"",
        "export type AgentKind = \"codex\" | \"antigravity\" | \"pi\" | (string & {});",
        "export type CanonicalTimelineItem =",
        "export interface PairingOffer",
        "export interface AuthorizedDeviceInfo",
        "export interface PushNotificationPayload",
        "export interface OpaquePushEnvelope",
        "export interface RpcEventEnvelope",
    ] {
        assert!(ts.contains(expected), "missing TS export: {expected}");
    }
    assert!(!ts.contains("claude_code"));

    let generated_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../mobile/src/sdk/generated/protocol.ts");
    if std::env::var("AKMUX_UPDATE_TS").as_deref() == Ok("1") {
        if let Some(parent) = generated_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&generated_path, &ts).unwrap();
    }
    let on_disk = std::fs::read_to_string(&generated_path).expect("mobile/src/sdk/generated/protocol.ts must exist; regenerate with AKMUX_UPDATE_TS=1");
    assert_eq!(
        on_disk.replace("\r\n", "\n"),
        ts,
        "mobile/src/sdk/generated/protocol.ts drifted from akmux-protocol::ts_export!"
    );
}

#[test]
fn browser_input_events_match_ts_union_tags()
{
    let cases = [
        json!({"kind": "mouse_click", "x": 10.0, "y": 20.0, "button": "left"}),
        json!({"kind": "mouse_move", "x": 15.0, "y": 25.0}),
        json!({"kind": "mouse_wheel", "x": 15.0, "y": 25.0, "delta_x": 0.0, "delta_y": 120.0}),
        json!({"kind": "key_down", "key": "Enter", "text": "\r"}),
        json!({"kind": "insert_text", "text": "hello"}),
    ];
    for val in cases {
        let parsed: BrowserInputEvent = serde_json::from_value(val).expect("BrowserInputEvent variant must match TS union");
        let re = serde_json::to_value(&parsed).unwrap();
        assert!(re.get("kind").is_some());
    }
}

#[test]
fn resolve_browser_target_preserves_unsafe_schemes_verbatim_without_search_exfiltration()
{
    let tpl = "https://www.google.com/search?q={query}";
    // Explicit dangerous schemes MUST NOT be rewritten into search queries (so BrowserManager strictly rejects them).
    assert_eq!(resolve_browser_target("javascript:alert(1)", tpl), "javascript:alert(1)");
    assert_eq!(resolve_browser_target("file:///etc/passwd", tpl), "file:///etc/passwd");
    assert_eq!(resolve_browser_target("data:text/html,<h1>x</h1>", tpl), "data:text/html,<h1>x</h1>");
    assert_eq!(resolve_browser_target("chrome://settings", tpl), "chrome://settings");
    // Case-insensitive http/https normalization
    assert_eq!(resolve_browser_target("HTTPS://Example.com/a", tpl), "https://Example.com/a");
    // Loopback & domain shorthand
    assert_eq!(resolve_browser_target("localhost:5173/app", tpl), "http://localhost:5173/app");
    assert_eq!(resolve_browser_target("example.com:8080/docs", tpl), "https://example.com:8080/docs");
    // Free-text search query
    assert_eq!(resolve_browser_target("rust gpui docs", tpl), "https://www.google.com/search?q=rust+gpui+docs");
    // Template validation
    assert!(validate_search_engine_template(tpl));
    assert!(!validate_search_engine_template("javascript:{query}"));
    assert!(!validate_search_engine_template("https://example.com/no-placeholder"));
}
