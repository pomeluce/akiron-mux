use std::collections::BTreeSet;
use std::fs;

use akmux_protocol::*;
use rusqlite::Connection;

use super::*;
use crate::storage::DaemonStorage;

#[test]
fn sanitizes_antigravity_and_codex_protocol_wrapper_tags()
{
    let agy_raw = "<USER_REQUEST>\n帮我优化代码结构\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nThe current local time is: 2026-12-26\n</ADDITIONAL_METADATA>\n<USER_SELECTED_FILES>foo</USER_SELECTED_FILES>";
    assert_eq!(sanitize_user_message(agy_raw).as_deref(), Some("帮我优化代码结构"));

    let codex_injected = "# AGENTS.md instructions\n\n<INSTRUCTIONS>\nRead docs first\n</INSTRUCTIONS>";
    assert_eq!(sanitize_user_message(codex_injected), None);
    assert_eq!(sanitize_user_message("<environment_context><cwd>/tmp</cwd></environment_context>"), None);
    assert_eq!(sanitize_user_message("Plain user prompt"), Some("Plain user prompt".into()));
}

#[test]
fn agy_scanner_never_resurrects_non_top_level_subagents_or_zero_step_ghost_rows()
{
    let dir = tempfile::tempdir().unwrap();
    let agy_home = dir.path().join("agy");
    let brain = agy_home.join("brain");
    fs::create_dir_all(brain.join("top-1/.system_generated/logs")).unwrap();
    fs::create_dir_all(brain.join("sub-1/.system_generated/logs")).unwrap();
    fs::create_dir_all(brain.join("preview-only/.system_generated/logs")).unwrap();

    fs::write(
        brain.join("top-1/.system_generated/logs/transcript.jsonl"),
        "{\"step_index\":0,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"content\":\"<USER_REQUEST>\\nHello Top\\n</USER_REQUEST>\\n<ADDITIONAL_METADATA>now</ADDITIONAL_METADATA>\"}\n",
    )
    .unwrap();
    fs::write(
        brain.join("sub-1/.system_generated/logs/transcript.jsonl"),
        "{\"step_index\":0,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"content\":\"Subagent task\"}\n",
    )
    .unwrap();
    fs::write(
        brain.join("preview-only/.system_generated/logs/transcript.jsonl"),
        "{\"step_index\":0,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"content\":\"在后台运行检查\"}\n",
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
        INSERT INTO conversation_summaries VALUES ('top-1', 'Top Chat', '', 12, '2026-12-26T00:00:00Z', '[\"file:///home/dev/nixos\"]', '', 0, '', 0);
        INSERT INTO conversation_summaries VALUES ('sub-1', '', '', 5, '2026-12-26T00:00:00Z', '[\"file:///home/dev/nixos\"]', 'top-1', 1, 'top-1', 1);
        INSERT INTO conversation_summaries VALUES ('ghost-nixos', '', '', 0, '2026-12-26T00:00:00Z', '[\"file:///home/dev/nixos\"]', '', 0, '', 0);
        INSERT INTO conversation_summaries VALUES ('preview-only', '', '在后台运行检查', 8, '2026-12-26T00:00:00Z', '[\"file:///home/dev/downloads\"]', '', 0, '', 0);",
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
    let threads = storage.list_threads(false).unwrap();
    assert_eq!(threads.len(), 2, "must exclude sub-1 and zero-step ghost-nixos: {threads:?}");
    let ids: Vec<&str> = threads.iter().filter_map(|t| t.native_session_id.as_deref()).collect();
    assert!(ids.contains(&"top-1"));
    assert!(ids.contains(&"preview-only"));
    let preview_row = threads.iter().find(|t| t.native_session_id.as_deref() == Some("preview-only")).unwrap();
    assert_eq!(preview_row.title, "在后台运行检查");

    // Verify input tag sanitization when loading native turns.
    let turns = scanner.load_native_turns(AgentKind::Antigravity, &brain.join("top-1/.system_generated/logs/transcript.jsonl"));
    assert_eq!(turns.len(), 1);
    assert!(matches!(&turns[0].items[0], CanonicalTimelineItem::UserMessage { text, .. } if text == "Hello Top"));
}

#[test]
fn codex_sqlite_scanner_imports_real_threads_with_zero_has_user_event_and_excludes_subagents_and_empty_rows()
{
    let dir = tempfile::tempdir().unwrap();
    let codex_home = dir.path().join(".codex");
    fs::create_dir_all(&codex_home).unwrap();
    let conn = Connection::open(codex_home.join("state_5.sqlite")).unwrap();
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
        INSERT INTO threads VALUES ('cli-1', '/nonexistent/cli-1.jsonl', 'cli', '/home/dev/akmux', 'Fix GPUI theme', 'Fix GPUI theme', 0, 0, NULL, 1766700000, '', NULL);
        INSERT INTO threads VALUES ('vsc-1', '/nonexistent/vsc-1.jsonl', 'vscode', '/home/dev/nixos', 'Audit flake', 'Audit flake', 0, 0, NULL, 1766700010, '', NULL);
        INSERT INTO threads VALUES ('empty-vsc', '/nonexistent/empty.jsonl', 'vscode', '/home/dev/nixos', '', '', 0, 0, NULL, 1766700020, '', NULL);
        INSERT INTO threads VALUES ('sub-edge', '/nonexistent/sub.jsonl', 'cli', '/home/dev/akmux', 'Child prompt', 'Child prompt', 0, 0, NULL, 1766700030, '', NULL);
        INSERT INTO threads VALUES ('sub-json', '/nonexistent/sub2.jsonl', '{\"subagent\":{\"thread_spawn\":{\"parent_thread_id\":\"cli-1\"}}}', '/home/dev/akmux', 'Sub2', 'Sub2', 0, 0, NULL, 1766700040, '', NULL);
        INSERT INTO thread_spawn_edges VALUES ('cli-1', 'sub-edge', 'completed');",
    )
    .unwrap();
    drop(conn);

    let storage = DaemonStorage::open_in_memory().unwrap();
    let scanner = NativeHistoryScanner::new(
        "local",
        dir.path().join("sessions").to_string_lossy().into_owned(),
        NativeHistoryRoots {
            codex_home,
            agy_home: dir.path().join("agy"),
            pi_home: dir.path().join("pi"),
        },
    );
    scanner.scan(&storage).unwrap();
    let threads = storage.list_threads(false).unwrap();
    assert_eq!(threads.len(), 2, "must import cli-1 & vsc-1 even with has_user_event=0: {threads:?}");
    let ids: Vec<&str> = threads.iter().filter_map(|t| t.native_session_id.as_deref()).collect();
    assert!(ids.contains(&"cli-1"));
    assert!(ids.contains(&"vsc-1"));
}

