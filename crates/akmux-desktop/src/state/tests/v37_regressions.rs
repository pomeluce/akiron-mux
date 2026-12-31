//! Regression tests for v3.7:
//! - Sidebar projects & discovered sections default to collapsed on first launch and persist across restarts (`#2`)
//! - Live CLI background thread refresh & external lock state merging without scroll hijacking (`#1`)

use std::sync::Arc;

use akmux_protocol::*;

use crate::client::InMemoryHostAdapter;
use crate::preferences::DesktopPreferences;
use crate::state::WorkspaceState;

#[test]
fn sidebar_projects_default_collapsed_and_persist_across_restarts()
{
    let dir = tempfile::tempdir().unwrap();
    let prefs_path = dir.path().join("desktop-prefs.json");
    let client = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));

    // First launch: no prefs file => every project and discovered section starts collapsed.
    let mut state = WorkspaceState::with_preferences(client.clone(), DesktopPreferences::load_from(&prefs_path), Some(prefs_path.clone()));
    assert!(!state.projects.is_empty(), "seeded client should expose projects");
    assert!(!state.discovered_expanded);
    for proj in &state.projects {
        assert!(state.is_project_collapsed(&proj.id), "project {} must start collapsed on first run", proj.id);
    }

    // Expand one project and the discovered section; both persist immediately to disk.
    let first_pid = state.projects[0].id.clone();
    state.toggle_project_collapsed(&first_pid);
    state.toggle_discovered_expanded();
    assert!(!state.is_project_collapsed(&first_pid));
    assert!(state.discovered_expanded);

    // Restart: reload preferences from disk and verify exact collapse state restoration.
    let reloaded_prefs = DesktopPreferences::load_from(&prefs_path);
    let mut restarted = WorkspaceState::with_preferences(client.clone(), reloaded_prefs, Some(prefs_path.clone()));
    assert!(!restarted.is_project_collapsed(&first_pid));
    for proj in restarted.projects.iter().skip(1) {
        assert!(restarted.is_project_collapsed(&proj.id));
    }
    assert!(restarted.discovered_expanded);

    // Expand all -> Collapse all persists cleanly.
    restarted.set_all_projects_collapsed(false);
    assert!(restarted.projects.iter().all(|p| !restarted.is_project_collapsed(&p.id)));
    restarted.set_all_projects_collapsed(true);
    let after_collapse_all = DesktopPreferences::load_from(&prefs_path);
    assert!(after_collapse_all.sidebar_expanded_projects.is_empty());
}

#[test]
fn background_thread_refresh_syncs_external_lock_and_new_cli_turns_respecting_scroll_pin()
{
    let client = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(client);
    let tid = state.threads[0].id.clone();
    state.select_thread(&tid).unwrap();

    // Ensure native_session_id is present so daemon ThreadUpdated marks it for live revalidation.
    let mut summary = state.active_thread.as_ref().unwrap().summary.clone();
    summary.native_session_id = Some("native-sess-12345678".into());
    summary.is_live = false;
    state.active_thread.as_mut().unwrap().summary = summary.clone();

    let next_seq = state.last_event_seq + 1;
    state.apply_event(RpcEventEnvelope {
        host_id: state.active_host_id.clone(),
        event_seq: next_seq,
        timestamp: "2026-12-28T02:00:00Z".into(),
        event: RpcEvent::ThreadUpdated(summary),
    });
    assert!(state.active_thread_needs_refresh);
    assert!(!state.thread_cache.contains_key(&tid), "cache must invalidate on ThreadUpdated");

    // 1. Unchanged snapshot returns false (no redundant redraw).
    let same = state.active_thread.clone().unwrap();
    assert!(!state.merge_background_thread_refresh(same.clone(), true));
    assert!(!state.active_thread_needs_refresh);

    // 2. External lock transition updates lock banner WITHOUT hijacking scroll position.
    state.pending_scroll_to_bottom = false;
    let mut locked = same.clone();
    locked.locked_in_other_app = true;
    locked.locked_by_app = Some("Antigravity".into());
    assert!(state.merge_background_thread_refresh(locked.clone(), false));
    assert!(state.active_thread.as_ref().unwrap().locked_in_other_app);
    assert!(!state.pending_scroll_to_bottom);

    // 3. New CLI turn while scrolled up does NOT yank scroll to bottom; while pinned DOES auto-scroll.
    let mut with_turn = locked.clone();
    with_turn.turns.push(Turn {
        id: "cli-t-new".into(),
        parent_turn_id: None,
        branch_info: None,
        status: TurnStatus::Completed,
        started_at: "2026-12-28T02:00:00Z".into(),
        completed_at: None,
        items: vec![CanonicalTimelineItem::UserMessage {
            id: "u-cli".into(),
            text: "/compact".into(),
            attachments: vec![],
            browser_annotations: vec![],
        }],
        error: None,
    });
    assert!(state.merge_background_thread_refresh(with_turn.clone(), false));
    assert!(!state.pending_scroll_to_bottom);

    let mut with_turn_2 = with_turn;
    with_turn_2.turns.push(Turn {
        id: "cli-t-new-2".into(),
        parent_turn_id: None,
        branch_info: None,
        status: TurnStatus::Completed,
        started_at: "2026-12-28T02:01:00Z".into(),
        completed_at: None,
        items: vec![CanonicalTimelineItem::AssistantMarkdown {
            id: "a-cli".into(),
            markdown: "Synced from CLI".into(),
        }],
        error: None,
    });
    assert!(state.merge_background_thread_refresh(with_turn_2, true));
    assert!(state.pending_scroll_to_bottom);
}

