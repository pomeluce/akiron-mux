use std::sync::Arc;

use akmux_protocol::*;

use crate::client::InMemoryHostAdapter;
use crate::state::*;

#[test]
fn sidebar_projection_group_moves_search_and_host_isolation()
{
    let local = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let wsl = Arc::new(InMemoryHostAdapter::seeded("wsl:ubuntu", "WSL Ubuntu", HostKind::Wsl));
    let mut state = WorkspaceState::new(local);
    state.add_host(wsl);

    let proj = state.sidebar_projection();
    assert_eq!(proj.pinned_sessions.len(), 1);
    assert_eq!(proj.grouped_sessions.len(), 2);
    assert_eq!(proj.project_buckets.len(), 1);

    let g = state.create_session_group("周报汇总").unwrap();
    state.move_thread_to_group("thr-proj", Some(g.id.clone())).unwrap();
    let proj2 = state.sidebar_projection();
    let moved_bucket = proj2.grouped_sessions.iter().find(|(grp, _)| grp.id == g.id).unwrap();
    assert_eq!(moved_bucket.1.len(), 1);
    assert_eq!(moved_bucket.1[0].id, "thr-proj");

    let hits = state.search_threads("CDP");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "thr-proj");

    state.switch_host("wsl:ubuntu").unwrap();
    assert_eq!(state.active_host_id, "wsl:ubuntu");
    assert_eq!(state.session_groups.len(), 2);
}

#[test]
fn sidebar_projection_groups_discovered_sessions_by_workspace_folder()
{
    let local = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(local);
    let mk_disc = |id: &str, cwd: &str, ts: &str| ThreadSummary {
        id: id.into(),
        host_id: "local".into(),
        agent: AgentKind::Codex,
        native_session_id: Some(id.into()),
        title: format!("Chat {id}"),
        cwd: cwd.into(),
        space: ThreadSpace::Discovered,
        group_id: None,
        project_id: None,
        worktree_id: None,
        pinned: false,
        archived: false,
        read_only_history: true,
        is_live: false,
        active_turn_status: None,
        attention: AttentionState::None,
        pending_interaction: None,
        scheduled_task_count: 0,
        next_schedule_run_at: None,
        additions: 0,
        deletions: 0,
        updated_at: ts.into(),
    };
    state.threads.push(mk_disc("d1", "/home/dev/nixos", "2026-12-26T10:00:00Z"));
    state.threads.push(mk_disc("d2", "/home/dev/nixos", "2026-12-26T12:00:00Z"));
    state.threads.push(mk_disc("d3", "/home/dev/nvim", "2026-12-26T11:00:00Z"));

    let proj = state.sidebar_projection();
    assert_eq!(proj.discovered_groups.len(), 2);
    assert_eq!(proj.discovered_groups[0].folder_name, "nixos");
    assert_eq!(proj.discovered_groups[0].threads.len(), 2);
    assert_eq!(proj.discovered_groups[1].folder_name, "nvim");
}

#[test]
fn incremental_timeline_events_merge_and_deduplicate_by_seq()
{
    let local = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(local);
    state.select_thread("thr-welcome").unwrap();

    let mk = |seq: u64, event: RpcEvent| RpcEventEnvelope {
        event_seq: seq,
        host_id: "local".into(),
        timestamp: "2026-12-25T15:00:00Z".into(),
        event,
    };

    state.apply_event(mk(
        1,
        RpcEvent::TurnStarted {
            thread_id: "thr-welcome".into(),
            turn: Turn {
                id: "t-live".into(),
                parent_turn_id: None,
                branch_info: None,
                status: TurnStatus::Running,
                started_at: "2026-12-25T15:00:00Z".into(),
                completed_at: None,
                items: vec![],
                error: None,
            },
        },
    ));
    state.apply_event(mk(
        2,
        RpcEvent::TimelineTextDelta {
            thread_id: "thr-welcome".into(),
            turn_id: "t-live".into(),
            item_id: "m1".into(),
            is_reasoning: false,
            delta: "Hello ".into(),
        },
    ));
    state.apply_event(mk(
        2,
        RpcEvent::TimelineTextDelta {
            thread_id: "thr-welcome".into(),
            turn_id: "t-live".into(),
            item_id: "m1".into(),
            is_reasoning: false,
            delta: "DUPLICATE".into(),
        },
    ));
    state.apply_event(mk(
        3,
        RpcEvent::TimelineTextDelta {
            thread_id: "thr-welcome".into(),
            turn_id: "t-live".into(),
            item_id: "m1".into(),
            is_reasoning: false,
            delta: "World!".into(),
        },
    ));

    let active = state.active_thread.as_ref().unwrap();
    let last_turn = active.turns.last().unwrap();
    assert_eq!(last_turn.id, "t-live");
    match &last_turn.items[0] {
        CanonicalTimelineItem::AssistantMarkdown { markdown, .. } => assert_eq!(markdown, "Hello World!"),
        other => panic!("unexpected item: {other:?}"),
    }
}

