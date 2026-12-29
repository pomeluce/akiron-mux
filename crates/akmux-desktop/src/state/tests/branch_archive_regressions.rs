use std::sync::Arc;

use akmux_protocol::*;

use crate::client::InMemoryHostAdapter;
use crate::i18n::Language;
use crate::preferences::ActivityDisplayMode;
use crate::state::*;
use crate::timeline_model::{build_thread_display_blocks, TimelineDisplayBlock};

#[test]
fn project_alias_and_worktree_hook_update_and_clear_independently()
{
    let client = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(client);
    let pid = state.projects[0].id.clone();

    state.update_project(&pid, Some("My App".into()), None, None).unwrap();
    assert_eq!(state.projects[0].alias.as_deref(), Some("My App"));
    assert_eq!(state.projects[0].setup_hook, None);
    assert_eq!(state.projects[0].current_branch.as_deref(), Some("main"));

    state.update_project(&pid, None, None, Some("pnpm install".into())).unwrap();
    assert_eq!(state.projects[0].alias.as_deref(), Some("My App"));
    assert_eq!(state.projects[0].setup_hook.as_deref(), Some("pnpm install"));

    state.projects[0].is_dirty = true;
    let mut stripped = state.projects[0].clone();
    stripped.current_branch = None;
    stripped.is_dirty = false;
    state.apply_event(RpcEventEnvelope {
        host_id: state.active_host_id.clone(),
        event_seq: state.last_event_seq + 1,
        timestamp: String::new(),
        event: RpcEvent::ProjectsUpdated { projects: vec![stripped] },
    });
    assert_eq!(state.projects[0].current_branch.as_deref(), Some("main"));
    assert!(state.projects[0].is_dirty);

    state.update_project(&pid, Some(String::new()), None, None).unwrap();
    assert_eq!(state.projects[0].alias, None);
    assert_eq!(state.projects[0].setup_hook.as_deref(), Some("pnpm install"));

    state.update_project(&pid, None, None, Some(String::new())).unwrap();
    assert_eq!(state.projects[0].setup_hook, None);
}

#[test]
fn archived_chats_lifecycle_event_sync_and_batch_operations()
{
    let client = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(client);

    let t1 = state.create_thread(AgentKind::Codex, ThreadSpace::Session, None, None, false).unwrap();
    let t2 = state.create_thread(AgentKind::Antigravity, ThreadSpace::Session, None, None, false).unwrap();
    let id1 = t1.summary.id.clone();
    let id2 = t2.summary.id.clone();

    state.update_thread_meta(&id1, None, None, Some(true)).unwrap();
    assert!(!state.threads.iter().any(|t| t.id == id1));
    assert!(state.archived_threads.iter().any(|t| t.id == id1));

    let mut archived_ev = t1.summary.clone();
    archived_ev.archived = true;
    state.apply_event(RpcEventEnvelope {
        host_id: state.active_host_id.clone(),
        event_seq: state.last_event_seq + 1,
        timestamp: String::new(),
        event: RpcEvent::ThreadUpdated(archived_ev),
    });
    assert!(!state.threads.iter().any(|t| t.id == id1));
    assert!(state.archived_threads.iter().any(|t| t.id == id1));
    let proj = state.sidebar_projection();
    assert!(!proj.ungrouped_sessions.iter().any(|t| t.id == id1));

    state.archived_threads.clear();
    state.open_settings(Some(SettingsSection::ArchivedChats));
    assert!(state.archived_threads.iter().any(|t| t.id == id1));

    state.unarchive_thread(&id1).unwrap();
    assert!(state.threads.iter().any(|t| t.id == id1));
    assert!(!state.archived_threads.iter().any(|t| t.id == id1));

    let (arch_ok, arch_fail) = state.archive_threads_batch(&[id1.clone(), id2.clone()]);
    assert_eq!((arch_ok, arch_fail), (2, 0));
    assert!(!state.threads.iter().any(|t| t.id == id1 || t.id == id2));
    assert_eq!(state.archived_threads.iter().filter(|t| t.id == id1 || t.id == id2).count(), 2);

    let (rest_ok, rest_fail) = state.unarchive_threads_batch(std::slice::from_ref(&id1));
    assert_eq!((rest_ok, rest_fail), (1, 0));
    assert!(state.threads.iter().any(|t| t.id == id1));
    assert!(!state.archived_threads.iter().any(|t| t.id == id1));

    let (del_ok, del_fail) = state.delete_threads_batch(&[id1.clone(), id2.clone()], true);
    assert_eq!((del_ok, del_fail), (2, 0));
    assert!(!state.threads.iter().any(|t| t.id == id1 || t.id == id2));
    assert!(!state.archived_threads.iter().any(|t| t.id == id1 || t.id == id2));
}

