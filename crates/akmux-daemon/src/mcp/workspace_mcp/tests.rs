use akmux_protocol::*;
use serde_json::json;

use super::*;
use crate::mcp::McpToolHandler;
use crate::storage::{now_rfc3339, DaemonStorage};

#[tokio::test]
async fn workspace_mcp_enforces_opt_in_scope_redaction_and_token_budget()
{
    let storage = DaemonStorage::open_in_memory().unwrap();
    let g1 = storage.create_session_group("Allowed Group").unwrap();
    let g2 = storage.create_session_group("Private Group").unwrap();
    let _proj = storage.register_project("/work/secret-repo", None, "/tmp/sessions").unwrap();

    let now = now_rfc3339();
    let make_thread = |id: &str, host: &str, gid: &str, title: &str| ThreadSummary {
        id: id.into(),
        host_id: host.into(),
        agent: AgentKind::Codex,
        native_session_id: None,
        title: title.into(),
        cwd: "/tmp/s".into(),
        space: ThreadSpace::Session,
        group_id: Some(gid.into()),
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
    };

    storage.upsert_thread(&make_thread("t-ok", "local", &g1.id, "Daily standup"), None, None).unwrap();
    storage.upsert_thread(&make_thread("t-secret", "local", &g2.id, "Private HR notes"), None, None).unwrap();
    storage
        .upsert_thread(&make_thread("t-remote", "remote-1", &g1.id, "Other host thread"), None, None)
        .unwrap();

    // Inject synthetic API key & Bearer token into t-ok turn to prove redaction strips them!
    storage
        .save_turn(
            "t-ok",
            &Turn {
                id: "turn-1".into(),
                parent_turn_id: None,
                branch_info: None,
                status: TurnStatus::Completed,
                started_at: now.clone(),
                completed_at: Some(now.clone()),
                items: vec![
                    CanonicalTimelineItem::UserMessage {
                        id: "u1".into(),
                        text: "Authorization: Bearer super_secret_token_9999999999".into(),
                        attachments: vec![],
                        browser_annotations: vec![],
                    },
                    CanonicalTimelineItem::AssistantMarkdown {
                        id: "a1".into(),
                        markdown: "Using key sk-proj-abcdefghijklmnopqrstuvwxyz123456".into(),
                    },
                ],
                error: None,
            },
        )
        .unwrap();

    // 1. Disabled scope denies all calls
    let disabled = WorkspaceInspectionMcpServer::new("local", storage.clone(), WorkspaceInspectionScope::default());
    assert_eq!(disabled.list_tools().len(), 3);
    assert_eq!(disabled.call_tool("akmux_list_threads", json!({})).await.unwrap_err().0, -32001);

    // 2. Scoped ONLY to group g1 -> excludes g2, excludes remote-1, AND hides Projects in project_activity!
    let scoped = WorkspaceInspectionMcpServer::new(
        "local",
        storage.clone(),
        WorkspaceInspectionScope {
            enabled: true,
            lookback_hours: 12,
            project_ids: vec![],
            group_ids: vec![g1.id.clone()],
        },
    );
    let listed = scoped.call_tool("akmux_list_threads", json!({})).await.unwrap();
    assert_eq!(listed["total"].as_u64(), Some(1));
    assert_eq!(listed["threads"][0]["id"].as_str(), Some("t-ok"));

    let proj_act = scoped.call_tool("akmux_list_project_activity", json!({ "since_hours": 999 })).await.unwrap();
    assert_eq!(proj_act["projects"].as_array().unwrap().len(), 0);
    // Lookback clamped to scope's 12 hours!
    assert_eq!(proj_act["since_hours"].as_u64(), Some(12));

    // 3. Out-of-scope summary access rejected (-32003)
    let denied = scoped.call_tool("akmux_get_thread_summary", json!({ "thread_id": "t-secret" })).await.unwrap_err();
    assert_eq!(denied.0, -32003);

    // 4. In-scope summary redacts injected Bearer token & OpenAI API key!
    let summary = scoped.call_tool("akmux_get_thread_summary", json!({ "thread_id": "t-ok" })).await.unwrap();
    let text = summary.to_string();
    assert!(!text.contains("super_secret_token_9999999999"));
    assert!(!text.contains("sk-proj-abcdefghijklmnopqrstuvwxyz123456"));

    // 5. Tight budget triggers deterministic pagination/truncation
    for i in 0..8 {
        storage
            .upsert_thread(
                &make_thread(&format!("t-extra-{i}"), "local", &g1.id, &format!("Long title number {i} for budget test")),
                None,
                None,
            )
            .unwrap();
    }
    let tiny = WorkspaceInspectionMcpServer::new(
        "local",
        storage,
        WorkspaceInspectionScope {
            enabled: true,
            lookback_hours: 24,
            project_ids: vec![],
            group_ids: vec![g1.id],
        },
    )
    .with_budget_chars(300);
    let page = tiny.call_tool("akmux_list_threads", json!({ "limit": 20 })).await.unwrap();
    assert_eq!(page["truncated"].as_bool(), Some(true));
    assert!(page["next_offset"].as_u64().is_some());
}