#[test]
fn controllers_poll_events_create_thread_send_turn_toggle_group_and_surface_errors()
{
    let adapter = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(adapter.clone());

    let thr = state.create_thread(AgentKind::Antigravity, ThreadSpace::Session, None, None, true).unwrap();
    assert_eq!(thr.summary.agent, AgentKind::Antigravity);
    assert!(thr.summary.worktree_id.is_some());

    state.send_turn("Hello Antigravity".into()).unwrap();
    assert_eq!(state.active_thread.as_ref().unwrap().turns.len(), 1);

    state.toggle_group_collapsed("grp-docs", true).unwrap();
    assert!(state.session_groups.iter().find(|g| g.id == "grp-docs").unwrap().collapsed);

    adapter.push_event(RpcEvent::AttentionChanged {
        thread_id: thr.summary.id.clone(),
        attention: AttentionState::Interaction,
    });
    assert!(state.poll_events());
    assert_eq!(state.active_thread.as_ref().unwrap().summary.attention, AttentionState::Interaction);
    assert!(!state.poll_events());

    assert!(state.select_thread("does-not-exist").is_err());
    assert!(state.status_banner.is_some());
    assert!(!state.toasts.is_empty());
    state.clear_status_banner();
    assert!(state.status_banner.is_none());
    assert!(state.toasts.is_empty());
}

#[test]
fn ephemeral_slash_commands_handle_clear_model_and_thinking_without_creating_threads()
{
    let adapter = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(adapter);
    let before = state.threads.len();

    assert_eq!(state.submit_composer_input("/model".into()).unwrap(), ComposerSubmitOutcome::OpenAgentModelPicker);
    assert_eq!(state.threads.len(), before);

    assert_eq!(
        state.submit_composer_input("/model gpt-5.4".into()).unwrap(),
        ComposerSubmitOutcome::HandledWorkspaceCommand
    );
    assert_eq!(state.selected_composer_model().as_deref(), Some("gpt-5.4"));
    assert_eq!(state.threads.len(), before);

    assert_eq!(
        state.submit_composer_input("/thinking high".into()).unwrap(),
        ComposerSubmitOutcome::HandledWorkspaceCommand
    );
    assert_eq!(state.selected_composer_thinking().as_deref(), Some("high"));

    assert_eq!(state.submit_composer_input("/clear".into()).unwrap(), ComposerSubmitOutcome::HandledWorkspaceCommand);
    assert!(state.active_thread.is_none());
    assert_eq!(state.threads.len(), before);
}

