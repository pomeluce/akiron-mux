use std::sync::Arc;

use akmux_protocol::*;

use crate::client::InMemoryHostAdapter;
use crate::i18n::Language;
use crate::state::*;

#[test]
fn m2_right_sidebar_tabs_empty_session_side_chat_browser_tools_and_undo()
{
    let local = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(local);

    // 1. Blank session defaults to empty-session context (`2g`: only Terminal card on Home)
    assert!(state.is_empty_session_context());
    state.ensure_right_sidebar_open_home();
    assert!(state.inspector_open);
    assert_eq!(state.right_tabs.len(), 1);
    assert_eq!(state.right_tabs[0].kind, RightTabKind::Home);

    // 2. Selecting a thread unlocks all 4 cards (`!is_empty_session_context`)
    state.select_thread("thr-welcome").unwrap();
    assert!(!state.is_empty_session_context());

    // 3. Searching from Home transforms current tab into Browser and updates tab title
    state.open_browser_from_query("gpui rust".into()).unwrap();
    assert!(matches!(state.active_right_tab().unwrap().kind, RightTabKind::Browser { .. }));
    assert_eq!(state.browser_find_in_page("gpui".into(), true).unwrap(), (1, 2));
    assert_eq!(state.browser_adjust_zoom(20).unwrap(), 120);
    assert_eq!(state.browser_print_to_pdf().unwrap().file_name, "page.pdf");
    assert_eq!(state.browser_capture_screenshot(false).unwrap().file_name, "screenshot.png");
    assert!(!state.refresh_browser_history().unwrap().is_empty());
    state.browser_clear_data(true, true, true).unwrap();
    assert!(state.browser_history.is_empty());
    assert!(state.browser_session.is_none());

    // 4. Side Chat runs independently without mutating `active_thread` (`2f`)
    state.new_right_tab_home();
    state.transform_active_right_tab(RightTabKind::SideChat { thread_id: None });
    state.send_side_chat_turn("Side question".into()).unwrap();
    assert_eq!(state.active_thread.as_ref().unwrap().summary.id, "thr-welcome");
    assert!(state.side_chat_thread.is_some());
    assert_ne!(state.side_chat_thread.as_ref().unwrap().summary.id, "thr-welcome");

    // 5. Open changes for edited file & safe per-turn Undo (`2h`)
    state.open_changes_for_file(Some("src/lib.rs".into()));
    assert_eq!(state.diff_selected_file.as_deref(), Some("src/lib.rs"));
    let (restored, _) = state.undo_turn_edits("thr-welcome", "turn-1").unwrap();
    assert_eq!(restored, vec!["src/lib.rs".to_owned()]);
}

#[test]
fn m3_ten_section_settings_preferences_theme_and_mcp_controllers()
{
    let local = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(local);

    for sec in [
        SettingsSection::General,
        SettingsSection::ArchivedChats,
        SettingsSection::Appearance,
        SettingsSection::Notifications,
        SettingsSection::KeyboardShortcuts,
        SettingsSection::Plugins,
        SettingsSection::Browser,
        SettingsSection::ModelsAndProviders,
        SettingsSection::Connections,
        SettingsSection::CodeReview,
        SettingsSection::Worktrees,
    ] {
        state.open_settings(Some(sec));
        assert_eq!(state.settings_section, sec);
    }

    // MCP Plugins controller
    let mcps = state.refresh_mcp_servers().unwrap();
    assert_eq!(mcps.len(), 1);
    let saved = state
        .save_mcp_server(
            AgentKind::Codex,
            "docs".into(),
            McpTransportKind::Http,
            None,
            vec![],
            Some("https://docs.example.com/mcp".into()),
            true,
        )
        .unwrap();
    assert_eq!(saved[0].name, "docs");

    // Appearance presets & custom palette resolution
    state.update_preferences(|pr| {
        pr.theme_mode = crate::theme::ThemeMode::Dark;
        pr.theme_preset = crate::preferences::ThemePreset::Slate;
        pr.accent_color = crate::preferences::AccentColor::Emerald;
        pr.streamer_mode = true;
    });
    let pal = crate::theme::NeutralPalette::resolve_with_prefs(&state.preferences);
    assert!(pal.is_dark);
    assert_eq!(pal.accent_bg, 0x10A37F);
    // Unified neutral ChatGPT button surface in Dark mode (`#17`, `#20`), while circular Send stays monochrome
    assert_eq!(pal.primary_btn_bg, 0x353535);
    assert_eq!(pal.primary_btn_fg, 0xECECEC);
    assert_eq!(pal.send_btn_bg, 0xECECEC);
    assert_eq!(pal.send_btn_fg, 0x0D0D0D);
    assert_eq!(pal.canvas_bg, 0x181E28);
}

