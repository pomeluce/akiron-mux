use std::fs;

use akmux_protocol::*;
use rusqlite::Connection;

use super::super::*;
use crate::storage::DaemonStorage;

#[test]
fn agy_bundle_resets_context_usage_on_compaction_and_user_rename_survives_rescan()
{
    let dir = tempfile::tempdir().unwrap();
    let agy_home = dir.path().join("agy");
    let log = agy_home.join("brain/conv-u1/.system_generated/logs/transcript.jsonl");
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    fs::write(
        &log,
        concat!(
            "{\"step_index\":1,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"content\":\"<USER_REQUEST>\\nInitial\\n</USER_REQUEST>\"}\n",
            "{\"step_index\":2,\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"input_tokens\":5000,\"cache_read_tokens\":340000,\"output_tokens\":1000,\"content\":\"Large reply\"}\n",
            "{\"step_index\":3,\"source\":\"SYSTEM\",\"type\":\"CHECKPOINT\",\"input_tokens\":4781,\"cache_read_tokens\":345643,\"output_tokens\":5486,\"content\":\"# Resuming from a compaction\\nShort summary\"}\n",
            "{\"step_index\":4,\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"input_tokens\":36694,\"cache_read_tokens\":0,\"output_tokens\":1056,\"content\":\"Fresh post-compact reply\"}\n",
        ),
    )
    .unwrap();

    let bundle = parse_agy_transcript_bundle(&log).expect("bundle parsed");
    let usage = bundle.context_usage.expect("post-compact usage");
    assert_eq!(usage.used_tokens, 36_694, "must reflect post-compaction tokens, not pre-compact 345K");
    assert!(!usage.estimated);

    // Also test locked title survives native history rescan (`#5`).
    let conn = Connection::open(agy_home.join("conversation_summaries.db")).unwrap();
    conn.execute_batch(
        "CREATE TABLE conversation_summaries (
            conversation_id TEXT PRIMARY KEY,
            title TEXT,
            preview TEXT,
            step_count INTEGER DEFAULT 0,
            last_modified_time TEXT,
            workspace_uris TEXT,
            parent_conversation_id TEXT,
            non_top_level INTEGER,
            spawner_conversation_id TEXT,
            nesting_depth INTEGER
        );
        CREATE TABLE conversation_parents (conversation_id TEXT PRIMARY KEY, parent_id TEXT);
        INSERT INTO conversation_summaries VALUES ('conv-u1', 'Original Disk Title', '', 4, '2026-12-28T00:00:00Z', '[]', '', 0, '', 0);",
    )
    .unwrap();
    drop(conn);

    let storage = DaemonStorage::open_in_memory().unwrap();
    let scanner = NativeHistoryScanner::new(
        "local",
        dir.path().join("sessions").to_string_lossy().into_owned(),
        NativeHistoryRoots {
            codex_home: dir.path().join("codex"),
            agy_home,
            pi_home: dir.path().join("pi"),
        },
    );
    scanner.scan(&storage).unwrap();
    let tid = storage.list_threads(false).unwrap()[0].id.clone();
    storage.update_thread_meta(&tid, Some("My Custom Title".into()), None, None).unwrap();
    assert!(storage.is_thread_title_locked(&tid).unwrap());

    // Simulate app restart native scan — user rename MUST NOT be overwritten!
    scanner.scan(&storage).unwrap();
    let after = storage.list_threads(false).unwrap();
    assert_eq!(after[0].title, "My Custom Title");
}

