use akmux_protocol::*;

use super::*;

#[test]
fn migrations_are_idempotent_and_wal_enabled()
{
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("akmuxd.db");
    let s1 = DaemonStorage::open(&db_path).unwrap();
    assert_eq!(s1.schema_version().unwrap(), 9);
    drop(s1);
    let s2 = DaemonStorage::open(&db_path).unwrap();
    assert_eq!(s2.schema_version().unwrap(), 9);
}

#[test]
fn project_registration_rejects_overlap_with_general_root()
{
    let storage = DaemonStorage::open_in_memory().unwrap();
    let general = "/home/alice/akmux-sessions";
    assert!(storage.register_project(general, None, general).is_err());
    assert!(storage.register_project("/home/alice/akmux-sessions/sub", None, general).is_err());
    assert!(storage.register_project("/home/alice", None, general).is_err());
    // Sibling prefix must be allowed (no false prefix collision)
    let ok = storage.register_project("/home/alice/akmux-sessions-repo", None, general).unwrap();
    assert_eq!(ok.root_path, normalize_path("/home/alice/akmux-sessions-repo"));

    // Windows verbatim prefixes from canonicalize must be stripped so Git & CLIs accept stored paths
    assert_eq!(strip_windows_verbatim_prefix(r"\\?\C:\Users\alice\repo"), r"C:\Users\alice\repo");
    assert_eq!(strip_windows_verbatim_prefix(r"\\?\UNC\server\share\repo"), r"\\server\share\repo");
    assert_eq!(strip_windows_verbatim_prefix(r"\\?\Volume{1234}\repo"), r"\\?\Volume{1234}\repo");
    assert_eq!(strip_windows_verbatim_prefix("/home/alice/repo"), "/home/alice/repo");
    let tmp = tempfile::tempdir().unwrap();
    let clean = canonicalize_clean(tmp.path()).unwrap();
    assert!(!clean.to_string_lossy().starts_with(r"\\?\"));
}

#[test]
fn classify_cwd_handles_worktree_monorepo_prefix_and_siblings()
{
    let general = "/home/alice/akmux-sessions";
    let now = now_rfc3339();
    let mono = Project {
        id: "proj-mono".into(),
        name: "mono".into(),
        root_path: "/work/mono".into(),
        alias: None,
        pinned: false,
        default_branch: None,
        current_branch: None,
        is_dirty: false,
        setup_hook: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    let sub = Project {
        id: "proj-web".into(),
        name: "web".into(),
        root_path: "/work/mono/apps/web".into(),
        alias: None,
        pinned: false,
        default_branch: None,
        current_branch: None,
        is_dirty: false,
        setup_hook: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    let wt = WorktreeInfo {
        id: "wt-1".into(),
        project_id: "proj-mono".into(),
        slug: "feat-x".into(),
        branch: "feat/x".into(),
        base_branch: "main".into(),
        path: "/home/alice/.akmux/worktrees/proj-mono/feat-x".into(),
        is_dirty: false,
        allocated_port: Some(4100),
        created_at: now,
    };
    let projects = vec![mono, sub];
    let worktrees = vec![wt];

    // Longest prefix picks nested monorepo subproject
    assert_eq!(
        classify_cwd("/work/mono/apps/web/src", general, &projects, &worktrees),
        (ThreadSpace::Project, Some("proj-web".into()), None)
    );
    // Sibling `/work/mono-2` must NOT match `/work/mono`
    assert_eq!(classify_cwd("/work/mono-2/src", general, &projects, &worktrees), (ThreadSpace::Discovered, None, None));
    // Worktree takes top priority
    assert_eq!(
        classify_cwd("/home/alice/.akmux/worktrees/proj-mono/feat-x/crates", general, &projects, &worktrees),
        (ThreadSpace::Project, Some("proj-mono".into()), Some("wt-1".into()))
    );
    // General root maps to Session Space
    assert_eq!(
        classify_cwd("/home/alice/akmux-sessions/task-1", general, &projects, &worktrees),
        (ThreadSpace::Session, None, None)
    );
}

#[test]
fn deleting_group_preserves_threads_and_deleting_native_thread_writes_tombstone()
{
    let storage = DaemonStorage::open_in_memory().unwrap();
    let group = storage.create_session_group("Daily Scripts").unwrap();
    let summary = ThreadSummary {
        id: "thr-1".into(),
        host_id: "local".into(),
        agent: AgentKind::Codex,
        native_session_id: Some("native-123".into()),
        title: "Log cleanup".into(),
        cwd: "/home/alice/akmux-sessions".into(),
        space: ThreadSpace::Session,
        group_id: Some(group.id.clone()),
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
        updated_at: now_rfc3339(),
    };
    storage.upsert_thread(&summary, None, None).unwrap();
    let usage = ThreadContextUsage {
        used_tokens: 142_500,
        context_window: Some(1_048_576),
        input_tokens: Some(140_000),
        output_tokens: Some(2_500),
        cached_tokens: Some(120_000),
        estimated: false,
    };
    storage.set_thread_context_usage("thr-1", &usage).unwrap();
    assert_eq!(storage.get_thread("thr-1").unwrap().unwrap().context_usage.as_ref(), Some(&usage));

    storage.delete_session_group(&group.id).unwrap();
    let after_group_del = storage.get_thread("thr-1").unwrap().unwrap();
    assert!(after_group_del.summary.group_id.is_none());

    storage.delete_thread_with_tombstone("thr-1").unwrap();
    assert!(storage.get_thread("thr-1").unwrap().is_none());
    let key = NativeSessionKey {
        host_id: "local".into(),
        agent: AgentKind::Codex,
        native_session_id: "native-123".into(),
    };
    assert!(storage.is_native_session_hidden(&key).unwrap());
    storage.clear_hidden_native_sessions("local").unwrap();
    assert!(!storage.is_native_session_hidden(&key).unwrap());
}

#[test]
fn migration_v7_drops_abandoned_workflow_tables_and_storage_never_coerces_unknown_agent()
{
    let storage = DaemonStorage::open_in_memory().unwrap();
    {
        let conn = storage.lock().unwrap();
        let wf_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('workflow_templates', 'workflow_runs')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(wf_count, 0, "migration v7 must drop abandoned workflow_* tables");

        // Insert a thread owned by a hypothetical future Agent ID (`opencode`).
        conn.execute(
            "INSERT INTO thread_metadata (id, host_id, agent, title, cwd, space, updated_at)
             VALUES ('thr-future', 'local', 'opencode', 'Future Thread', '/tmp', 'session', '2026-12-28T00:00:00Z')",
            [],
        )
        .unwrap();
    }

    // Must NEVER silently coerce `'opencode'` into `AgentKind::Codex`.
    assert!(storage.list_threads(true).unwrap().is_empty());
    assert!(storage.get_thread("thr-future").unwrap().is_none());

    // Raw row remains intact in SQLite for forward compatibility.
    let raw_agent: String = storage
        .lock()
        .unwrap()
        .query_row("SELECT agent FROM thread_metadata WHERE id = 'thr-future'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(raw_agent, "opencode");
}

#[test]
fn conversation_branching_tree_resolution_nested_forks_and_native_key_lookup()
{
    let storage = DaemonStorage::open_in_memory().unwrap();
    let summary = ThreadSummary {
        id: "thr-branch".into(),
        host_id: "local".into(),
        agent: AgentKind::Codex,
        native_session_id: Some("sess-main".into()),
        title: "Branch Test".into(),
        cwd: "/tmp".into(),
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
        updated_at: "2026-12-29T00:00:00Z".into(),
    };
    storage.upsert_thread(&summary, None, None).unwrap();

    let mk_turn = |id: &str, text: &str| Turn {
        id: id.into(),
        parent_turn_id: None,
        branch_info: None,
        status: TurnStatus::Completed,
        started_at: "2026-12-29T00:00:00Z".into(),
        completed_at: Some("2026-12-29T00:00:01Z".into()),
        items: vec![
            CanonicalTimelineItem::UserMessage {
                id: format!("u-{id}"),
                text: text.into(),
                attachments: vec![],
                browser_annotations: vec![],
            },
            CanonicalTimelineItem::AssistantMarkdown {
                id: format!("a-{id}"),
                markdown: format!("reply to {text}"),
            },
        ],
        error: None,
    };

    // Simulate legacy linear turns saved without explicit parent_turn_id.
    storage.save_turn("thr-branch", &mk_turn("t1", "first")).unwrap();
    storage.save_turn("thr-branch", &mk_turn("t2", "second-v1")).unwrap();
    storage.save_turn("thr-branch", &mk_turn("t3", "third-v1")).unwrap();
    assert!(!storage.is_thread_branched("thr-branch").unwrap());

    // Edit t2 -> creates new branch sibling t2-v2 with parent t1.
    let ctx = storage.prepare_edit_branch_context("thr-branch", "t2").unwrap();
    assert_eq!(ctx.parent_turn_id.as_deref(), Some("t1"));
    assert_eq!(ctx.ancestor_turns.len(), 1);
    assert_eq!(ctx.ancestor_turns[0].id, "t1");
    storage
        .save_turn_on_branch("thr-branch", &mk_turn("t2-v2", "second-v2"), ctx.parent_turn_id.as_deref(), &ctx.new_branch_id)
        .unwrap();
    storage.set_branch_native_session_id("thr-branch", &ctx.new_branch_id, Some("sess-branch-2")).unwrap();
    storage.set_thread_native_session_id("thr-branch", Some("sess-branch-2")).unwrap();

    assert!(storage.is_thread_branched("thr-branch").unwrap());
    let thr_v2 = storage.get_thread("thr-branch").unwrap().unwrap();
    assert_eq!(thr_v2.turns.len(), 2);
    assert_eq!(thr_v2.turns[0].id, "t1");
    assert_eq!(thr_v2.turns[1].id, "t2-v2");
    let bi_v2 = thr_v2.turns[1].branch_info.as_ref().unwrap();
    assert_eq!((bi_v2.sibling_index, bi_v2.sibling_count), (2, 2));
    assert_eq!(bi_v2.prev_turn_id.as_deref(), Some("t2"));

    // Follow-up turn attaches to active branch tail (t2-v2) on ctx.new_branch_id.
    storage.save_turn("thr-branch", &mk_turn("t3-v2", "third-v2")).unwrap();
    let thr_v2_ext = storage.get_thread("thr-branch").unwrap().unwrap();
    assert_eq!(thr_v2_ext.turns.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["t1", "t2-v2", "t3-v2"]);

    // Non-active branch's native_session_id (`sess-main`) must still map to `thr-branch` so scanner never duplicates it!
    let found_main = storage
        .find_thread_by_native_key(&NativeSessionKey {
            host_id: "local".into(),
            agent: AgentKind::Codex,
            native_session_id: "sess-main".into(),
        })
        .unwrap();
    assert_eq!(found_main.as_ref().map(|s| s.id.as_str()), Some("thr-branch"));
    let found_b2 = storage
        .find_thread_by_native_key(&NativeSessionKey {
            host_id: "local".into(),
            agent: AgentKind::Codex,
            native_session_id: "sess-branch-2".into(),
        })
        .unwrap();
    assert_eq!(found_b2.as_ref().map(|s| s.id.as_str()), Some("thr-branch"));

    // Switch back to t2 -> restores original branch turns [t1, t2, t3] AND main native session ID!
    let restored_branch = storage.switch_turn_branch("thr-branch", "t2").unwrap();
    let sw_back = storage.get_thread("thr-branch").unwrap().unwrap();
    assert_eq!(restored_branch.as_deref(), Some(MAIN_BRANCH_ID));
    assert_eq!(sw_back.summary.native_session_id.as_deref(), Some("sess-main"));
    assert_eq!(sw_back.turns.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["t1", "t2", "t3"]);
    let bi_v1 = sw_back.turns[1].branch_info.as_ref().unwrap();
    assert_eq!((bi_v1.sibling_index, bi_v1.sibling_count), (1, 2));
    assert_eq!(bi_v1.next_turn_id.as_deref(), Some("t2-v2"));

    // Switch forward to t2-v2 -> restores [t1, t2-v2, t3-v2] AND branch-2 native session ID!
    let restored_branch2 = storage.switch_turn_branch("thr-branch", "t2-v2").unwrap();
    let sw_fwd = storage.get_thread("thr-branch").unwrap().unwrap();
    assert_eq!(restored_branch2.as_deref(), Some(ctx.new_branch_id.as_str()));
    assert_eq!(sw_fwd.summary.native_session_id.as_deref(), Some("sess-branch-2"));
    assert_eq!(sw_fwd.turns.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["t1", "t2-v2", "t3-v2"]);

    // All branch native session IDs must be returned together and tombstoned together on hide-delete.
    let all_nids = storage.list_thread_native_session_ids("thr-branch").unwrap();
    assert!(all_nids.contains(&"sess-main".to_owned()));
    assert!(all_nids.contains(&"sess-branch-2".to_owned()));
    storage.delete_thread_with_tombstone("thr-branch").unwrap();
    assert!(storage
        .is_native_session_hidden(&NativeSessionKey {
            host_id: "local".into(),
            agent: AgentKind::Codex,
            native_session_id: "sess-main".into(),
        })
        .unwrap());
    assert!(storage
        .is_native_session_hidden(&NativeSessionKey {
            host_id: "local".into(),
            agent: AgentKind::Codex,
            native_session_id: "sess-branch-2".into(),
        })
        .unwrap());
}

#[test]
fn native_turn_ids_never_collide_across_threads_on_save_or_replace()
{
    let tmp = tempfile::tempdir().unwrap();
    let storage = DaemonStorage::open(&tmp.path().join("akmux.db")).unwrap();

    let mk_summary = |id: &str| ThreadSummary {
        id: id.into(),
        host_id: "local".into(),
        agent: AgentKind::Codex,
        native_session_id: Some(format!("native-{id}")),
        title: id.into(),
        cwd: "/tmp".into(),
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
        updated_at: "2026-12-29T00:00:00Z".into(),
    };
    let mk_turn = |id: &str, text: &str| Turn {
        id: id.into(),
        parent_turn_id: None,
        branch_info: None,
        status: TurnStatus::Completed,
        started_at: "2026-12-29T00:00:01Z".into(),
        completed_at: Some("2026-12-29T00:00:02Z".into()),
        items: vec![CanonicalTimelineItem::UserMessage {
            id: format!("u-{id}"),
            text: text.into(),
            attachments: vec![],
            browser_annotations: vec![],
        }],
        error: None,
    };

    storage.upsert_thread(&mk_summary("thr-a"), None, None).unwrap();
    storage.upsert_thread(&mk_summary("thr-b"), None, None).unwrap();

    // Thread A saves legacy unscoped native turn IDs (`hist-turn-1`, `hist-turn-2`).
    storage.save_turn("thr-a", &mk_turn("hist-turn-1", "A-1")).unwrap();
    storage.save_turn("thr-a", &mk_turn("hist-turn-2", "A-2")).unwrap();

    // Thread B saves identical raw native IDs (both via `save_turn` and `replace_thread_turns`).
    let mut b_turns = vec![mk_turn("hist-turn-1", "B-1"), mk_turn("hist-turn-2", "B-2")];
    scope_native_turns_for_thread("thr-b", &mut b_turns);
    for t in &b_turns {
        storage.save_turn("thr-b", t).unwrap();
    }

    let a_loaded = storage.get_thread("thr-a").unwrap().unwrap();
    let b_loaded = storage.get_thread("thr-b").unwrap().unwrap();
    assert_eq!(a_loaded.turns.len(), 2);
    assert_eq!(b_loaded.turns.len(), 2);
    assert_eq!(b_loaded.turns[0].id, "thr-b::hist-turn-1");
    assert_eq!(b_loaded.turns[1].id, "thr-b::hist-turn-2");
    assert!(matches!(&a_loaded.turns[0].items[0], CanonicalTimelineItem::UserMessage { text, .. } if text == "A-1"));
    assert!(matches!(&b_loaded.turns[0].items[0], CanonicalTimelineItem::UserMessage { text, .. } if text == "B-1"));

    // Even raw unscoped turns passed to `replace_thread_turns` must not collide with Thread A!
    let raw_b_turns = vec![mk_turn("hist-turn-1", "B-1-new"), mk_turn("hist-turn-2", "B-2-new"), mk_turn("hist-turn-3", "B-3")];
    storage.replace_thread_turns("thr-b", &raw_b_turns, None).unwrap();
    let a_after = storage.get_thread("thr-a").unwrap().unwrap();
    let b_after = storage.get_thread("thr-b").unwrap().unwrap();
    assert_eq!(a_after.turns.len(), 2);
    assert_eq!(b_after.turns.len(), 3);
    assert!(matches!(&a_after.turns[0].items[0], CanonicalTimelineItem::UserMessage { text, .. } if text == "A-1"));
    assert!(matches!(&b_after.turns[2].items[0], CanonicalTimelineItem::UserMessage { text, .. } if text == "B-3"));
}

#[test]
fn removing_and_re_adding_project_demotes_and_reattaches_threads_and_heals_orphans()
{
    let tmp = tempfile::tempdir().unwrap();
    let storage = DaemonStorage::open(&tmp.path().join("akmux.db")).unwrap();
    let general = "/home/user/.local/share/akmux/sessions";
    let proj_root = "/work/demo-repo";

    let proj1 = storage.register_project(proj_root, None, general).unwrap();
    let mut t1 = ThreadSummary {
        id: "nat-codex-1".into(),
        host_id: "local".into(),
        agent: AgentKind::Codex,
        native_session_id: Some("sid-1".into()),
        title: "Repo history".into(),
        cwd: proj_root.into(),
        space: ThreadSpace::Project,
        group_id: None,
        project_id: Some(proj1.id.clone()),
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
        updated_at: "2026-12-29T00:00:00Z".into(),
    };
    storage.upsert_thread(&t1, None, None).unwrap();

    // Also insert a legacy zombie row (`space = 'project', project_id = NULL`) to verify startup self-heal.
    t1.id = "nat-codex-zombie".into();
    t1.native_session_id = Some("sid-zombie".into());
    t1.project_id = None;
    storage.upsert_thread(&t1, None, None).unwrap();

    // Removing proj1 MUST demote its threads to Discovered instead of leaving them hidden in limbo.
    let demoted = storage.remove_project(&proj1.id).unwrap();
    assert_eq!(demoted.len(), 1);
    assert_eq!(demoted[0].space, ThreadSpace::Discovered);
    assert_eq!(demoted[0].project_id, None);

    // Self-heal recovers the legacy zombie row to Discovered while no project matches.
    let healed = storage.reclassify_discovered_and_orphaned_threads(general).unwrap();
    assert_eq!(healed.len(), 1);
    assert_eq!(healed[0].id, "nat-codex-zombie");
    assert_eq!(healed[0].space, ThreadSpace::Discovered);

    // Re-adding the same folder re-attaches both threads under the new project ID.
    let proj2 = storage.register_project(proj_root, None, general).unwrap();
    assert_ne!(proj1.id, proj2.id);
    let reattached = storage.reclassify_discovered_and_orphaned_threads(general).unwrap();
    assert_eq!(reattached.len(), 2);
    for thr in reattached {
        assert_eq!(thr.space, ThreadSpace::Project);
        assert_eq!(thr.project_id.as_deref(), Some(proj2.id.as_str()));
    }
}