#[test]
fn v31_feedback_regressions_session_scope_model_switch_and_neutral_buttons()
{
    let prefs = crate::preferences::DesktopPreferences::default();
    assert!(prefs.translucent_sidebar, "translucent sidebar defaults to enabled (#13)");
    assert_eq!(
        prefs.window_close_action,
        crate::preferences::WindowCloseAction::MinimizeToTray,
        "closing window minimizes to tray by default (#15b)"
    );
    let light = crate::theme::NeutralPalette::LIGHT;
    assert_eq!(light.primary_btn_bg, 0xEAEAEA);
    assert_eq!(light.primary_btn_fg, 0x0D0D0D);
    assert_eq!(light.send_btn_bg, 0x0D0D0D);
    assert_eq!(light.send_btn_fg, 0xFFFFFF);

    let local = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(local);

    // Create a Session Space thread and verify switching model preserves the active thread (#7)
    let created = state.create_thread(AgentKind::Codex, ThreadSpace::Session, None, None, false).unwrap();
    let tid = created.summary.id.clone();
    state.select_composer_agent(AgentKind::Codex);
    state.select_composer_model_and_thinking("gpt-5.4".into(), Some("ultra".into()));
    assert_eq!(state.active_thread.as_ref().map(|t| t.summary.id.as_str()), Some(tid.as_str()));
    assert_eq!(state.active_thread.as_ref().and_then(|t| t.model.as_deref()), Some("gpt-5.4"));
    assert_eq!(state.active_thread.as_ref().and_then(|t| t.reasoning_effort.as_deref()), Some("ultra"));

    // Session Space Right Sidebar restricts to Files & Browser only (no Side Chat / Terminal / Changes, #10)
    assert!(state.is_session_space_context());
    let _ = state.open_right_tool(InspectorTab::Diff);
    assert!(!state.right_tabs.iter().any(|t| matches!(t.kind, RightTabKind::Changes)));
    let _ = state.open_right_tool(InspectorTab::Terminal);
    assert!(!state.right_tabs.iter().any(|t| matches!(t.kind, RightTabKind::Terminal { .. })));
    let _ = state.open_right_tool(InspectorTab::SideChat);
    assert!(!state.right_tabs.iter().any(|t| matches!(t.kind, RightTabKind::SideChat { .. })));
    let _ = state.open_right_tool(InspectorTab::Files);
    assert!(state.right_tabs.iter().any(|t| matches!(t.kind, RightTabKind::Files)));
}