#[test]
fn slash_rename_post_compact_usage_window_preservation_and_optimistic_approval_work()
{
    let client = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(client);
    let tid = state.threads[0].id.clone();
    state.select_thread(&tid).unwrap();

    // 1. `/rename` slash command updates title cleanly without starting an LLM turn.
    let outcome = state.submit_composer_input("/rename Sprint 42 Architecture".into()).unwrap();
    assert_eq!(outcome, crate::state::ComposerSubmitOutcome::HandledWorkspaceCommand);
    assert_eq!(state.active_thread.as_ref().unwrap().summary.title, "Sprint 42 Architecture");
    assert_eq!(state.threads.iter().find(|t| t.id == tid).unwrap().title, "Sprint 42 Architecture");

    // 2. Post-compaction `ThreadUsageUpdated` with `context_window: None` preserves prior window.
    let seq1 = state.last_event_seq + 1;
    state.apply_event(RpcEventEnvelope {
        host_id: state.active_host_id.clone(),
        event_seq: seq1,
        timestamp: "2026-12-28T03:00:00Z".into(),
        event: RpcEvent::ThreadUsageUpdated {
            thread_id: tid.clone(),
            usage: ThreadContextUsage {
                used_tokens: 240_000,
                context_window: Some(272_000),
                input_tokens: Some(240_000),
                output_tokens: None,
                cached_tokens: None,
                estimated: false,
            },
        },
    });
    // 2a. Non-compaction zero-token telemetry frame must NOT wipe existing live context usage.
    state.apply_event(RpcEventEnvelope {
        host_id: state.active_host_id.clone(),
        event_seq: seq1 + 1,
        timestamp: "2026-12-28T03:00:02Z".into(),
        event: RpcEvent::ThreadUsageUpdated {
            thread_id: tid.clone(),
            usage: ThreadContextUsage {
                used_tokens: 0,
                context_window: Some(272_000),
                input_tokens: None,
                output_tokens: None,
                cached_tokens: None,
                estimated: false,
            },
        },
    });
    let cu_mid = state.active_thread.as_ref().unwrap().context_usage.as_ref().unwrap();
    assert_eq!(cu_mid.used_tokens, 240_000);

    // 2b. Background reload with missing/estimated usage must NOT reset real usage after a turn ends.
    let mut reloaded = state.active_thread.clone().unwrap();
    reloaded.context_usage = Some(ThreadContextUsage {
        used_tokens: 1_200,
        context_window: None,
        input_tokens: Some(1_200),
        output_tokens: None,
        cached_tokens: None,
        estimated: true,
    });
    let _ = state.merge_background_thread_refresh(reloaded, true);
    let cu_reloaded = state.active_thread.as_ref().unwrap().context_usage.as_ref().unwrap();
    assert_eq!(cu_reloaded.used_tokens, 240_000);
    assert!(!cu_reloaded.estimated);

    // 2c. Post-compaction `ThreadUsageUpdated` with `context_window: None` preserves prior window.
    state.apply_event(RpcEventEnvelope {
        host_id: state.active_host_id.clone(),
        event_seq: seq1 + 2,
        timestamp: "2026-12-28T03:00:05Z".into(),
        event: RpcEvent::ThreadUsageUpdated {
            thread_id: tid.clone(),
            usage: ThreadContextUsage {
                used_tokens: 18_000,
                context_window: None,
                input_tokens: Some(18_000),
                output_tokens: None,
                cached_tokens: None,
                estimated: true,
            },
        },
    });
    let cu = state.active_thread.as_ref().unwrap().context_usage.as_ref().unwrap();
    assert_eq!(cu.used_tokens, 18_000);
    assert_eq!(cu.context_window, Some(272_000));

    // 3. Optimistic approval response clears floating pending approval immediately.
    state.active_thread.as_mut().unwrap().turns.push(Turn {
        id: "t-apr".into(),
        parent_turn_id: None,
        branch_info: None,
        status: TurnStatus::WaitingApproval,
        started_at: "2026-12-28T03:01:00Z".into(),
        completed_at: None,
        items: vec![CanonicalTimelineItem::ApprovalRequest {
            id: "apr-live-1".into(),
            approval_id: "apr-live-1".into(),
            scope: "command".into(),
            title: "Run tests".into(),
            command_or_diff: "cargo test".into(),
            options: vec![],
            resolution: None,
        }],
        error: None,
    });
    assert!(crate::timeline_model::find_pending_approval_request(&state.active_thread.as_ref().unwrap().turns).is_some());
    state.respond_approval(&tid, "apr-live-1", "accept".into()).unwrap();
    assert!(crate::timeline_model::find_pending_approval_request(&state.active_thread.as_ref().unwrap().turns).is_none());
    assert_eq!(state.active_thread.as_ref().unwrap().summary.pending_interaction, None);
}

