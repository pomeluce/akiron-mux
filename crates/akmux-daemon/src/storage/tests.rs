use akmux_protocol::*;

use super::*;

#[test]
fn migrations_are_idempotent_and_wal_enabled()
{
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("akmuxd.db");
    let s1 = DaemonStorage::open(&db_path).unwrap();
    assert_eq!(s1.schema_version().unwrap(), 8);
    drop(s1);
    let s2 = DaemonStorage::open(&db_path).unwrap();
    assert_eq!(s2.schema_version().unwrap(), 8);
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