#[test]
fn v32_host_terminal_autoclose_side_chat_inheritance_and_localized_errors()
{
    let local = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let wsl = Arc::new(InMemoryHostAdapter::seeded("wsl-ubuntu", "WSL Ubuntu", HostKind::Wsl));
    let mut state = WorkspaceState::new(local);
    state.add_host(wsl);

    // 1. Localized RPC errors (#2, #6)
    let brw_err = RpcError::new(RpcErrorCode::Unsupported, "built-in browser runtime is disabled").with_diagnostic(DiagnosticCode::BrowserRuntimeDisabled);
    let zh_brw = format_concise_rpc_error(&brw_err, Language::ZhCn);
    assert!(zh_brw.contains("设置 → 浏览器"), "expected localized ZhCn browser disabled toast, got: {zh_brw}");
    let en_brw = format_concise_rpc_error(&brw_err, Language::English);
    assert!(en_brw.contains("Settings → Browser"));

    let lock_err = RpcError::new(RpcErrorCode::Conflict, "session locked").with_diagnostic(DiagnosticCode::SessionLockedInOtherApp);
    assert!(format_concise_rpc_error(&lock_err, Language::ZhCn).contains("另一个应用中打开"));
    assert!(format_concise_rpc_error(&lock_err, Language::English).contains("open in another app"));

    // 2. Side Chat inherits main thread's Agent, Model, Thinking, and Approval Permission (#5)
    state.select_thread("thr-proj").unwrap();
    state.select_composer_permission(ApprovalPermissionMode::AutoEdit);
    let _ = state.open_right_tool(InspectorTab::SideChat);
    assert_eq!(state.selected_side_chat_agent(), Some(AgentKind::Antigravity));
    assert_eq!(state.selected_side_chat_model().as_deref(), Some("gemini-4-neon"));
    assert_eq!(state.selected_side_chat_permission(), ApprovalPermissionMode::AutoEdit);

    // 3. Host-native Terminal runs on active Host & auto-closes tab on shell `exit` (#4a, #10)
    let tab_id = state.open_right_tool(InspectorTab::Terminal).expect("open terminal in project space");
    let pty_id = match &state.right_tabs.iter().find(|t| t.id == tab_id).unwrap().kind {
        RightTabKind::Terminal { pty_id } => pty_id.clone(),
        other => panic!("expected terminal tab, got {other:?}"),
    };
    state.open_host_terminal(&pty_id, 80, 24).unwrap();
    assert!(state.poll_events());
    assert!(state.terminal_sessions.get(&pty_id).unwrap().plain_text().contains("akmux-host:"));

    // Writing `exit\r` triggers RpcEvent::TerminalExited which automatically closes the tab!
    state.write_host_terminal(&pty_id, b"exit\r");
    assert!(state.poll_events());
    assert!(!state.terminal_sessions.contains_key(&pty_id));
    assert!(!state.right_tabs.iter().any(|t| t.id == tab_id), "terminal tab must auto-close on exit");

    // 4. Switching Host to WSL clears old host terminals & opens terminal on WSL host (#10)
    let _ = state.open_right_tool(InspectorTab::Terminal);
    state.switch_host("wsl-ubuntu").unwrap();
    assert!(state.terminal_sessions.is_empty());
    assert!(!state.right_tabs.iter().any(|t| matches!(t.kind, RightTabKind::Terminal { .. })));
    state.select_thread("thr-proj").unwrap();
    let wsl_tab = state.open_right_tool(InspectorTab::Terminal).unwrap();
    let wsl_pty = match &state.right_tabs.iter().find(|t| t.id == wsl_tab).unwrap().kind {
        RightTabKind::Terminal { pty_id } => pty_id.clone(),
        _ => unreachable!(),
    };
    state.open_host_terminal(&wsl_pty, 100, 30).unwrap();
    assert_eq!(state.terminal_sessions.get(&wsl_pty).unwrap().host_id, "wsl-ubuntu");
}