#[test]
fn scans_codex_and_pi_respecting_enabled_agents_and_child_folding()
{
    let dir = tempfile::tempdir().unwrap();
    let codex_home = dir.path().join(".codex");
    let sessions = codex_home.join("sessions/2026/12/25");
    let agy_home = dir.path().join(".gemini/antigravity-cli");
    let pi_home = dir.path().join(".pi/agent");
    let pi_sess = pi_home.join("sessions/--tmp-proj--");
    let general_root = dir.path().join("sessions");
    let project_root = dir.path().join("my-repo");
    fs::create_dir_all(&sessions).unwrap();
    fs::create_dir_all(&pi_sess).unwrap();
    fs::create_dir_all(&general_root).unwrap();
    fs::create_dir_all(&project_root).unwrap();

    fs::write(
        codex_home.join("session_index.jsonl"),
        "{\"id\":\"parent-1\",\"thread_name\":\"Old Title\",\"updated_at\":\"2026-12-25T10:00:00Z\"}\n\
         {\"id\":\"parent-1\",\"thread_name\":\"Refactor Daemon\",\"updated_at\":\"2026-12-25T11:00:00Z\"}\n",
    )
    .unwrap();

    let big_pad = "x".repeat(5000);
    let cwd_json = serde_json::to_string(&project_root.to_string_lossy()).unwrap();
    let parent_file = sessions.join("rollout-parent-1.jsonl");
    fs::write(
        &parent_file,
        format!(
            "{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"parent-1\",\"source\":\"cli\",\"cwd\":{cwd_json},\"base_instructions\":\"{big_pad}\"}}}}\n\
             {{\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"text\":\"# AGENTS.md instructions\\n<INSTRUCTIONS>ignore me</INSTRUCTIONS>\"}}]}}}}\n\
             {{\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"text\":\"Hello\"}}]}}}}\n\
             {{\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{{\"text\":\"Hi there!\"}}]}}}}\n"
        ),
    )
    .unwrap();

    fs::write(
        sessions.join("rollout-child-1.jsonl"),
        format!(
            "{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"child-1\",\"source\":{{\"subagent\":{{\"thread_spawn\":{{\"parent_thread_id\":\"parent-1\"}}}}}},\"cwd\":{cwd_json}}}}}\n"
        ),
    )
    .unwrap();

    let pi_file = pi_sess.join("2026-12-25_pi-1.jsonl");
    fs::write(
        &pi_file,
        format!(
            "{{\"type\":\"session\",\"version\":3,\"id\":\"pi-1\",\"timestamp\":\"2026-12-25T12:00:00Z\",\"cwd\":{cwd_json}}}\n\
             {{\"type\":\"message\",\"id\":\"m1\",\"parentId\":null,\"timestamp\":\"2026-12-25T12:00:01Z\",\"message\":{{\"role\":\"user\",\"content\":\"Build Pi UI\"}}}}\n\
             {{\"type\":\"message\",\"id\":\"m2\",\"parentId\":\"m1\",\"timestamp\":\"2026-12-25T12:00:02Z\",\"message\":{{\"role\":\"assistant\",\"content\":[{{\"type\":\"thinking\",\"thinking\":\"Plan\"}},{{\"type\":\"text\",\"text\":\"Sure!\"}}]}}}}\n\
             {{\"type\":\"session_info\",\"id\":\"s1\",\"parentId\":\"m2\",\"timestamp\":\"2026-12-25T12:00:03Z\",\"name\":\"Pi Feature\"}}\n"
        ),
    )
    .unwrap();

    let storage = DaemonStorage::open_in_memory().unwrap();
    let proj = storage.register_project(&project_root.to_string_lossy(), None, &general_root.to_string_lossy()).unwrap();
    let scanner = NativeHistoryScanner::new("local", general_root.to_string_lossy().into_owned(), NativeHistoryRoots { codex_home, agy_home, pi_home });

    let only_pi: BTreeSet<AgentKind> = [AgentKind::Pi].into_iter().collect();
    scanner.scan_for_agents(&storage, &only_pi).unwrap();
    let pi_only = storage.list_threads(false).unwrap();
    assert_eq!(pi_only.len(), 1);
    assert_eq!(pi_only[0].agent, AgentKind::Pi);
    assert_eq!(pi_only[0].title, "Pi Feature");
    assert_eq!(pi_only[0].project_id.as_deref(), Some(proj.id.as_str()));

    let both: BTreeSet<AgentKind> = [AgentKind::Codex, AgentKind::Pi].into_iter().collect();
    scanner.scan_for_agents(&storage, &both).unwrap();
    assert_eq!(storage.list_threads(false).unwrap().len(), 2);

    let codex_turns = scanner.load_native_turns(AgentKind::Codex, &parent_file);
    assert_eq!(codex_turns.len(), 1);
    assert!(matches!(&codex_turns[0].items[0], CanonicalTimelineItem::UserMessage { text, .. } if text == "Hello"));

    let pi_turns = scanner.load_native_turns(AgentKind::Pi, &pi_file);
    assert_eq!(pi_turns.len(), 1);
    assert_eq!(pi_turns[0].items.len(), 3);

    // Real native deletion for Pi removes the confined `.jsonl` file and rejects bad IDs/paths.
    let roots = scanner.roots();
    assert!(delete_native_session(AgentKind::Codex, "--force", None, roots).is_err());
    assert!(delete_native_session(AgentKind::Pi, "../escape", None, roots).is_err());
    delete_native_session(AgentKind::Pi, "pi-1", Some(&pi_file.to_string_lossy()), roots).unwrap();
    assert!(!pi_file.exists());
}