#[test]
fn official_cli_login_command_adapts_to_host_kind_including_pi()
{
    let local = HostInfo {
        host_id: "local".into(),
        display_name: "Local".into(),
        kind: HostKind::Local,
        status: HostStatus::Online,
        transport: TransportMode::LocalIpc,
        os: "linux".into(),
        arch: "x86_64".into(),
        home_dir: "/home/a".into(),
        general_root_dir: "/home/a/s".into(),
        daemon_version: "3.1.0".into(),
        protocol_version: PROTOCOL_VERSION,
        distribution: None,
        latency_ms: None,
        status_reason: None,
        enabled_agents: AgentKind::ALL.to_vec(),
        registered_agents: AgentDescriptor::builtin_all(),
    };
    assert_eq!(WorkspaceState::official_cli_login_command(&local, AgentKind::Codex), "codex login");
    assert_eq!(WorkspaceState::official_cli_login_command(&local, AgentKind::Pi), "pi auth login");

    let mut wsl = local.clone();
    wsl.kind = HostKind::Wsl;
    wsl.distribution = Some("NixOS".into());
    assert_eq!(WorkspaceState::official_cli_login_command(&wsl, AgentKind::Antigravity), "wsl.exe -d NixOS -- agy login");

    let mut remote = local;
    remote.kind = HostKind::Remote;
    remote.display_name = "devbox".into();
    assert_eq!(WorkspaceState::official_cli_login_command(&remote, AgentKind::Codex), "ssh -t devbox 'codex login'");
}

#[test]
fn phase2_controllers_cover_diff_inline_review_browser_and_thread_bound_schedule()
{
    let adapter = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(adapter);
    state.select_thread("thr-welcome").unwrap();

    state.refresh_active_diff().unwrap();
    assert_eq!(state.diff_files.len(), 1);
    assert_eq!(state.diff_additions, 1);
    let turns_before = state.active_thread.as_ref().unwrap().turns.len();
    state.submit_inline_review_comment("src/lib.rs", 2, 2, "+// reviewed", "Rename ok() to run()").unwrap();
    assert_eq!(state.active_thread.as_ref().unwrap().turns.len(), turns_before + 1);

    state.open_active_browser(Some("http://127.0.0.1:5173".into())).unwrap();
    let pick = state.pick_browser_element(100.0, 40.0).unwrap();
    assert_eq!(pick.selector, "button#submit");
    assert_eq!(state.drafts["thr-welcome"].browser_annotations.len(), 1);
    let proxy = state.open_browser_local_proxy(5173).unwrap();
    assert!(proxy.starts_with("http://127.0.0.1:"));
    state.send_browser_errors_to_agent().unwrap();

    let task = state
        .attach_schedule_to_active_thread(
            "Daily Standup".into(),
            "Summarize today's agent work".into(),
            ScheduleRecurrence::Daily { hour: 18, minute: 0 },
            true,
        )
        .unwrap();
    assert!(task.workspace_inspection.enabled);
    assert!(matches!(task.target, ScheduleExecutionTarget::ThreadBound { .. }));
}

#[test]
fn phase3_qr_pairing_device_revocation_and_cross_host_provider_switch()
{
    let local = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let remote = Arc::new(InMemoryHostAdapter::seeded("remote-1", "GPU Box", HostKind::Remote));
    let mut state = WorkspaceState::new(local);
    state.add_host(remote);

    let offer1 = state.create_pairing_offer(Some("wss://relay.example.com".into())).unwrap();
    let offer2 = state.create_pairing_offer(Some("wss://relay.example.com".into())).unwrap();
    assert_ne!(offer1.pairing_token, offer2.pairing_token);
    let matrix = state.pairing_qr_matrix.as_ref().unwrap();
    assert!(matrix.len() >= 21);
    assert_eq!(matrix.len(), matrix[0].len());
    assert!(state.active_pairing_uri.as_deref().unwrap().starts_with("akmux://pair#offer="));

    assert_eq!(state.authorized_devices.len(), 1);
    state.revoke_authorized_device("dev-iphone-demo").unwrap();
    assert!(state.authorized_devices.is_empty());

    state.provider_draft_dirty = true;
    assert!(state.select_settings_provider_host("remote-1", false).is_err());
    assert_eq!(state.settings_provider_host_id, "local");
    state.select_settings_provider_host("remote-1", true).unwrap();
    assert_eq!(state.settings_provider_host_id, "remote-1");
    assert!(!state.provider_draft_dirty);
    assert_eq!(state.provider_snapshots[0].host_id, "remote-1");

    let dir = tempfile::tempdir().unwrap();
    let store = FileDeviceIdentityStore::new(dir.path().join("desktop-device.json"));
    let (id1, kp1) = store.load_or_create().unwrap();
    let (id2, kp2) = store.load_or_create().unwrap();
    assert_eq!(id1, id2);
    assert_eq!(kp1.public_key_b64url(), kp2.public_key_b64url());
}