#[test]
fn edit_and_resend_creates_sibling_branch_and_switches_preserving_subsequent_turns()
{
    let adapter = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(adapter.clone());
    let thr = state.create_thread(AgentKind::Codex, ThreadSpace::Session, None, None, false).unwrap();
    let tid = thr.summary.id.clone();

    state.send_turn("Question 1".into()).unwrap();
    state.send_turn("Question 2 - original".into()).unwrap();
    state.send_turn("Question 3 - original followup".into()).unwrap();
    let orig_turns = state.active_thread.as_ref().unwrap().turns.clone();
    assert_eq!(orig_turns.len(), 3);
    let t2_orig_id = orig_turns[1].id.clone();
    let t3_orig_id = orig_turns[2].id.clone();

    // Edit turn 2 -> creates sibling branch 2/2 with turn 1 preserved and turn 3 hidden on branch 1/2.
    let branched = state.edit_and_resend_turn(&tid, &t2_orig_id, "Question 2 - edited".into()).unwrap();
    assert_eq!(branched.turns.len(), 2);
    assert_eq!(branched.turns[0].id, orig_turns[0].id);
    let t2_edited_id = branched.turns[1].id.clone();
    assert_ne!(t2_edited_id, t2_orig_id);
    let bi_edited = branched.turns[1].branch_info.as_ref().expect("branch_info on edited turn");
    assert_eq!(bi_edited.sibling_index, 2);
    assert_eq!(bi_edited.sibling_count, 2);
    assert_eq!(bi_edited.prev_turn_id.as_deref(), Some(t2_orig_id.as_str()));
    assert_eq!(bi_edited.next_turn_id, None);

    // Timeline display blocks expose turn_id and branch_info on UserMessage.
    let blocks = build_thread_display_blocks(&branched.turns, ActivityDisplayMode::CompactCollapsed, Language::ZhCn);
    let edited_user = blocks
        .iter()
        .find_map(|b| match b {
            TimelineDisplayBlock::UserMessage { turn_id, text, branch_info, .. } if turn_id == &t2_edited_id => Some((text.clone(), branch_info.clone())),
            _ => None,
        })
        .expect("edited user block present");
    assert_eq!(edited_user.0, "Question 2 - edited");
    assert_eq!(edited_user.1.as_ref().map(|b| (b.sibling_index, b.sibling_count)), Some((2, 2)));

    // Follow-up on branch 2/2 extends branch 2/2 independently.
    state.send_turn("Question 3 - edited followup".into()).unwrap();
    assert_eq!(state.active_thread.as_ref().unwrap().turns.len(), 3);
    let t3_edited_id = state.active_thread.as_ref().unwrap().turns[2].id.clone();
    assert_ne!(t3_edited_id, t3_orig_id);

    // Switch back to branch 1/2 -> restores original turn 2 AND original turn 3!
    let switched = state.switch_turn_branch(&tid, &t2_orig_id).unwrap();
    assert_eq!(switched.turns.len(), 3);
    assert_eq!(switched.turns[1].id, t2_orig_id);
    assert_eq!(switched.turns[2].id, t3_orig_id);
    let bi_orig = switched.turns[1].branch_info.as_ref().expect("branch_info on original turn");
    assert_eq!(bi_orig.sibling_index, 1);
    assert_eq!(bi_orig.sibling_count, 2);
    assert_eq!(bi_orig.next_turn_id.as_deref(), Some(t2_edited_id.as_str()));

    // Switch forward to branch 2/2 -> restores edited turn 2 AND edited turn 3!
    let switched_back = state.switch_turn_branch(&tid, &t2_edited_id).unwrap();
    assert_eq!(switched_back.turns.len(), 3);
    assert_eq!(switched_back.turns[1].id, t2_edited_id);
    assert_eq!(switched_back.turns[2].id, t3_edited_id);

    // Guard: cannot edit or switch while a turn is actively running.
    adapter.set_thread_active_status(&tid, Some(TurnStatus::Running));
    state.active_thread.as_mut().unwrap().summary.active_turn_status = Some(TurnStatus::Running);
    assert!(state.edit_and_resend_turn(&tid, &t2_edited_id, "blocked".into()).is_err());
    assert!(state.switch_turn_branch(&tid, &t2_orig_id).is_err());
}