#[test]
fn parses_compaction_markers_without_duplicates_across_all_three_agents()
{
    let dir = tempfile::tempdir().unwrap();
    let agy_home = dir.path().join("agy");
    let agy_log = agy_home.join("brain/conv-compact/.system_generated/logs/transcript.jsonl");
    fs::create_dir_all(agy_log.parent().unwrap()).unwrap();
    fs::write(
        &agy_log,
        concat!(
            "{\"step_index\":1,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"content\":\"<USER_REQUEST>\\nFirst prompt\\n</USER_REQUEST>\"}\n",
            "{\"step_index\":2,\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"content\":\"First reply\"}\n",
            "{\"step_index\":3,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"content\":\"<USER_REQUEST>\\n/compact\\n</USER_REQUEST>\"}\n",
            "{\"step_index\":4,\"source\":\"SYSTEM\",\"type\":\"CHECKPOINT\",\"content\":\"# Resuming from a compaction\\nSummary\"}\n",
            "{\"step_index\":5,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"content\":\"<USER_REQUEST>\\nNext prompt\\n</USER_REQUEST>\"}\n",
            "{\"step_index\":6,\"source\":\"SYSTEM\",\"type\":\"CHECKPOINT\",\"content\":\"# Resuming from a compaction\\nAuto compact\"}\n",
        ),
    )
    .unwrap();

    let agy_turns = parse_agy_transcript_turns(&agy_log).unwrap();
    let compact_count = agy_turns
        .iter()
        .flat_map(|t| &t.items)
        .filter(|it| {
            matches!(
                it,
                CanonicalTimelineItem::ContextCompaction {
                    status: ToolCallStatus::Completed,
                    ..
                }
            )
        })
        .count();
    assert_eq!(compact_count, 2, "manual /compact+CHECKPOINT deduplicates to 1, plus 1 standalone auto CHECKPOINT");

    let codex_file = dir.path().join("codex.jsonl");
    fs::write(
        &codex_file,
        concat!(
            "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"text\":\"Hello\"}]}}\n",
            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"context_compacted\"}}\n",
            "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"text\":\"After compact\"}]}}\n",
        ),
    )
    .unwrap();
    let codex_turns = parse_codex_rollout_turns(&codex_file).unwrap();
    assert!(codex_turns.iter().flat_map(|t| &t.items).any(|it| matches!(
        it,
        CanonicalTimelineItem::ContextCompaction {
            status: ToolCallStatus::Completed,
            ..
        }
    )));

    let pi_file = dir.path().join("pi.jsonl");
    fs::write(
        &pi_file,
        concat!(
            "{\"type\":\"session\",\"version\":3,\"id\":\"pi-c\",\"timestamp\":\"2026-12-28T00:00:00Z\",\"cwd\":\"/tmp\"}\n",
            "{\"type\":\"message\",\"id\":\"m1\",\"parentId\":null,\"timestamp\":\"2026-12-28T00:00:01Z\",\"message\":{\"role\":\"user\",\"content\":\"Start\"}}\n",
            "{\"type\":\"compaction\",\"id\":\"c1\",\"parentId\":\"m1\",\"timestamp\":\"2026-12-28T00:00:02Z\",\"tokensBefore\":98000,\"summary\":\"Compacted\"}\n",
        ),
    )
    .unwrap();
    let pi_turns = parse_pi_session_turns(&pi_file).unwrap();
    assert!(pi_turns.iter().flat_map(|t| &t.items).any(|it| matches!(
        it,
        CanonicalTimelineItem::ContextCompaction {
            status: ToolCallStatus::Completed,
            tokens_before: Some(98_000),
            ..
        }
    )));

    let scanner = NativeHistoryScanner::new(
        "local",
        dir.path().join("sessions").to_string_lossy().into_owned(),
        NativeHistoryRoots {
            codex_home: dir.path().join("codex"),
            agy_home,
            pi_home: dir.path().join("pi"),
        },
    );
    assert_eq!(scanner.resolve_native_source_path(AgentKind::Antigravity, "conv-compact"), Some(agy_log));
}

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
    // Simulate a previously resurrected orphan entry already present in akmuxd.db.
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

    // Direct orphan brain cleanup removes confined directory and rejects traversal.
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

    // Software-only archive on `active-1` (when native state_5.sqlite remains archived=0) must NOT revert on rescan.
    storage.update_thread_meta(&visible[0].id, None, None, Some(true)).unwrap();
    scanner.scan(&storage).unwrap();
    assert!(storage.list_threads(false).unwrap().is_empty());

    // External native unarchive (`arch-1`: archived 1 -> 0) MUST propagate to AkironMux.
    let conn = Connection::open(&db_path).unwrap();
    conn.execute("UPDATE threads SET archived = 0, updated_at = 1766700099 WHERE id = 'arch-1'", []).unwrap();
    drop(conn);
    scanner.scan(&storage).unwrap();
    let visible_after = storage.list_threads(false).unwrap();
    assert_eq!(visible_after.len(), 1);
    assert_eq!(visible_after[0].native_session_id.as_deref(), Some("arch-1"));
}