#[test]
fn v32_cef_browser_settings_subpages_extensions_and_password_reveal_clear_on_exit()
{
    let local = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(local);

    // 1. Downloading browser runtime reports managed_cef (never Chrome for Testing)
    let st = state.download_browser_runtime().unwrap();
    assert_eq!(st.source.as_deref(), Some("managed_cef"));
    assert!(st.version.as_deref().unwrap_or("").contains("158.0.7"));

    // 2. Secondary sub-page drill-down for Extensions (#7)
    state.open_browser_settings_subpage(BrowserSettingsSubpage::Extensions);
    assert_eq!(state.shell_mode, ShellMode::Settings);
    assert_eq!(state.settings_section, SettingsSection::Browser);
    assert_eq!(state.browser_settings_subpage, BrowserSettingsSubpage::Extensions);
    let exts = state
        .install_browser_extension("https://chromewebstore.google.com/detail/demo/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into())
        .unwrap();
    assert_eq!(exts.len(), 1);
    assert!(exts[0].options_url.is_some());
    let eid = exts[0].id.clone();
    let exts = state.toggle_browser_extension(&eid, false).unwrap();
    assert!(!exts[0].enabled);

    // 3. Secondary sub-page drill-down for Passwords with local-only reveal & auto-mask on exit (#7)
    state.open_browser_settings_subpage(BrowserSettingsSubpage::Passwords);
    assert_eq!(state.browser_settings_subpage, BrowserSettingsSubpage::Passwords);
    let pwds = state.save_browser_password("https://github.com".into(), "marcus".into(), "s3cr3t-pass!".into()).unwrap();
    assert_eq!(pwds.len(), 1);
    let pid = pwds[0].id.clone();
    assert!(!state.revealed_browser_passwords.contains_key(&pid));

    let revealed = state.reveal_browser_password(&pid).unwrap();
    assert_eq!(revealed, "s3cr3t-pass!");
    assert_eq!(state.revealed_browser_passwords.get(&pid).map(String::as_str), Some("s3cr3t-pass!"));

    // Switching back to Main sub-page MUST immediately wipe revealed plaintext secrets!
    state.set_browser_settings_subpage(BrowserSettingsSubpage::Main);
    assert!(state.revealed_browser_passwords.is_empty());

    // Re-reveal and verify exit_settings() also wipes plaintext secrets
    state.open_browser_settings_subpage(BrowserSettingsSubpage::Passwords);
    let _ = state.reveal_browser_password(&pid).unwrap();
    assert!(!state.revealed_browser_passwords.is_empty());
    state.exit_settings();
    assert!(state.revealed_browser_passwords.is_empty());
    assert_eq!(state.browser_settings_subpage, BrowserSettingsSubpage::Main);
}

#[test]
fn v33_marketplaces_plugins_dev_pack_and_thread_cache_work()
{
    let local = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(local);

    // 1. Plugins hub & marketplace CRUD + independent Plugin/MCP/Skill catalogs + targeted Skill install (#3, #7, #8, #10)
    state.open_settings(Some(SettingsSection::Plugins));
    assert_eq!(state.marketplaces.len(), 3);
    let added = state
        .add_marketplace("Custom Skills".into(), MarketplaceKind::Skill, "https://github.com/acme/skills".into())
        .unwrap();
    assert_eq!(added.len(), 4);

    let plug_catalog = state.refresh_marketplace_catalog(MarketplaceKind::Plugin).unwrap();
    assert!(!plug_catalog.is_empty());
    assert!(plug_catalog.iter().all(|c| c.kind == MarketplaceKind::Plugin));
    let mcp_catalog = state.refresh_marketplace_catalog(MarketplaceKind::Mcp).unwrap();
    assert!(!mcp_catalog.is_empty());
    assert!(mcp_catalog.iter().all(|c| c.kind == MarketplaceKind::Mcp));
    // Switching to Skills must never wipe out MCP's cached catalog (#3)
    let skill_catalog = state.refresh_marketplace_catalog(MarketplaceKind::Skill).unwrap();
    assert!(!skill_catalog.is_empty());
    assert!(!state.marketplace_catalog_for(MarketplaceKind::Mcp).is_empty());

    let installed = state.install_marketplace_item(plug_catalog[0].clone()).unwrap();
    assert_eq!(installed.len(), 1);
    let pid = installed[0].id.clone();
    let toggled = state.toggle_installed_plugin(&pid, false).unwrap();
    assert!(!toggled[0].enabled);
    let after_rm = state.remove_installed_plugin(&pid).unwrap();
    assert!(after_rm.is_empty());

    // Install MCP from online registry -> marks installed in MCP catalog
    let _ = state
        .install_marketplace_item_with_target(mcp_catalog[0].clone(), SkillScope::SharedGlobal, Some(AgentKind::Codex))
        .unwrap();
    assert!(state.marketplace_catalog_for(MarketplaceKind::Mcp)[0].installed);

    // Install online skill with '&' and spaces for a specific Agent -> succeeds & marks installed (#10)
    let before_skills = state.skills.len();
    let _ = state
        .install_marketplace_item_with_target(skill_catalog[0].clone(), SkillScope::AgentGlobal, Some(AgentKind::Codex))
        .unwrap();
    assert!(state.skills.len() > before_skills);
    assert!(state
        .skills
        .iter()
        .any(|s| s.name == "release-notes-writer" && s.scope == SkillScope::AgentGlobal && s.owner_agent == Some(AgentKind::Codex)));
    assert!(state.marketplace_catalog_for(MarketplaceKind::Skill)[0].installed);

    // 2. Developer Mode Pack & Update Extensions (#3)
    let dl = state.pack_browser_extension("/tmp/my-ext".into()).unwrap();
    assert!(dl.file_name.ends_with(".zip"));
    assert!(state.update_browser_extensions().is_ok());

    // 3. Fast thread cache populates on select_thread & serves instant revisit (#11)
    let tid = state.threads[0].id.clone();
    state.select_thread(&tid).unwrap();
    assert!(state.thread_cache.contains_key(&tid));

    // 4. Right sidebar tab menu batch operations: close others, close to right, close all (#6)
    let t1 = state.new_right_tab_home();
    let t2 = state.new_right_tab_home();
    let t3 = state.new_right_tab_home();
    let t4 = state.new_right_tab_home();
    assert_eq!(state.right_tabs.len(), 4);
    state.close_right_tabs_to_right(&t2);
    assert_eq!(state.right_tabs.len(), 2);
    assert_eq!(state.right_tabs[0].id, t1);
    assert_eq!(state.right_tabs[1].id, t2);
    let _ = (t3, t4);
    state.close_other_right_tabs(&t2);
    assert_eq!(state.right_tabs.len(), 1);
    assert_eq!(state.active_right_tab_id.as_deref(), Some(t2.as_str()));
    state.close_all_right_tabs();
    assert!(state.right_tabs.is_empty());
    assert!(!state.inspector_open);
}

#[test]
fn v34_browser_ext_reload_multi_agent_marketplace_picker_and_defaults()
{
    let local = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(local);

    // 1. Default approval permission is AutoEdit ("自动", #10) and translucent sidebar is on (#11)
    assert_eq!(ApprovalPermissionMode::default(), ApprovalPermissionMode::AutoEdit);
    assert_eq!(state.host_workspace_settings.default_permission_mode, ApprovalPermissionMode::AutoEdit);
    assert_eq!(state.new_thread_draft.permission_mode, ApprovalPermissionMode::AutoEdit);
    assert!(state.preferences.translucent_sidebar);
    let created = state.create_thread(AgentKind::Codex, ThreadSpace::Session, None, None, false).unwrap();
    assert_eq!(created.permission_mode, ApprovalPermissionMode::AutoEdit);

    let mut ws = state.host_workspace_settings.clone();
    ws.default_permission_mode = ApprovalPermissionMode::Ask;
    state.save_host_workspace_settings(ws).unwrap();
    state.enter_new_thread_draft(ThreadSpace::Session, None, None);
    assert_eq!(state.new_thread_draft.permission_mode, ApprovalPermissionMode::Ask);

    // 2. Multi-agent Marketplace install tracks per-agent coverage cleanly (#2)
    let skill_catalog = state.refresh_marketplace_catalog(MarketplaceKind::Skill).unwrap();
    let item = skill_catalog[0].clone();
    state
        .install_marketplace_item_with_target(item.clone(), SkillScope::AgentGlobal, Some(AgentKind::Codex))
        .unwrap();
    let after_codex = &state.marketplace_catalog_for(MarketplaceKind::Skill)[0];
    assert_eq!(after_codex.installed_agents, vec![AgentKind::Codex]);
    assert!(!after_codex.installed_global);

    // Installing the same Skill for a second Agent succeeds and merges coverage
    state
        .install_marketplace_item_with_target(item, SkillScope::AgentGlobal, Some(AgentKind::Antigravity))
        .unwrap();
    let after_both = &state.marketplace_catalog_for(MarketplaceKind::Skill)[0];
    assert!(after_both.installed_agents.contains(&AgentKind::Codex));
    assert!(after_both.installed_agents.contains(&AgentKind::Antigravity));

    // Same multi-agent merge for Plugins & MCP
    let plug_catalog = state.refresh_marketplace_catalog(MarketplaceKind::Plugin).unwrap();
    let p_item = plug_catalog[0].clone();
    state
        .install_marketplace_item_with_target(p_item.clone(), SkillScope::AgentGlobal, Some(AgentKind::Codex))
        .unwrap();
    state
        .install_marketplace_item_with_target(p_item, SkillScope::AgentGlobal, Some(AgentKind::Antigravity))
        .unwrap();
    let p_after = &state.marketplace_catalog_for(MarketplaceKind::Plugin)[0];
    assert!(p_after.installed_agents.contains(&AgentKind::Codex));
    assert!(p_after.installed_agents.contains(&AgentKind::Antigravity));

    let mcp_catalog = state.refresh_marketplace_catalog(MarketplaceKind::Mcp).unwrap();
    let m_item = mcp_catalog[0].clone();
    state
        .install_marketplace_item_with_target(m_item.clone(), SkillScope::AgentGlobal, Some(AgentKind::Codex))
        .unwrap();
    state
        .install_marketplace_item_with_target(m_item, SkillScope::AgentGlobal, Some(AgentKind::Antigravity))
        .unwrap();
    let m_after = &state.marketplace_catalog_for(MarketplaceKind::Mcp)[0];
    assert!(m_after.installed_agents.contains(&AgentKind::Codex));
    assert!(m_after.installed_agents.contains(&AgentKind::Antigravity));

    // 3. Browser Web Store extension install reloads active tab seamlessly & keeps Tab 1 isolated (#1)
    state.select_thread("thr-proj").unwrap();
    state.open_browser_from_query("https://example.com".into()).unwrap();
    let tab1_id = state.active_right_tab_id.clone().unwrap();
    let cws_url = "https://chromewebstore.google.com/detail/demo/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    state.open_browser_in_new_tab(cws_url.into()).unwrap();
    let tab2_id = state.active_right_tab_id.clone().unwrap();
    assert_ne!(tab1_id, tab2_id);

    state.toasts.clear();
    state.install_browser_extension(cws_url.into()).unwrap();
    // Session must automatically reload (never left blank / NotFound) and diagnostics must not spam error toasts
    assert!(state.browser_session.is_some());
    state.refresh_browser_diagnostics().unwrap();
    assert!(!state.toasts.iter().any(|t| t.level == ToastLevel::Error));

    // Closing Web Store Tab 2 must restore Tab 1's URL intact (never clobbered by CWS URL)
    state.close_right_tab(&tab2_id);
    assert_eq!(state.active_right_tab_id.as_deref(), Some(tab1_id.as_str()));
    match &state.active_right_tab().unwrap().kind {
        RightTabKind::Browser { url, .. } => assert_eq!(url, "https://example.com"),
        other => panic!("expected Browser tab, got {other:?}"),
    }

    // 4. Browser Pick Element live hover & click confirmation (#5)
    state.browser_pick_mode = true;
    state.hover_browser_element(120.0, 80.0);
    let hovered = state.browser_hovered_element.as_ref().expect("hover should capture element rect");
    assert!(hovered.rect[2] > 0.0 && hovered.rect[3] > 0.0);

    let picked = state.pick_browser_element(120.0, 80.0).unwrap();
    assert!(!state.browser_pick_mode);
    assert!(state.browser_hovered_element.is_none());
    assert_eq!(state.browser_last_picked_element.as_ref().map(|(e, _)| e.selector.as_str()), Some(picked.selector.as_str()));
    assert!(state.toasts.iter().any(|t| t.level == ToastLevel::Success));
}

#[test]
fn project_alias_and_worktree_hook_update_and_clear_independently()
{
    let client = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(client);
    let pid = state.projects[0].id.clone();

    // Set alias only — must not alter setup_hook and must keep live git branch
    state.update_project(&pid, Some("My App".into()), None, None).unwrap();
    assert_eq!(state.projects[0].alias.as_deref(), Some("My App"));
    assert_eq!(state.projects[0].setup_hook, None);
    assert_eq!(state.projects[0].current_branch.as_deref(), Some("main"));

    // Set setup_hook only — must preserve alias
    state.update_project(&pid, None, None, Some("pnpm install".into())).unwrap();
    assert_eq!(state.projects[0].alias.as_deref(), Some("My App"));
    assert_eq!(state.projects[0].setup_hook.as_deref(), Some("pnpm install"));

    // Daemon `ProjectsUpdated` events without git branch metadata must preserve live branch/dirty state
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

    // Clear alias via empty string — must preserve setup_hook
    state.update_project(&pid, Some(String::new()), None, None).unwrap();
    assert_eq!(state.projects[0].alias, None);
    assert_eq!(state.projects[0].setup_hook.as_deref(), Some("pnpm install"));

    // Clear setup_hook via empty string
    state.update_project(&pid, None, None, Some(String::new())).unwrap();
    assert_eq!(state.projects[0].setup_hook, None);
}

#[test]
fn archived_chats_lifecycle_event_sync_and_batch_operations()
{
    let client = Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local));
    let mut state = WorkspaceState::new(client);

    // Create two extra session threads to exercise single & batch archive / restore / delete.
    let t1 = state.create_thread(AgentKind::Codex, ThreadSpace::Session, None, None, false).unwrap();
    let t2 = state.create_thread(AgentKind::Antigravity, ThreadSpace::Session, None, None, false).unwrap();
    let id1 = t1.summary.id.clone();
    let id2 = t2.summary.id.clone();

    // 1. Single archive moves thread out of sidebar and into archived_threads.
    state.update_thread_meta(&id1, None, None, Some(true)).unwrap();
    assert!(!state.threads.iter().any(|t| t.id == id1));
    assert!(state.archived_threads.iter().any(|t| t.id == id1));

    // 2. Receiving a daemon `ThreadUpdated` event with `archived: true` must NOT re-insert it into sidebar.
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

    // 3. Opening Settings → ArchivedChats refreshes archived list from Host.
    state.archived_threads.clear();
    state.open_settings(Some(SettingsSection::ArchivedChats));
    assert!(state.archived_threads.iter().any(|t| t.id == id1));

    // 4. Restoring moves thread back to active sidebar and out of archived_threads.
    state.unarchive_thread(&id1).unwrap();
    assert!(state.threads.iter().any(|t| t.id == id1));
    assert!(!state.archived_threads.iter().any(|t| t.id == id1));

    // 5. Batch archive, batch restore, and batch permanent delete.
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