#[cfg(feature = "gui")]
#[test]
fn tray_command_id_resolution_maps_static_and_nested_recent_threads()
{
    use crate::tray::{build_tray_menu_model, resolve_tray_command_event, DesktopTrayEvent, TrayMenuSnapshot, TrayRecentThread};
    let snapshot = TrayMenuSnapshot {
        language: Language::ZhCn,
        recent_threads: (1..=6)
            .map(|i| TrayRecentThread {
                id: format!("thr-{i}"),
                title: format!("Chat {i}"),
            })
            .collect(),
    };
    let entries = build_tray_menu_model(&snapshot);
    assert_eq!(resolve_tray_command_event(&entries, 11), Some(DesktopTrayEvent::NewChat));
    assert_eq!(resolve_tray_command_event(&entries, 12), Some(DesktopTrayEvent::ShowWindow));
    assert_eq!(resolve_tray_command_event(&entries, 14), Some(DesktopTrayEvent::QuitApp));
    assert_eq!(resolve_tray_command_event(&entries, 100), Some(DesktopTrayEvent::OpenThread("thr-1".into())));
    assert_eq!(resolve_tray_command_event(&entries, 201), Some(DesktopTrayEvent::OpenThread("thr-5".into())));
    assert_eq!(resolve_tray_command_event(&entries, 999), None);
}

#[test]
fn switching_to_wsl_host_preserves_wsl_identity_and_active_state_even_if_daemon_reports_local()
{
    use crate::client::HostClient;

    struct RawLocalReportingWslClient
    {
        inner: InMemoryHostAdapter,
        wsl_info: HostInfo,
    }

    impl HostClient for RawLocalReportingWslClient
    {
        fn host_info(&self) -> HostInfo
        {
            self.wsl_info.clone()
        }

        fn call(&self, request: RpcRequest) -> Result<RpcResponse, RpcError>
        {
            // Simulate a daemon inside WSL whose raw `HostGetInfo` reports `host_id = "local"`, `kind = Local`, `os = "linux"`.
            if matches!(request, RpcRequest::HostGetInfo) {
                let mut raw = self.inner.host_info();
                raw.host_id = "local".into();
                raw.display_name = "nixos".into();
                raw.kind = HostKind::Local;
                raw.transport = TransportMode::LocalIpc;
                raw.os = "linux".into();
                raw.distribution = None;
                return Ok(RpcResponse::HostInfo(Box::new(raw)));
            }
            self.inner.call(request)
        }

        fn drain_events(&self) -> Vec<RpcEventEnvelope>
        {
            self.inner.drain_events()
        }
    }

    let local = Arc::new(InMemoryHostAdapter::seeded("local", "Windows", HostKind::Local));
    let mut state = WorkspaceState::new(local);

    let wsl_inner = InMemoryHostAdapter::seeded("wsl:NixOS", "WSL NixOS", HostKind::Wsl);
    let mut wsl_info = wsl_inner.host_info();
    wsl_info.host_id = "wsl:NixOS".into();
    wsl_info.display_name = "WSL NixOS".into();
    wsl_info.kind = HostKind::Wsl;
    wsl_info.transport = TransportMode::WslBridge;
    wsl_info.distribution = Some("NixOS".into());

    state.register_connected_wsl_host("NixOS", Arc::new(RawLocalReportingWslClient { inner: wsl_inner, wsl_info }));
    state.switch_host("wsl:NixOS").unwrap();

    assert_eq!(state.active_host_id, "wsl:NixOS");
    assert_eq!(state.hosts.len(), 2);
    assert_eq!(state.hosts[0].host_id, "local");
    assert_eq!(state.hosts[0].kind, HostKind::Local);
    assert_eq!(state.hosts[1].host_id, "wsl:NixOS");
    assert_eq!(state.hosts[1].kind, HostKind::Wsl);
    assert_eq!(state.hosts[1].transport, TransportMode::WslBridge);
    assert_eq!(state.hosts[1].distribution.as_deref(), Some("NixOS"));
    assert_eq!(crate::i18n::host_display_name(Language::ZhCn, Some(&state.hosts[1])), "WSL · NixOS");
    // Exactly one host matches `active_host_id` so only the non-active host shows "设为当前".
    assert_eq!(state.hosts.iter().filter(|h| h.host_id == state.active_host_id).count(), 1);
}