#[test]
fn queued_turn_recall_restores_raw_prompt_and_clears_on_consumption()
{
    let adapter = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(adapter.clone());
    state.select_thread("thr-welcome").unwrap();
    let tid = "thr-welcome".to_owned();
    adapter.set_thread_active_status(&tid, Some(TurnStatus::Running));
    state.active_thread.as_mut().unwrap().summary.active_turn_status = Some(TurnStatus::Running);

    state.add_composer_mention(crate::composer_triggers::ComposerMentionChip {
        id: "git:diff".into(),
        label: "@git:diff".into(),
        kind: crate::composer_triggers::ComposerMentionKind::GitDiff,
    });
    state.send_turn("first queued prompt".into()).unwrap();
    state.send_turn("second queued prompt".into()).unwrap();

    let active = state.active_thread.as_ref().unwrap();
    assert_eq!(active.queued_turn_count, 2);
    assert_eq!(active.queued_turns.len(), 2);
    assert_eq!(state.queued_turn_display_text(&active.queued_turns[0]), "first queued prompt");

    // LIFO recall restores second queued message first.
    let r1 = state.recall_queued_turn(None).unwrap();
    assert_eq!(r1.as_deref(), Some("second queued prompt"));
    assert_eq!(state.active_thread.as_ref().unwrap().queued_turn_count, 1);

    // Next recall restores first queued message AND its original `@git:diff` mention chip!
    let r2 = state.recall_queued_turn(None).unwrap();
    assert_eq!(r2.as_deref(), Some("first queued prompt"));
    assert_eq!(state.active_thread.as_ref().unwrap().queued_turn_count, 0);
    assert!(state.current_mentions().iter().any(|m| m.kind == crate::composer_triggers::ComposerMentionKind::GitDiff));

    // Empty queue recall is a clean no-op.
    assert_eq!(state.recall_queued_turn(None).unwrap(), None);

    // Queue event + TurnStarted event stay synchronized.
    let seq = state.last_event_seq + 1;
    state.apply_event(RpcEventEnvelope {
        host_id: state.active_host_id.clone(),
        event_seq: seq,
        timestamp: "2026-12-28T10:50:00Z".into(),
        event: RpcEvent::ThreadQueueUpdated {
            thread_id: tid.clone(),
            queued_turns: vec![QueuedTurnPreview {
                turn_id: "turn-q1".into(),
                text: "from remote".into(),
                attachments: vec![],
                browser_annotations: vec![],
            }],
        },
    });
    assert_eq!(state.active_thread.as_ref().unwrap().queued_turn_count, 1);
    state.apply_event(RpcEventEnvelope {
        host_id: state.active_host_id.clone(),
        event_seq: seq + 1,
        timestamp: "2026-12-28T10:50:02Z".into(),
        event: RpcEvent::TurnStarted {
            thread_id: tid,
            turn: Turn {
                id: "turn-q1".into(),
                parent_turn_id: None,
                branch_info: None,
                status: TurnStatus::Running,
                started_at: "2026-12-28T10:50:02Z".into(),
                completed_at: None,
                items: vec![],
                error: None,
            },
        },
    });
    assert_eq!(state.active_thread.as_ref().unwrap().queued_turn_count, 0);
    assert!(state.active_thread.as_ref().unwrap().queued_turns.is_empty());
}