#[test]
fn phase4_new_thread_draft_enabled_agents_gate_files_skills_and_settings()
{
    let local = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(local);

    let threads_before = state.threads.len();
    state.enter_new_thread_draft(ThreadSpace::Project, None, Some("proj-akmux".into()));
    assert!(state.active_thread.is_none());
    assert_eq!(state.threads.len(), threads_before);
    state.select_composer_agent(AgentKind::Pi);
    assert_eq!(state.selected_composer_agent(), Some(AgentKind::Pi));
    assert!(!state.agent_models.get(&AgentKind::Pi).unwrap().is_empty());

    let out = state.submit_composer_input("/files".into()).unwrap();
    assert_eq!(out, ComposerSubmitOutcome::HandledWorkspaceCommand);
    assert!(state.inspector_open);
    assert_eq!(state.inspector_tab, InspectorTab::Files);
    assert_eq!(state.threads.len(), threads_before);

    let entries = state.refresh_workspace_dir(None).unwrap();
    assert!(!entries.is_empty());
    let preview = state.open_workspace_file("README.md").unwrap();
    assert_eq!(preview.kind, WorkspaceFileContentKind::Text);
    state.cite_file_in_composer("README.md");
    assert_eq!(state.current_mentions().len(), 1);

    let sent = state.submit_composer_input("Summarize this repo".into()).unwrap();
    assert_eq!(sent, ComposerSubmitOutcome::SentTurn);
    assert_eq!(state.threads.len(), threads_before + 1);
    assert_eq!(state.active_thread.as_ref().unwrap().summary.agent, AgentKind::Pi);

    state.toggle_agent_enabled(AgentKind::Pi, false).unwrap();
    assert!(!state.is_agent_enabled(AgentKind::Pi));
    assert!(state.active_thread.is_none());
    assert!(state.threads.iter().all(|t| t.agent != AgentKind::Pi));

    state.open_settings(Some(SettingsSection::Plugins));
    assert_eq!(state.shell_mode, ShellMode::Settings);
    assert!(!state.skills.is_empty());
    let sk_path = state.skills[0].path.clone();
    state.toggle_skill_agent(&sk_path, AgentKind::Codex, false).unwrap();
    assert!(!state.skills[0].enabled_for_agents.contains(&AgentKind::Codex));
    state.exit_settings();
    assert_eq!(state.shell_mode, ShellMode::Workspace);
}