#[test]
fn async_terminal_registration_replays_early_wsl_output_and_wsl_browser_requests_screencast()
{
    use base64::Engine;

    let local = Arc::new(InMemoryHostAdapter::seeded("local", "Windows", HostKind::Local));
    let mut state = WorkspaceState::new(local);
    let wsl = Arc::new(InMemoryHostAdapter::seeded("wsl:NixOS", "WSL NixOS", HostKind::Wsl));
    state.register_connected_wsl_host("NixOS", wsl);
    state.switch_host("wsl:NixOS").unwrap();

    // WSL host must always request remote screencast even if daemon reports a Linux `shm_path`.
    assert!(state.browser_requires_remote_screencast());

    // Early `TerminalOutput` arriving before async `OpenTerminalSession` registers is buffered & replayed.
    let early_b64 = base64::engine::general_purpose::STANDARD.encode("marcus@nixos:~$ ");
    let next_seq = state.last_event_seq + 1;
    state.apply_event(RpcEventEnvelope {
        event_seq: next_seq,
        host_id: "wsl:NixOS".into(),
        timestamp: "2026-12-29T12:00:00Z".into(),
        event: RpcEvent::TerminalOutput {
            session_id: "term-wsl-early".into(),
            data_base64: early_b64,
        },
    });
    state.register_opened_host_terminal("pty-1", "wsl:NixOS".into(), "term-wsl-early".into(), "zsh".into(), "/home/marcus".into(), (80, 24));
    let plain = state.terminal_sessions.get("pty-1").expect("registered terminal").plain_text();
    assert!(plain.contains("marcus@nixos:~$"), "expected replayed prompt, got: {plain:?}");
}

#[test]
fn right_sidebar_state_is_bound_per_session_and_restored_on_revisit()
{
    let local = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(local);

    // 1. Open Files + Terminal on project thread A (`thr-proj`)
    state.select_thread("thr-proj").unwrap();
    assert!(!state.inspector_open);
    assert!(state.right_tabs.is_empty());

    let files_tab_id = state.open_right_tool(InspectorTab::Files).expect("open files tab");
    let term_tab_id = state.open_right_tool(InspectorTab::Terminal).expect("open terminal tab");
    let pty_id = match &state.right_tabs.iter().find(|t| t.id == term_tab_id).unwrap().kind {
        RightTabKind::Terminal { pty_id } => pty_id.clone(),
        other => panic!("expected terminal tab, got {other:?}"),
    };
    state.open_host_terminal(&pty_id, 80, 24).unwrap();
    assert!(state.inspector_open);
    assert_eq!(state.right_tabs.len(), 2);
    assert_eq!(state.active_right_tab_id.as_deref(), Some(term_tab_id.as_str()));
    assert!(state.terminal_sessions.contains_key(&pty_id));

    // 2. Switching to another thread B (same project OR different space) resets sidebar to closed & empty
    let thr_b = state.create_thread(AgentKind::Codex, ThreadSpace::Project, None, Some("proj-akmux".into()), false).unwrap();
    assert!(!state.inspector_open);
    assert!(state.right_tabs.is_empty());
    assert!(state.active_right_tab_id.is_none());
    // Live PTY from thread A stays alive in background while parked
    assert!(state.terminal_sessions.contains_key(&pty_id));
    assert!(state.has_terminal_tab_anywhere(&pty_id));

    // Switching to an existing untouched thread (`thr-welcome`) also stays closed & empty
    state.select_thread("thr-welcome").unwrap();
    assert!(!state.inspector_open);
    assert!(state.right_tabs.is_empty());

    // 3. Returning to thread A restores its exact open sidebar, tabs, active tab, and live terminal
    state.select_thread("thr-proj").unwrap();
    assert!(state.inspector_open);
    assert_eq!(state.right_tabs.len(), 2);
    assert_eq!(state.right_tabs[0].id, files_tab_id);
    assert_eq!(state.active_right_tab_id.as_deref(), Some(term_tab_id.as_str()));
    assert_eq!(state.inspector_tab, InspectorTab::Terminal);
    assert!(state.terminal_sessions.contains_key(&pty_id));

    // 4. Entering a New Chat draft parks thread A and resets sidebar; opening Files in draft and sending
    //    the first message keeps the sidebar attached to the newly created thread.
    state.enter_new_thread_draft(ThreadSpace::Project, None, Some("proj-akmux".into()));
    assert!(!state.inspector_open);
    assert!(state.right_tabs.is_empty());
    let draft_files = state.open_right_tool(InspectorTab::Files).expect("draft files");
    assert!(state.inspector_open);
    state.submit_composer_input("First draft message".into()).unwrap();
    let created_id = state.active_thread.as_ref().unwrap().summary.id.clone();
    assert!(state.inspector_open);
    assert_eq!(state.right_tabs.len(), 1);
    assert_eq!(state.right_tabs[0].id, draft_files);

    // 5. Deleting a parked thread (`thr-proj`) cleans up its parked sidebar & terminates its PTY
    state.select_thread(&thr_b.summary.id).unwrap();
    assert!(!state.inspector_open);
    state.delete_thread("thr-proj").unwrap();
    assert!(!state.terminal_sessions.contains_key(&pty_id));
    assert!(!state.has_terminal_tab_anywhere(&pty_id));

    // Switching back to the created draft thread still restores its Files tab cleanly
    state.select_thread(&created_id).unwrap();
    assert!(state.inspector_open);
    assert_eq!(state.right_tabs.len(), 1);
    assert_eq!(state.right_tabs[0].id, draft_files);
}