#[test]
fn agy_scanner_reads_authoritative_pbtxt_title_and_normalizes_space_timestamps()
{
    let dir = tempfile::tempdir().unwrap();
    let agy_home = dir.path().join("agy");
    let log = agy_home.join("brain/conv-ts/.system_generated/logs/transcript.jsonl");
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    fs::create_dir_all(agy_home.join("annotations")).unwrap();
    fs::write(
        &log,
        "{\"step_index\":1,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"content\":\"<USER_REQUEST>\\nHi\\n</USER_REQUEST>\"}\n",
    )
    .unwrap();
    fs::write(agy_home.join("annotations/conv-ts.pbtxt"), "title:\"CLI外部重命名\"  pinned:true").unwrap();

    let conn = Connection::open(agy_home.join("conversation_summaries.db")).unwrap();
    conn.execute_batch(
        "CREATE TABLE conversation_summaries (
            conversation_id TEXT PRIMARY KEY,
            title TEXT,
            preview TEXT,
            step_count INTEGER DEFAULT 0,
            last_modified_time TEXT,
            workspace_uris TEXT,
            parent_conversation_id TEXT,
            non_top_level INTEGER,
            spawner_conversation_id TEXT,
            nesting_depth INTEGER
        );
        CREATE TABLE conversation_parents (conversation_id TEXT PRIMARY KEY, parent_id TEXT);
        INSERT INTO conversation_summaries VALUES ('conv-ts', 'Stale DB Title', '', 2, '2026-12-28 08:35:23.740227948+00:00', '[]', '', 0, '', 0);",
    )
    .unwrap();
    drop(conn);

    let storage = DaemonStorage::open_in_memory().unwrap();
    let scanner = NativeHistoryScanner::new(
        "local",
        dir.path().join("sessions").to_string_lossy().into_owned(),
        NativeHistoryRoots {
            codex_home: dir.path().join("codex"),
            agy_home: agy_home.clone(),
            pi_home: dir.path().join("pi"),
        },
    );
    scanner.scan(&storage).unwrap();
    let threads = storage.list_threads(false).unwrap();
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].title, "CLI外部重命名");
    assert!(threads[0].updated_at.contains('T'), "must normalize space timestamp: {}", threads[0].updated_at);

    // Updating ONLY annotations/<id>.pbtxt (without changing transcript.jsonl) must refresh title on next scan.
    fs::write(agy_home.join("annotations/conv-ts.pbtxt"), "title:\"第二次重命名\"  pinned:true").unwrap();
    scanner.scan(&storage).unwrap();
    let threads2 = storage.list_threads(false).unwrap();
    assert_eq!(threads2[0].title, "第二次重命名");
    assert_eq!(normalize_timestamp_rfc3339("2026-12-28 08:35:23+00:00"), "2026-12-28T08:35:23+00:00");
}

#[test]
fn agy_scanner_skips_and_prunes_orphan_brain_dirs_after_clean()
{
    let dir = tempfile::tempdir().unwrap();
    let agy_home = dir.path().join("agy");
    let brain = agy_home.join("brain");
    fs::create_dir_all(brain.join("live-1/.system_generated/logs")).unwrap();
    fs::create_dir_all(brain.join("orphan-deleted/.system_generated/logs")).unwrap();

    fs::write(
        brain.join("live-1/.system_generated/logs/transcript.jsonl"),
        "{\"step_index\":0,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"content\":\"<USER_REQUEST>\\nActive chat\\n</USER_REQUEST>\"}\n",
    )
    .unwrap();
    fs::write(
        brain.join("orphan-deleted/.system_generated/logs/transcript.jsonl"),
        "{\"step_index\":0,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"content\":\"<USER_REQUEST>\\nDeleted chat residue\\n</USER_REQUEST>\"}\n",
    )
    .unwrap();

    let conn = Connection::open(agy_home.join("conversation_summaries.db")).unwrap();
    conn.execute_batch(
        "CREATE TABLE conversation_summaries (
            conversation_id TEXT PRIMARY KEY,
            title TEXT,
            preview TEXT,
            step_count INTEGER DEFAULT 0,
            last_modified_time TEXT,
            workspace_uris TEXT,
            parent_conversation_id TEXT,
            non_top_level INTEGER,
            spawner_conversation_id TEXT,
            nesting_depth INTEGER
        );
        CREATE TABLE conversation_parents (conversation_id TEXT PRIMARY KEY, parent_id TEXT);
        INSERT INTO conversation_summaries VALUES ('live-1', 'Live Chat', '', 4, '2026-12-29T00:00:00Z', '[\"file:///home/dev/akmux\"]', '', 0, '', 0);",
    )
    .unwrap();
    drop(conn);

    let storage = DaemonStorage::open_in_memory().unwrap();
    storage
        .upsert_native_history_row(&crate::storage::NativeHistoryIndexRow {
            key: NativeSessionKey {
                host_id: "local".into(),
                agent: AgentKind::Antigravity,
                native_session_id: "orphan-deleted".into(),
            },
            source_path: brain.join("orphan-deleted/.system_generated/logs/transcript.jsonl").to_string_lossy().into_owned(),
            mtime_ns: 1,
            size_bytes: 10,
            title: "Deleted chat residue".into(),
            cwd: String::new(),
            preview: String::new(),
            subagent_count: 0,
            updated_at: "2026-12-29T00:00:00Z".into(),
            model: None,
            reasoning_effort: None,
            native_archived: None,
        })
        .unwrap();
    storage
        .upsert_thread(
            &ThreadSummary {
                id: "nat-antigravity-orphan-deleted".into(),
                host_id: "local".into(),
                agent: AgentKind::Antigravity,
                native_session_id: Some("orphan-deleted".into()),
                title: "Deleted chat residue".into(),
                cwd: String::new(),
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
                updated_at: "2026-12-29T00:00:00Z".into(),
            },
            None,
            None,
        )
        .unwrap();

    let scanner = NativeHistoryScanner::new(
        "local",
        dir.path().join("sessions").to_string_lossy().into_owned(),
        NativeHistoryRoots {
            codex_home: dir.path().join("codex"),
            agy_home: agy_home.clone(),
            pi_home: dir.path().join("pi"),
        },
    );
    scanner.scan(&storage).unwrap();

    let threads = storage.list_threads(true).unwrap();
    assert_eq!(threads.len(), 1, "orphan brain residue must not be resurrected and stale row must be pruned: {threads:?}");
    assert_eq!(threads[0].native_session_id.as_deref(), Some("live-1"));

    assert!(delete::remove_agy_orphan_brain_dir("../escape", &agy_home).is_err());
    delete::remove_agy_orphan_brain_dir("orphan-deleted", &agy_home).unwrap();
    assert!(!brain.join("orphan-deleted").exists());
    assert!(brain.join("live-1").exists());
}