#[test]
fn side_chat_syncs_approval_attention_and_async_browser_poll_detaches_stale_session()
{
    let client = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(client);
    state.send_side_chat_turn("Side hello".into()).unwrap();
    let side_id = state.side_chat_thread.as_ref().unwrap().summary.id.clone();
    let turn_id = state.side_chat_thread.as_ref().unwrap().turns[0].id.clone();

    // Side Chat must receive approval item status + AttentionChanged identically to Main Chat (`L1`, `C2`).
    let seq = state.last_event_seq + 1;
    state.apply_event(RpcEventEnvelope {
        host_id: state.active_host_id.clone(),
        event_seq: seq,
        timestamp: "2026-12-28T13:00:00Z".into(),
        event: RpcEvent::TimelineItemUpserted {
            thread_id: side_id.clone(),
            turn_id: turn_id.clone(),
            item: CanonicalTimelineItem::ApprovalRequest {
                id: "side-apr-1".into(),
                approval_id: "side-apr-1".into(),
                scope: "exec".into(),
                title: "Run check".into(),
                command_or_diff: "echo hi".into(),
                options: vec![],
                resolution: None,
            },
        },
    });
    assert_eq!(state.side_chat_thread.as_ref().unwrap().summary.pending_interaction, Some(PendingInteractionKind::Approval));
    assert_eq!(state.side_chat_thread.as_ref().unwrap().summary.active_turn_status, Some(TurnStatus::WaitingApproval));

    state.apply_event(RpcEventEnvelope {
        host_id: state.active_host_id.clone(),
        event_seq: seq + 1,
        timestamp: "2026-12-28T13:00:02Z".into(),
        event: RpcEvent::AttentionChanged {
            thread_id: side_id,
            attention: AttentionState::None,
        },
    });
    assert_eq!(state.side_chat_thread.as_ref().unwrap().summary.pending_interaction, None);
    assert_eq!(state.side_chat_thread.as_ref().unwrap().summary.active_turn_status, Some(TurnStatus::Running));

    // Async browser diagnostics commit detaches stale sessions silently on `NotFound` (`C3`, `L2`).
    state.open_active_browser(Some("http://127.0.0.1:5173".into())).unwrap();
    assert!(state.browser_session.is_some());
    state.apply_browser_diagnostics_result(Err(RpcError::new(RpcErrorCode::NotFound, "session expired")));
    assert!(state.browser_session.is_none());
}

#[test]
fn new_thread_draft_follows_configured_default_agent_on_save_new_draft_and_startup()
{
    let client = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(client.clone());

    // Configure Antigravity as the default Agent for new threads -> draft updates immediately.
    let mut ws = state.host_workspace_settings.clone();
    ws.default_agent = Some(AgentKind::Antigravity);
    state.save_host_workspace_settings(ws).unwrap();
    assert_eq!(state.selected_composer_agent(), Some(AgentKind::Antigravity));

    // Manually override draft to Codex, then click New Chat -> must reset back to configured default (Antigravity).
    state.select_composer_agent(AgentKind::Codex);
    assert_eq!(state.selected_composer_agent(), Some(AgentKind::Codex));
    state.enter_new_thread_draft(ThreadSpace::Session, None, None);
    assert_eq!(state.selected_composer_agent(), Some(AgentKind::Antigravity));

    // Fresh startup against the same Host immediately selects configured default_agent (not enabled_agents[0]).
    let fresh = WorkspaceState::new(client);
    assert_eq!(fresh.selected_composer_agent(), Some(AgentKind::Antigravity));
}

#[test]
fn sidebar_drag_drop_reorder_updates_projects_sessions_and_groups()
{
    let client = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(client);

    let p1 = state.register_project("/tmp/alpha", Some("Alpha".into())).unwrap();
    let p2 = state.register_project("/tmp/beta", Some("Beta".into())).unwrap();
    state.reorder_project_to_target(&p2.id, &p1.id);
    assert_eq!(state.project_sort, crate::state::ProjectSortMode::Manual);
    let proj_ids: Vec<String> = state.sidebar_projection().project_buckets.into_iter().map(|(p, _)| p.id).collect();
    let pos2 = proj_ids.iter().position(|x| x == &p2.id).unwrap();
    let pos1 = proj_ids.iter().position(|x| x == &p1.id).unwrap();
    assert!(pos2 < pos1);

    let g1 = state.create_session_group("First").unwrap();
    let g2 = state.create_session_group("Second").unwrap();
    state.reorder_session_group_to_target(&g2.id, &g1.id).unwrap();
    let grp_ids: Vec<String> = state.sidebar_projection().grouped_sessions.into_iter().map(|(g, _)| g.id).collect();
    let gp2 = grp_ids.iter().position(|x| x == &g2.id).unwrap();
    let gp1 = grp_ids.iter().position(|x| x == &g1.id).unwrap();
    assert!(gp2 < gp1);

    let session_ids: Vec<String> = state.sidebar_projection().ungrouped_sessions.into_iter().map(|t| t.id).collect();
    if session_ids.len() >= 2 {
        let a = session_ids[0].clone();
        let b = session_ids[1].clone();
        state.reorder_session_to_target(&b, &a);
        assert_eq!(state.session_sort, crate::state::SessionSortMode::Manual);
        let after: Vec<String> = state.sidebar_projection().ungrouped_sessions.into_iter().map(|t| t.id).collect();
        assert!(after.iter().position(|x| x == &b).unwrap() < after.iter().position(|x| x == &a).unwrap());
    }
}