#[test]
fn active_host_selection_persists_across_restarts_and_restores_wsl_host()
{
    let tmp = tempfile::tempdir().unwrap();
    let prefs_path = tmp.path().join("desktop-prefs.json");

    // Session 1: connect WSL NixOS and set it as active -> persisted to disk
    let local1 = Arc::new(InMemoryHostAdapter::seeded("local", "Windows", HostKind::Local));
    let mut state1 = WorkspaceState::with_preferences(local1, crate::preferences::DesktopPreferences::default(), Some(prefs_path.clone()));
    let wsl1 = Arc::new(InMemoryHostAdapter::seeded("wsl:NixOS", "WSL NixOS", HostKind::Wsl));
    assert!(!state1.register_connected_wsl_host("NixOS", wsl1));
    state1.switch_host("wsl:NixOS").unwrap();
    assert_eq!(state1.preferences.last_active_host_id.as_deref(), Some("wsl:NixOS"));

    // Session 2: reload preferences from disk -> pending restore targets `wsl:NixOS` first
    let loaded_prefs = crate::preferences::DesktopPreferences::load_from(&prefs_path);
    assert_eq!(loaded_prefs.last_active_host_id.as_deref(), Some("wsl:NixOS"));
    let local2 = Arc::new(InMemoryHostAdapter::seeded("local", "Windows", HostKind::Local));
    let mut state2 = WorkspaceState::with_preferences(local2, loaded_prefs, Some(prefs_path.clone()));
    assert_eq!(state2.startup_wsl_distros_to_connect(), vec!["NixOS".to_owned()]);

    // When WSL NixOS finishes connecting, `register_connected_wsl_host` signals auto-activation
    let wsl2 = Arc::new(InMemoryHostAdapter::seeded("wsl:NixOS", "WSL NixOS", HostKind::Wsl));
    assert!(state2.register_connected_wsl_host("NixOS", wsl2));
    state2.switch_host("wsl:NixOS").unwrap();
    assert_eq!(state2.active_host_id, "wsl:NixOS");

    // Removing the active WSL host falls back to `local` and persists `local`
    state2.remove_host("wsl:NixOS").unwrap();
    assert_eq!(state2.active_host_id, "local");
    let reloaded_after_rm = crate::preferences::DesktopPreferences::load_from(&prefs_path);
    assert_eq!(reloaded_after_rm.last_active_host_id.as_deref(), Some("local"));
}
