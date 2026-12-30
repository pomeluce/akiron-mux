//! Integration tests verifying live CLI transcript/compaction sync through `GetThread`
//! for both read-only native threads and previously resumed idle threads (`#1`, v3.7).

#[allow(dead_code)]
mod common;

use std::collections::HashMap;
use std::fs;
use std::time::Duration;

use akmux_daemon::engine::DaemonEngine;
use akmux_daemon::history::NativeHistoryRoots;
use akmux_protocol::*;
use common::wait_until;
use rusqlite::Connection;

#[tokio::test]
async fn get_thread_syncs_cli_compact_and_new_messages_for_readonly_and_resumed_threads()
{
    let dir = tempfile::tempdir().unwrap();
    let agy_home = dir.path().join("agy");
    let conv_id = "11111111-2222-3333-4444-555555555555";
    let transcript = agy_home.join(format!("brain/{conv_id}/.system_generated/logs/transcript.jsonl"));
    fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    fs::write(
        &transcript,
        concat!(
            "{\"step_index\":1,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"created_at\":\"2026-12-28T01:00:00Z\",\"content\":\"<USER_REQUEST>\\nInitial prompt\\n</USER_REQUEST>\"}\n",
            "{\"step_index\":2,\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"created_at\":\"2026-12-28T01:00:05Z\",\"content\":\"Initial answer\"}\n",
        ),
    )
    .unwrap();

    let conn = Connection::open(agy_home.join("conversation_summaries.db")).unwrap();
    conn.execute_batch(&format!(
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
        INSERT INTO conversation_summaries VALUES ('{conv_id}', 'CLI Sync Chat', '', 2, '2026-12-28T01:00:05Z', '[\"file:///tmp/repo\"]', '', 0, '', 0);"
    ))
    .unwrap();
    drop(conn);

    let engine = DaemonEngine::with_drivers_for_test(
        "local",
        dir.path().join("sessions"),
        NativeHistoryRoots {
            codex_home: dir.path().join("codex"),
            agy_home,
            pi_home: dir.path().join("pi"),
        },
        None,
        HashMap::new(),
    );

    let RpcResponse::Threads(threads) = engine.handle_rpc(RpcRequest::ScanNativeHistory).await.unwrap() else {
        panic!("expected threads");
    };
    assert_eq!(threads.len(), 1);
    let tid = threads[0].id.clone();

    // 1. Initial GetThread loads 1 turn from disk.
    let RpcResponse::Thread(t1) = engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.unwrap() else {
        panic!("expected thread");
    };
    assert_eq!(t1.turns.len(), 1);

    // 2. Simulate user running `/compact` + follow-up turn in external `agy` CLI.
    tokio::time::sleep(Duration::from_millis(30)).await;
    let mut updated = fs::read_to_string(&transcript).unwrap();
    updated.push_str(
        "{\"step_index\":3,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"created_at\":\"2026-12-28T01:05:00Z\",\"content\":\"<USER_REQUEST>\\n/compact\\n</USER_REQUEST>\"}\n\
         {\"step_index\":4,\"source\":\"SYSTEM\",\"type\":\"CHECKPOINT\",\"created_at\":\"2026-12-28T01:05:01Z\",\"content\":\"# Resuming from a compaction\\nSummary\"}\n\
         {\"step_index\":5,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"created_at\":\"2026-12-28T01:06:00Z\",\"content\":\"<USER_REQUEST>\\nCLI follow-up\\n</USER_REQUEST>\"}\n\
         {\"step_index\":6,\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"created_at\":\"2026-12-28T01:06:02Z\",\"content\":\"CLI reply\"}\n",
    );
    fs::write(&transcript, &updated).unwrap();

    // Read-only native thread reflects `/compact` + new CLI turn immediately on GetThread.
    let RpcResponse::Thread(t2) = engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.unwrap() else {
        panic!("expected thread");
    };
    assert_eq!(t2.turns.len(), 3, "must include initial turn, /compact turn, and CLI follow-up");
    assert!(matches!(
        t2.turns[1].items.first(),
        Some(CanonicalTimelineItem::ContextCompaction {
            status: ToolCallStatus::Completed,
            ..
        })
    ));

    // 3. Simulate a previously resumed non-live thread (`read_only_history = false`, turns stored in SQLite).
    let mut resumed_summary = t2.summary.clone();
    resumed_summary.read_only_history = false;
    engine.storage().upsert_thread(&resumed_summary, None, None).unwrap();
    engine.storage().replace_thread_turns(&tid, &t2.turns, None).unwrap();

    tokio::time::sleep(Duration::from_millis(30)).await;
    updated.push_str(
        "{\"step_index\":7,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"created_at\":\"2026-12-28T01:10:00Z\",\"content\":\"<USER_REQUEST>\\nSecond CLI message\\n</USER_REQUEST>\"}\n\
         {\"step_index\":8,\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"created_at\":\"2026-12-28T01:10:03Z\",\"content\":\"Second CLI reply\"}\n",
    );
    fs::write(&transcript, &updated).unwrap();

    let RpcResponse::Thread(t3) = engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.unwrap() else {
        panic!("expected thread");
    };
    assert_eq!(t3.turns.len(), 4, "previously resumed idle thread must also sync new CLI turns");
    let persisted = engine.storage().get_thread(&tid).unwrap().unwrap();
    assert_eq!(persisted.turns.len(), 4, "synced turns must persist into SQLite");

    // 4. Regression for real startup/watcher race:
    // External Antigravity CLI appends another turn + updates `conversation_summaries.db` with
    // SQLite's space-separated `last_modified_time` (`2026-12-28 08:35:23+00:00`), AND daemon runs
    // `ScanNativeHistory` BEFORE Desktop calls `GetThread` (exactly like startup scan / 4s watcher).
    tokio::time::sleep(Duration::from_millis(30)).await;
    updated.push_str(
        "{\"step_index\":9,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"created_at\":\"2026-12-28T08:35:09Z\",\"content\":\"<USER_REQUEST>\\nLatest CLI turn after startup scan\\n</USER_REQUEST>\"}\n\
         {\"step_index\":10,\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"created_at\":\"2026-12-28T08:35:23Z\",\"content\":\"Latest CLI reply\"}\n",
    );
    fs::write(&transcript, &updated).unwrap();
    let conn = Connection::open(dir.path().join("agy/conversation_summaries.db")).unwrap();
    conn.execute(
        "UPDATE conversation_summaries SET last_modified_time = '2026-12-28 08:35:23.740227948+00:00', step_count = 10 WHERE conversation_id = ?1",
        [conv_id],
    )
    .unwrap();
    drop(conn);

    // Startup scan / watcher updates `native_history_index` fingerprint first!
    let RpcResponse::Threads(after_scan) = engine.handle_rpc(RpcRequest::ScanNativeHistory).await.unwrap() else {
        panic!("expected threads");
    };
    let scanned_summary = after_scan.iter().find(|t| t.id == tid).unwrap();
    assert!(
        scanned_summary.updated_at.contains('T') && scanned_summary.updated_at.as_str() >= "2026-12-28T08:35:23",
        "Antigravity space-separated timestamp must normalize to RFC3339 and advance updated_at, got: {}",
        scanned_summary.updated_at
    );

    // Now Desktop opens the resumed thread via GetThread — must NOT be blocked by `fp == indexed_fp`!
    let RpcResponse::Thread(t4) = engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.unwrap() else {
        panic!("expected thread");
    };
    assert_eq!(
        t4.turns.len(),
        5,
        "GetThread must sync latest CLI turns even after ScanNativeHistory already updated native_history_index"
    );
    let persisted4 = engine.storage().get_thread(&tid).unwrap().unwrap();
    assert_eq!(persisted4.turns.len(), 5);
}