#[test]
fn codex_sqlite_scanner_syncs_native_archived_without_pruning_or_reverting_local_archive()
{
    let dir = tempfile::tempdir().unwrap();
    let codex_home = dir.path().join(".codex");
    fs::create_dir_all(&codex_home).unwrap();
    let db_path = codex_home.join("state_5.sqlite");
    let conn = Connection::open(&db_path).unwrap();
    conn.execute_batch(
        "CREATE TABLE threads (
            id TEXT PRIMARY KEY,
            rollout_path TEXT NOT NULL,
            source TEXT NOT NULL,
            cwd TEXT NOT NULL,
            title TEXT NOT NULL,
            first_user_message TEXT NOT NULL DEFAULT '',
            has_user_event INTEGER NOT NULL DEFAULT 0,
            archived INTEGER NOT NULL DEFAULT 0,
            attached_thread_parent_id TEXT,
            updated_at INTEGER NOT NULL,
            preview TEXT NOT NULL DEFAULT '',
            name TEXT
        );
        CREATE TABLE thread_spawn_edges (
            parent_thread_id TEXT NOT NULL,
            child_thread_id TEXT NOT NULL PRIMARY KEY,
            status TEXT NOT NULL
        );
        INSERT INTO threads VALUES ('active-1', '/nonexistent/a1.jsonl', 'cli', '/home/dev/akmux', 'Active Chat', 'Active Chat', 1, 0, NULL, 1766700000, '', NULL);
        INSERT INTO threads VALUES ('arch-1', '/nonexistent/arch1.jsonl', 'cli', '/home/dev/akmux', 'Archived In Codex', 'Archived In Codex', 1, 1, NULL, 1766700010, '', NULL);",
    )
    .unwrap();
    drop(conn);

    let storage = DaemonStorage::open_in_memory().unwrap();
    let scanner = NativeHistoryScanner::new(
        "local",
        dir.path().join("sessions").to_string_lossy().into_owned(),
        NativeHistoryRoots {
            codex_home: codex_home.clone(),
            agy_home: dir.path().join("agy"),
            pi_home: dir.path().join("pi"),
        },
    );

    scanner.scan(&storage).unwrap();
    let visible = storage.list_threads(false).unwrap();
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].native_session_id.as_deref(), Some("active-1"));

    let all = storage.list_threads(true).unwrap();
    assert_eq!(all.len(), 2, "natively archived Codex thread must be retained and not pruned");
    let arch_thr = all.iter().find(|t| t.native_session_id.as_deref() == Some("arch-1")).unwrap();
    assert!(arch_thr.archived);

    storage.update_thread_meta(&visible[0].id, None, None, Some(true)).unwrap();
    scanner.scan(&storage).unwrap();
    assert!(storage.list_threads(false).unwrap().is_empty());

    let conn = Connection::open(&db_path).unwrap();
    conn.execute("UPDATE threads SET archived = 0, updated_at = 1766700099 WHERE id = 'arch-1'", []).unwrap();
    drop(conn);
    scanner.scan(&storage).unwrap();
    let visible_after = storage.list_threads(false).unwrap();
    assert_eq!(visible_after.len(), 1);
    assert_eq!(visible_after[0].native_session_id.as_deref(), Some("arch-1"));
}