#[test]
fn phase4_audit_regressions_draft_isolation_attention_clearing_and_live_turn_status()
{
    let local = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(local);

    state.select_thread("thr-welcome").unwrap();
    state.save_composer_text("unsent welcome draft".into());
    state.select_thread("thr-proj").unwrap();
    assert_eq!(state.current_composer_text(), "");
    state.save_composer_text("unsent project draft".into());
    state.select_thread("thr-welcome").unwrap();
    assert_eq!(state.current_composer_text(), "unsent welcome draft");
    state.select_thread("thr-proj").unwrap();
    assert_eq!(state.current_composer_text(), "unsent project draft");

    if let Some(t) = state.threads.iter_mut().find(|t| t.id == "thr-welcome") {
        t.attention = AttentionState::Completion;
    }
    state.select_thread("thr-welcome").unwrap();
    assert_eq!(state.active_thread.as_ref().unwrap().summary.attention, AttentionState::None);
    assert_eq!(state.threads.iter().find(|t| t.id == "thr-welcome").unwrap().attention, AttentionState::None);

    let mk = |seq: u64, event: RpcEvent| RpcEventEnvelope {
        event_seq: seq,
        host_id: "local".into(),
        timestamp: "2026-12-26T00:00:00Z".into(),
        event,
    };
    state.apply_event(mk(
        10,
        RpcEvent::TurnStarted {
            thread_id: "thr-welcome".into(),
            turn: Turn {
                id: "t-run".into(),
                parent_turn_id: None,
                branch_info: None,
                status: TurnStatus::Running,
                started_at: "2026-12-26T00:00:00Z".into(),
                completed_at: None,
                items: vec![],
                error: None,
            },
        },
    ));
    assert_eq!(state.active_thread.as_ref().unwrap().summary.active_turn_status, Some(TurnStatus::Running));
    state.apply_event(mk(
        11,
        RpcEvent::TurnFinished {
            thread_id: "thr-welcome".into(),
            turn_id: "t-run".into(),
            status: TurnStatus::Completed,
            error: None,
        },
    ));
    assert_eq!(state.active_thread.as_ref().unwrap().summary.active_turn_status, Some(TurnStatus::Completed));
    state.apply_event(mk(
        12,
        RpcEvent::HostStatusChanged {
            status: HostStatus::Offline,
            reason: Some("network drop".into()),
        },
    ));
    assert_eq!(state.active_host_info().unwrap().status, HostStatus::Offline);
    state.apply_event(mk(13, RpcEvent::EnabledAgentsUpdated { agents: vec![AgentKind::Codex] }));
    assert!(state.provider_snapshots.iter().find(|s| s.agent == AgentKind::Codex).unwrap().enabled);
    assert!(!state.provider_snapshots.iter().find(|s| s.agent == AgentKind::Pi).unwrap().enabled);

    // Sidebar pending interaction distinguishes Approval vs Question and clears on resolution/turn finish
    state.apply_event(mk(
        14,
        RpcEvent::TimelineItemUpserted {
            thread_id: "thr-welcome".into(),
            turn_id: "t-run".into(),
            item: CanonicalTimelineItem::UserQuestionRequest {
                id: "q-1".into(),
                question_request_id: "req-q-1".into(),
                title: "Choose DB".into(),
                questions: vec![],
                resolution: None,
            },
        },
    ));
    assert_eq!(
        state.threads.iter().find(|t| t.id == "thr-welcome").unwrap().pending_interaction,
        Some(PendingInteractionKind::Question)
    );
    // Focused thread immediately acknowledges Completion so sidebar never shows static "Completed" while focused.
    state.apply_event(mk(
        15,
        RpcEvent::AttentionChanged {
            thread_id: "thr-welcome".into(),
            attention: AttentionState::Completion,
        },
    ));
    assert_eq!(state.threads.iter().find(|t| t.id == "thr-welcome").unwrap().pending_interaction, None);
    assert_eq!(state.threads.iter().find(|t| t.id == "thr-welcome").unwrap().attention, AttentionState::None);

    // Unfocused thread keeps Completion until the user focuses it, then subsequent snapshots do not resurrect it.
    state.select_thread("thr-proj").unwrap();
    state.apply_event(mk(
        16,
        RpcEvent::AttentionChanged {
            thread_id: "thr-welcome".into(),
            attention: AttentionState::Completion,
        },
    ));
    assert_eq!(state.threads.iter().find(|t| t.id == "thr-welcome").unwrap().attention, AttentionState::Completion);
    state.select_thread("thr-welcome").unwrap();
    let mut snap = state.threads.clone();
    snap.iter_mut().find(|t| t.id == "thr-welcome").unwrap().attention = AttentionState::Completion;
    state.apply_event(mk(17, RpcEvent::ThreadsSnapshotReplaced { threads: snap }));
    assert_eq!(state.threads.iter().find(|t| t.id == "thr-welcome").unwrap().attention, AttentionState::None);

    // Clicking a file in a turn whose LastTurn diff is empty falls back cleanly to Uncommitted
    state.select_thread("thr-proj").unwrap();
    state.open_changes_for_turn("turn-missing".into(), Some("src/lib.rs".into()));
    assert_eq!(state.diff_scope, GitDiffScope::Uncommitted);
    assert_eq!(state.diff_selected_file.as_deref(), Some("src/lib.rs"));
}