#[tokio::test]
async fn live_compact_turn_emits_running_and_transitions_on_cancel_and_failure()
{
    use std::sync::Arc;
    use tokio::sync::{mpsc, Notify};

    use akmux_daemon::drivers::{AgentDriver, BoxFuture, DriverError, DriverEvent, DriverSession, DriverStartRequest, DriverTurnInput};

    struct CompactTestDriver
    {
        gate: Arc<Notify>,
        fail_msg: Arc<std::sync::Mutex<Option<String>>>,
        cancelled: Arc<std::sync::Mutex<bool>>,
    }
    struct CompactTestSession
    {
        events: mpsc::UnboundedSender<DriverEvent>,
        gate: Arc<Notify>,
        fail_msg: Arc<std::sync::Mutex<Option<String>>>,
        cancelled: Arc<std::sync::Mutex<bool>>,
    }
    impl AgentDriver for CompactTestDriver
    {
        fn agent(&self) -> AgentKind
        {
            AgentKind::Codex
        }
        fn start_session(&self, _req: DriverStartRequest, events: mpsc::UnboundedSender<DriverEvent>) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
        {
            let sess = Arc::new(CompactTestSession {
                events,
                gate: self.gate.clone(),
                fail_msg: self.fail_msg.clone(),
                cancelled: self.cancelled.clone(),
            });
            Box::pin(async move { Ok(sess as Arc<dyn DriverSession>) })
        }
        fn resume_session(&self, _id: String, req: DriverStartRequest, events: mpsc::UnboundedSender<DriverEvent>) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
        {
            self.start_session(req, events)
        }
    }
    impl DriverSession for CompactTestSession
    {
        fn native_session_id(&self) -> Option<String>
        {
            Some("cmp-native-1".into())
        }
        fn send_turn(&self, input: DriverTurnInput) -> BoxFuture<'_, Result<(), DriverError>>
        {
            let events = self.events.clone();
            let gate = self.gate.clone();
            let fail_msg = self.fail_msg.clone();
            let cancelled = self.cancelled.clone();
            Box::pin(async move {
                gate.notified().await;
                if *cancelled.lock().unwrap() {
                    let _ = events.send(DriverEvent::TurnCompleted {
                        turn_id: input.turn_id,
                        status: TurnStatus::Cancelled,
                        error: None,
                    });
                } else if let Some(err) = fail_msg.lock().unwrap().clone() {
                    let _ = events.send(DriverEvent::TurnCompleted {
                        turn_id: input.turn_id,
                        status: TurnStatus::Failed,
                        error: Some(err),
                    });
                } else {
                    let _ = events.send(DriverEvent::TurnCompleted {
                        turn_id: input.turn_id,
                        status: TurnStatus::Completed,
                        error: None,
                    });
                }
                Ok(())
            })
        }
        fn cancel_turn(&self, _turn_id: &str) -> BoxFuture<'_, Result<(), DriverError>>
        {
            *self.cancelled.lock().unwrap() = true;
            self.gate.notify_one();
            Box::pin(async { Ok(()) })
        }
        fn respond_approval(&self, approval_id: &str, _decision: ApprovalDecision) -> BoxFuture<'_, Result<(), DriverError>>
        {
            let id = approval_id.to_owned();
            Box::pin(async move { Err(DriverError::ApprovalConflict(id)) })
        }
        fn close(&self) -> BoxFuture<'_, Result<(), DriverError>>
        {
            Box::pin(async { Ok(()) })
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let gate = Arc::new(Notify::new());
    let fail_msg = Arc::new(std::sync::Mutex::new(None));
    let cancelled = Arc::new(std::sync::Mutex::new(false));
    let mut drivers: HashMap<AgentKind, Arc<dyn AgentDriver>> = HashMap::new();
    drivers.insert(
        AgentKind::Codex,
        Arc::new(CompactTestDriver {
            gate: gate.clone(),
            fail_msg: fail_msg.clone(),
            cancelled: cancelled.clone(),
        }),
    );

    let engine = DaemonEngine::with_drivers_for_test(
        "local",
        dir.path().join("sessions"),
        NativeHistoryRoots {
            codex_home: dir.path().join("codex"),
            agy_home: dir.path().join("agy"),
            pi_home: dir.path().join("pi"),
        },
        None,
        drivers,
    );
    let RpcResponse::Thread(created) = engine
        .handle_rpc(RpcRequest::CreateThread(Box::new(CreateThreadParams {
            agent: AgentKind::Codex,
            title: Some("Compact Test".into()),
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
        .unwrap()
    else {
        panic!("expected thread");
    };
    let tid = created.summary.id;

    // 1. Start `/compact`: immediately persists & exposes Running ContextCompaction (NOT Completed!).
    engine
        .handle_rpc(RpcRequest::SendTurn(Box::new(SendTurnParams {
            thread_id: tid.clone(),
            text: "/compact".into(),
            attachment_ids: vec![],
            browser_annotations: vec![],
            model: None,
            reasoning_effort: None,
            permission_mode: None,
            immediate: false,
        })))
        .await
        .unwrap();
    let RpcResponse::Thread(mid) = engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.unwrap() else {
        panic!("expected thread");
    };
    assert_eq!(mid.turns.len(), 1);
    assert_eq!(mid.turns[0].status, TurnStatus::Running);
    assert!(matches!(
        mid.turns[0].items.first(),
        Some(CanonicalTimelineItem::ContextCompaction {
            status: ToolCallStatus::Running,
            ..
        })
    ));

    // 2. Cancel running `/compact`: transitions item & turn cleanly to Cancelled.
    engine.handle_rpc(RpcRequest::CancelTurn { thread_id: tid.clone() }).await.unwrap();
    let after_cancel = wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.ok()? {
                RpcResponse::Thread(t) if t.turns.first().is_some_and(|turn| turn.status == TurnStatus::Cancelled) => Some(*t),
                _ => None,
            }
        },
        "compact turn cancellation",
    )
    .await;
    assert_eq!(after_cancel.turns[0].status, TurnStatus::Cancelled);
    assert!(matches!(
        after_cancel.turns[0].items.first(),
        Some(CanonicalTimelineItem::ContextCompaction {
            status: ToolCallStatus::Cancelled,
            ..
        })
    ));

    // 3. Retry `/compact` and simulate upstream failure: transitions cleanly to Failed with error.
    *cancelled.lock().unwrap() = false;
    *fail_msg.lock().unwrap() = Some("upstream timeout".into());
    engine
        .handle_rpc(RpcRequest::SendTurn(Box::new(SendTurnParams {
            thread_id: tid.clone(),
            text: "/compact".into(),
            attachment_ids: vec![],
            browser_annotations: vec![],
            model: None,
            reasoning_effort: None,
            permission_mode: None,
            immediate: false,
        })))
        .await
        .unwrap();
    gate.notify_one();
    let after_fail = wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.ok()? {
                RpcResponse::Thread(t) if t.turns.get(1).is_some_and(|turn| turn.status == TurnStatus::Failed) => Some(*t),
                _ => None,
            }
        },
        "compact turn failure",
    )
    .await;
    assert_eq!(after_fail.turns.len(), 2);
    assert_eq!(after_fail.turns[1].status, TurnStatus::Failed);
    assert!(matches!(
        after_fail.turns[1].items.first(),
        Some(CanonicalTimelineItem::ContextCompaction {
            status: ToolCallStatus::Failed,
            error: Some(err),
            ..
        }) if err.contains("timeout")
    ));
}
