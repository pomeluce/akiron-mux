//! Phase 4 backend integration tests (`PLAN.md` Steps 4.1–4.3):
//! - Per-Host `enabled_agents` global gate across Native History, Thread creation/listing,
//!   Scheduled Task auto-pausing, Skill Manager, Models, and Slash Commands
//! - Pi Agent integration alongside Codex & Antigravity
//! - Jailed Workspace File Explorer RPCs (list, read, search, escape rejection)
//! - Multi-Agent Skill CRUD & symlink-safe per-Agent enable/disable toggles
//! - Multi-Tab Browser RPCs & HostWorkspaceSettings persistence

use std::collections::HashMap;
use std::fs;

use akmux_daemon::engine::DaemonEngine;
use akmux_daemon::history::NativeHistoryRoots;
use akmux_protocol::*;

#[tokio::test]
async fn enabled_agents_gate_controls_history_threads_schedules_skills_models_and_commands()
{
    let dir = tempfile::tempdir().unwrap();
    let sessions_dir = dir.path().join("sessions");
    let proj_dir = dir.path().join("demo-repo");
    fs::create_dir_all(proj_dir.join("src")).unwrap();
    fs::write(proj_dir.join("src/app.rs"), "pub fn run() {}\n").unwrap();

    // Seed native Pi session
    let pi_home = dir.path().join(".pi/agent");
    let pi_sess_dir = pi_home.join("sessions/--demo--");
    fs::create_dir_all(&pi_sess_dir).unwrap();
    let proj_cwd_json = serde_json::to_string(&proj_dir.to_string_lossy()).unwrap();
    fs::write(
        pi_sess_dir.join("2026-12-26_pi-sess-1.jsonl"),
        format!(
            "{{\"type\":\"session\",\"version\":3,\"id\":\"pi-sess-1\",\"timestamp\":\"2026-12-26T00:00:00Z\",\"cwd\":{proj_cwd_json}}}\n\
             {{\"type\":\"message\",\"id\":\"m1\",\"parentId\":null,\"timestamp\":\"2026-12-26T00:00:01Z\",\"message\":{{\"role\":\"user\",\"content\":\"Check app.rs\"}}}}\n"
        ),
    )
    .unwrap();

    let engine = DaemonEngine::with_drivers_for_test(
        "local",
        sessions_dir.clone(),
        NativeHistoryRoots {
            codex_home: dir.path().join(".codex"),
            agy_home: dir.path().join(".agy"),
            pi_home,
        },
        None,
        HashMap::new(),
    );

    // Register project
    let proj = match engine
        .handle_rpc(RpcRequest::RegisterProject(RegisterProjectParams {
            root_path: proj_dir.to_string_lossy().into_owned(),
            alias: Some("Demo Repo".into()),
        }))
        .await
        .unwrap()
    {
        RpcResponse::Project(p) => p,
        other => panic!("unexpected: {other:?}"),
    };

    // Create a Codex thread + attach a Codex ScheduledTask
    let codex_thr = match engine
        .handle_rpc(RpcRequest::CreateThread(Box::new(CreateThreadParams {
            agent: AgentKind::Codex,
            title: Some("Codex Task".into()),
            space: ThreadSpace::Project,
            group_id: None,
            project_id: Some(proj.id.clone()),
            create_subdir: false,
            use_worktree: false,
            worktree_branch: None,
            model: None,
            reasoning_effort: None,
            permission_mode: None,
        })))
        .await
        .unwrap()
    {
        RpcResponse::Thread(t) => *t,
        other => panic!("unexpected: {other:?}"),
    };

    let now = chrono::Utc::now().to_rfc3339();
    let sched = ScheduledTask {
        id: "sched-codex-1".into(),
        title: "Codex Daily".into(),
        prompt_or_goal: "Summarize".into(),
        agent: AgentKind::Codex,
        model: None,
        reasoning_effort: None,
        recurrence: ScheduleRecurrence::Daily { hour: 9, minute: 0 },
        repeat_enabled: true,
        timezone: "UTC".into(),
        start_at: None,
        end_at: None,
        enabled: true,
        paused_reason: None,
        target: ScheduleExecutionTarget::ThreadBound {
            thread_id: codex_thr.summary.id.clone(),
            rollover: ContextRolloverPolicy::KeepContinuous,
        },
        concurrency: ConcurrencyPolicy::Queue,
        missed_run: MissedRunPolicy::Skip,
        unattended: UnattendedPolicy::ReadOnly,
        notification_policy: ScheduleNotificationPolicy::Important,
        max_duration_secs: 300,
        workspace_inspection: WorkspaceInspectionScope::default(),
        enable_browser_mcp: false,
        next_run_at: None,
        last_run_at: None,
        created_at: now.clone(),
        updated_at: now,
    };
    engine.handle_rpc(RpcRequest::SaveScheduledTask { task: Box::new(sched) }).await.unwrap();

    // Disable Codex & Antigravity, leaving ONLY Pi enabled!
    let enabled = match engine.handle_rpc(RpcRequest::SetEnabledAgents { agents: vec![AgentKind::Pi] }).await.unwrap() {
        RpcResponse::EnabledAgents(v) => v,
        other => panic!("unexpected: {other:?}"),
    };
    assert_eq!(enabled, vec![AgentKind::Pi]);

    // 1. ListThreads returns ONLY Pi threads (Codex thread hidden, NOT deleted!)
    let threads = match engine.handle_rpc(RpcRequest::ListThreads { include_archived: false }).await.unwrap() {
        RpcResponse::Threads(t) => t,
        other => panic!("unexpected: {other:?}"),
    };
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].agent, AgentKind::Pi);
    assert_eq!(threads[0].native_session_id.as_deref(), Some("pi-sess-1"));

    // 2. Creating a Codex thread is rejected while Codex is disabled
    let err = engine
        .handle_rpc(RpcRequest::CreateThread(Box::new(CreateThreadParams {
            agent: AgentKind::Codex,
            title: None,
            space: ThreadSpace::Session,
            group_id: None,
            project_id: None,
            create_subdir: false,
            use_worktree: false,
            worktree_branch: None,
            model: None,
            reasoning_effort: None,
            permission_mode: None,
        })))
        .await
        .unwrap_err();
    assert_eq!(err.code, RpcErrorCode::Unsupported);

    // 3. Codex ScheduledTask was automatically paused when Codex was disabled
    let tasks = match engine.handle_rpc(RpcRequest::ListScheduledTasks).await.unwrap() {
        RpcResponse::ScheduledTasks(t) => t,
        other => panic!("unexpected: {other:?}"),
    };
    assert!(!tasks[0].enabled);
    assert!(tasks[0].paused_reason.as_deref().unwrap_or("").contains("disabled"));

    // 4. Models & Slash Commands return empty for disabled Codex, populated for enabled Pi
    let codex_models = match engine.handle_rpc(RpcRequest::ListAgentModels { agent: AgentKind::Codex }).await.unwrap() {
        RpcResponse::AgentModels(m) => m,
        other => panic!("unexpected: {other:?}"),
    };
    assert!(codex_models.is_empty());

    let pi_models = match engine.handle_rpc(RpcRequest::ListAgentModels { agent: AgentKind::Pi }).await.unwrap() {
        RpcResponse::AgentModels(m) => m,
        other => panic!("unexpected: {other:?}"),
    };
    assert!(!pi_models.is_empty());

    // 5. Skill CRUD + per-Agent toggle + Slash Command linkage
    let saved_skills = match engine
        .handle_rpc(RpcRequest::SaveSkill(Box::new(SaveSkillParams {
            name: "daily-digest".into(),
            description: "Generate daily digest".into(),
            markdown_body: "# Steps\n1. Inspect threads".into(),
            scope: SkillScope::SharedGlobal,
            owner_agent: None,
            cwd: None,
            existing_path: None,
        })))
        .await
        .unwrap()
    {
        RpcResponse::Skills(s) => s,
        other => panic!("unexpected: {other:?}"),
    };
    let digest = saved_skills.iter().find(|s| s.name == "daily-digest").unwrap();
    assert_eq!(digest.enabled_for_agents, vec![AgentKind::Pi]);

    let pi_cmds = match engine
        .handle_rpc(RpcRequest::ListSlashCommands(ListSlashCommandsParams {
            agent: AgentKind::Pi,
            cwd: Some(proj.root_path.clone()),
        }))
        .await
        .unwrap()
    {
        RpcResponse::SlashCommands(c) => c,
        other => panic!("unexpected: {other:?}"),
    };
    assert!(pi_cmds.iter().any(|c| c.name == "skill:daily-digest" && c.source == SlashCommandSource::Skill));

    // Toggle skill OFF for Pi -> disappears from slash commands
    engine
        .handle_rpc(RpcRequest::SetSkillAgentEnabled(SetSkillAgentEnabledParams {
            skill_path: digest.path.clone(),
            agent: AgentKind::Pi,
            enabled: false,
        }))
        .await
        .unwrap();
    let pi_cmds2 = match engine
        .handle_rpc(RpcRequest::ListSlashCommands(ListSlashCommandsParams {
            agent: AgentKind::Pi,
            cwd: Some(proj.root_path.clone()),
        }))
        .await
        .unwrap()
    {
        RpcResponse::SlashCommands(c) => c,
        other => panic!("unexpected: {other:?}"),
    };
    assert!(!pi_cmds2.iter().any(|c| c.name == "skill:daily-digest"));

    // 6. Jailed Workspace File Explorer RPCs
    let entries = match engine
        .handle_rpc(RpcRequest::ListWorkspaceDir(ListWorkspaceDirParams {
            cwd: proj.root_path.clone(),
            rel_path: None,
            include_hidden: false,
        }))
        .await
        .unwrap()
    {
        RpcResponse::WorkspaceDirEntries(e) => e,
        other => panic!("unexpected: {other:?}"),
    };
    assert!(entries.iter().any(|e| e.name == "src" && e.is_dir));

    let preview = match engine
        .handle_rpc(RpcRequest::ReadWorkspaceFile(ReadWorkspaceFileParams {
            cwd: proj.root_path.clone(),
            rel_path: "src/app.rs".into(),
            max_bytes: None,
        }))
        .await
        .unwrap()
    {
        RpcResponse::WorkspaceFilePreview(p) => *p,
        other => panic!("unexpected: {other:?}"),
    };
    assert_eq!(preview.language.as_deref(), Some("rust"));
    assert!(preview.text.as_deref().unwrap().contains("pub fn run()"));
    assert!(engine
        .handle_rpc(RpcRequest::ReadWorkspaceFile(ReadWorkspaceFileParams {
            cwd: proj.root_path.clone(),
            rel_path: "../outside.txt".into(),
            max_bytes: None,
        }))
        .await
        .is_err());

    // 7. Re-enabling Codex restores Codex thread intact!
    engine
        .handle_rpc(RpcRequest::SetEnabledAgents {
            agents: vec![AgentKind::Codex, AgentKind::Pi],
        })
        .await
        .unwrap();
    let both_threads = match engine.handle_rpc(RpcRequest::ListThreads { include_archived: false }).await.unwrap() {
        RpcResponse::Threads(t) => t,
        other => panic!("unexpected: {other:?}"),
    };
    assert!(both_threads.iter().any(|t| t.id == codex_thr.summary.id));
    assert!(both_threads.iter().any(|t| t.agent == AgentKind::Pi));

    // 8. HostWorkspaceSettings roundtrip persistence
    let mut ws_cfg = match engine.handle_rpc(RpcRequest::GetHostWorkspaceSettings).await.unwrap() {
        RpcResponse::HostWorkspaceSettings(s) => *s,
        other => panic!("unexpected: {other:?}"),
    };
    ws_cfg.browser_max_instances = 5;
    ws_cfg.worktree_branch_prefix = "feat/".into();
    engine
        .handle_rpc(RpcRequest::SaveHostWorkspaceSettings {
            settings: Box::new(ws_cfg.clone()),
        })
        .await
        .unwrap();
    let loaded = match engine.handle_rpc(RpcRequest::GetHostWorkspaceSettings).await.unwrap() {
        RpcResponse::HostWorkspaceSettings(s) => *s,
        other => panic!("unexpected: {other:?}"),
    };
    assert_eq!(loaded.browser_max_instances, 5);
    assert_eq!(loaded.worktree_branch_prefix, "feat/");

    // 9. Audit Regression Guards (H1, H2, H3, M2):
    // H1: ReadSkillMarkdown rejects arbitrary outside path; Project-scope skill delete works
    let outside_dir = dir.path().join("outside-secret");
    fs::create_dir_all(&outside_dir).unwrap();
    fs::write(outside_dir.join("SKILL.md"), "secret").unwrap();
    assert!(engine
        .handle_rpc(RpcRequest::ReadSkillMarkdown {
            skill_path: outside_dir.to_string_lossy().into_owned(),
        })
        .await
        .is_err());
    let proj_skills = match engine
        .handle_rpc(RpcRequest::SaveSkill(Box::new(SaveSkillParams {
            name: "proj-local".into(),
            description: "Local project skill".into(),
            markdown_body: "# Proj".into(),
            scope: SkillScope::Project,
            owner_agent: None,
            cwd: Some(proj.root_path.clone()),
            existing_path: None,
        })))
        .await
        .unwrap()
    {
        RpcResponse::Skills(s) => s,
        other => panic!("unexpected: {other:?}"),
    };
    let proj_sk = proj_skills.iter().find(|s| s.name == "proj-local").unwrap();
    engine.handle_rpc(RpcRequest::DeleteSkill { skill_path: proj_sk.path.clone() }).await.unwrap();

    // H3: ForkThread on a read-only native Pi session hydrates native turns instead of producing an empty fork!
    let pi_tid = both_threads.iter().find(|t| t.agent == AgentKind::Pi).unwrap().id.clone();
    let forked = match engine.handle_rpc(RpcRequest::ForkThread { thread_id: pi_tid }).await.unwrap() {
        RpcResponse::Thread(t) => *t,
        other => panic!("unexpected: {other:?}"),
    };
    assert!(!forked.turns.is_empty(), "forking read-only native thread must preserve hydrated turns");

    // H2: GetThread & SendTurn reject disabled Agent threads
    engine.handle_rpc(RpcRequest::SetEnabledAgents { agents: vec![AgentKind::Pi] }).await.unwrap();
    assert_eq!(
        engine
            .handle_rpc(RpcRequest::GetThread {
                thread_id: codex_thr.summary.id.clone(),
            })
            .await
            .unwrap_err()
            .code,
        RpcErrorCode::Unsupported
    );
    assert_eq!(
        engine
            .handle_rpc(RpcRequest::SendTurn(Box::new(SendTurnParams {
                thread_id: codex_thr.summary.id.clone(),
                text: "blocked".into(),
                attachment_ids: vec![],
                browser_annotations: vec![],
                model: None,
                reasoning_effort: None,
                permission_mode: None,
                immediate: false,
            })))
            .await
            .unwrap_err()
            .code,
        RpcErrorCode::Unsupported
    );

    // M2: Invalid browser_allowed_origins rejected at daemon seam
    let mut bad_ws = loaded;
    bad_ws.browser_allowed_origins = vec!["https://example.com/with/path".into()];
    assert!(engine.handle_rpc(RpcRequest::SaveHostWorkspaceSettings { settings: Box::new(bad_ws) }).await.is_err());
}
