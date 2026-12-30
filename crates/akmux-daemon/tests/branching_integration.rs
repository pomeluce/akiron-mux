#[allow(dead_code)]
mod common;

use std::collections::HashMap;
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;
use std::time::Duration;

use akmux_daemon::drivers::AgentDriver;
use akmux_daemon::engine::DaemonEngine;
use akmux_daemon::history::NativeHistoryRoots;
use akmux_protocol::*;

use common::{wait_until, FakeDriver};

#[tokio::test]
async fn edit_and_resend_and_switch_branch_work_end_to_end_via_daemon_rpc()
{
    let dir = tempfile::tempdir().unwrap();
    let codex_spawns = Arc::new(AtomicUsize::new(0));
    let mut drivers: HashMap<AgentKind, Arc<dyn AgentDriver>> = HashMap::new();
    drivers.insert(
        AgentKind::Codex,
        Arc::new(FakeDriver {
            agent: AgentKind::Codex,
            spawn_count: codex_spawns,
            require_approval: false,
            crash_on_turn: false,
        }),
    );
    let engine = DaemonEngine::with_drivers_for_test(
        "local",
        dir.path().join("sessions"),
        NativeHistoryRoots {
            codex_home: dir.path().join(".codex"),
            agy_home: dir.path().join(".agy"),
            pi_home: dir.path().join(".pi/agent"),
        },
        None,
        drivers,
    );

    let thread = match engine
        .handle_rpc(RpcRequest::CreateThread(Box::new(CreateThreadParams {
            agent: AgentKind::Codex,
            title: Some("Branching RPC test".into()),
            space: ThreadSpace::Session,
            group_id: None,
            project_id: None,
            create_subdir: true,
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
    let tid = thread.summary.id;

    let send_and_wait = |prompt: &str| {
        let eng = &engine;
        let tid = tid.clone();
        let prompt = prompt.to_owned();
        async move {
            let turn_id = match eng
                .handle_rpc(RpcRequest::SendTurn(Box::new(SendTurnParams {
                    thread_id: tid.clone(),
                    text: prompt,
                    attachment_ids: vec![],
                    browser_annotations: vec![],
                    model: None,
                    reasoning_effort: None,
                    permission_mode: None,
                    immediate: false,
                })))
                .await
                .unwrap()
            {
                RpcResponse::TurnQueued { turn_id, .. } => turn_id,
                other => panic!("unexpected: {other:?}"),
            };
            wait_until(
                Duration::from_secs(5),
                || async {
                    match eng.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await {
                        Ok(RpcResponse::Thread(t)) => t
                            .turns
                            .iter()
                            .find(|tr| tr.id == turn_id)
                            .is_some_and(|tr| tr.status == TurnStatus::Completed)
                            .then_some(()),
                        _ => None,
                    }
                },
                "turn completion",
            )
            .await;
            turn_id
        }
    };

    let t1_id = send_and_wait("Turn 1 base").await;
    let t2_orig_id = send_and_wait("Turn 2 original").await;
    let t3_orig_id = send_and_wait("Turn 3 original").await;

    // Edit and resend Turn 2 -> creates sibling branch 2/2.
    let edited_thread = match engine
        .handle_rpc(RpcRequest::EditAndResendTurn(Box::new(EditAndResendTurnParams {
            thread_id: tid.clone(),
            target_turn_id: t2_orig_id.clone(),
            text: "Turn 2 edited".into(),
            model: None,
            reasoning_effort: None,
            permission_mode: None,
            attachment_ids: vec![],
            browser_annotations: vec![],
        })))
        .await
        .unwrap()
    {
        RpcResponse::Thread(t) => *t,
        other => panic!("unexpected: {other:?}"),
    };
    assert_eq!(edited_thread.turns.len(), 2);
    assert_eq!(edited_thread.turns[0].id, t1_id);
    let t2_edited_id = edited_thread.turns[1].id.clone();
    assert_ne!(t2_edited_id, t2_orig_id);
    assert_eq!(edited_thread.turns[1].branch_info.as_ref().map(|b| (b.sibling_index, b.sibling_count)), Some((2, 2)));

    // Wait for branched turn to finish executing.
    wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await {
                Ok(RpcResponse::Thread(t)) => t
                    .turns
                    .iter()
                    .find(|tr| tr.id == t2_edited_id)
                    .is_some_and(|tr| tr.status == TurnStatus::Completed)
                    .then_some(()),
                _ => None,
            }
        },
        "edited turn completion",
    )
    .await;

    // Timeline UserMessage must stay clean (display_text without <prior_conversation_context>).
    let fetched = match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.unwrap() {
        RpcResponse::Thread(t) => *t,
        other => panic!("unexpected: {other:?}"),
    };
    let user_text = fetched.turns[1].items.iter().find_map(|i| match i {
        CanonicalTimelineItem::UserMessage { text, .. } => Some(text.as_str()),
        _ => None,
    });
    assert_eq!(user_text, Some("Turn 2 edited"));

    // Follow-up turn extends branch 2/2.
    let t3_edited_id = send_and_wait("Turn 3 edited").await;

    // Switch back to branch 1/2 -> restores [t1, t2_orig, t3_orig].
    let sw_v1 = match engine
        .handle_rpc(RpcRequest::SwitchTurnBranch(SwitchTurnBranchParams {
            thread_id: tid.clone(),
            turn_id: t2_orig_id.clone(),
        }))
        .await
        .unwrap()
    {
        RpcResponse::Thread(t) => *t,
        other => panic!("unexpected: {other:?}"),
    };
    assert_eq!(
        sw_v1.turns.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        vec![t1_id.as_str(), t2_orig_id.as_str(), t3_orig_id.as_str()]
    );
    assert_eq!(sw_v1.turns[1].branch_info.as_ref().map(|b| (b.sibling_index, b.sibling_count)), Some((1, 2)));

    // Switch forward to branch 2/2 -> restores [t1, t2_edited, t3_edited].
    let sw_v2 = match engine
        .handle_rpc(RpcRequest::SwitchTurnBranch(SwitchTurnBranchParams {
            thread_id: tid.clone(),
            turn_id: t2_edited_id.clone(),
        }))
        .await
        .unwrap()
    {
        RpcResponse::Thread(t) => *t,
        other => panic!("unexpected: {other:?}"),
    };
    assert_eq!(
        sw_v2.turns.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        vec![t1_id.as_str(), t2_edited_id.as_str(), t3_edited_id.as_str()]
    );
}

#[tokio::test]
async fn branching_grouped_session_thread_preserves_group_title_and_never_creates_ungrouped_duplicate()
{
    use std::sync::atomic::Ordering;

    use akmux_daemon::drivers::{BoxFuture, DriverError, DriverEvent, DriverSession, DriverStartRequest, DriverTurnInput};
    use tokio::sync::mpsc;

    struct TitleMutatingDriver
    {
        seq: Arc<AtomicUsize>,
    }

    struct TitleMutatingSession
    {
        sid: String,
        events: mpsc::UnboundedSender<DriverEvent>,
    }

    impl AgentDriver for TitleMutatingDriver
    {
        fn agent(&self) -> AgentKind
        {
            AgentKind::Codex
        }

        fn start_session(&self, _req: DriverStartRequest, events: mpsc::UnboundedSender<DriverEvent>) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
        {
            let n = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
            let sid = format!("codex-sess-{n}");
            // Emit NativeSessionBound immediately inside start_session (before save_turn_on_branch!)
            let _ = events.send(DriverEvent::NativeSessionBound { native_session_id: sid.clone() });
            let sess = Arc::new(TitleMutatingSession { sid, events });
            Box::pin(async move { Ok(sess as Arc<dyn DriverSession>) })
        }

        fn resume_session(
            &self,
            native_session_id: String,
            _req: DriverStartRequest,
            events: mpsc::UnboundedSender<DriverEvent>,
        ) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
        {
            let sess = Arc::new(TitleMutatingSession { sid: native_session_id, events });
            Box::pin(async move { Ok(sess as Arc<dyn DriverSession>) })
        }
    }

    impl DriverSession for TitleMutatingSession
    {
        fn native_session_id(&self) -> Option<String>
        {
            Some(self.sid.clone())
        }

        fn send_turn(&self, input: DriverTurnInput) -> BoxFuture<'_, Result<(), DriverError>>
        {
            let events = self.events.clone();
            let sid = self.sid.clone();
            Box::pin(async move {
                // Simulate CLI emitting an auto-generated title for the fresh branch session.
                let _ = events.send(DriverEvent::TitleUpdated {
                    title: format!("Auto CLI Title for {sid}"),
                });
                let _ = events.send(DriverEvent::ItemUpserted {
                    turn_id: input.turn_id.clone(),
                    item: CanonicalTimelineItem::AssistantMarkdown {
                        id: format!("a-{}", input.turn_id),
                        markdown: format!("Reply from {sid}"),
                    },
                });
                let _ = events.send(DriverEvent::TurnCompleted {
                    turn_id: input.turn_id,
                    status: TurnStatus::Completed,
                    error: None,
                });
                Ok(())
            })
        }

        fn cancel_turn(&self, _turn_id: &str) -> BoxFuture<'_, Result<(), DriverError>>
        {
            Box::pin(async { Ok(()) })
        }

        fn respond_approval(&self, _approval_id: &str, _decision: ApprovalDecision) -> BoxFuture<'_, Result<(), DriverError>>
        {
            Box::pin(async { Ok(()) })
        }

        fn close(&self) -> BoxFuture<'_, Result<(), DriverError>>
        {
            Box::pin(async { Ok(()) })
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let codex_home = dir.path().join(".codex");
    let sessions_dir = dir.path().join("sessions");
    let mut drivers: HashMap<AgentKind, Arc<dyn AgentDriver>> = HashMap::new();
    drivers.insert(
        AgentKind::Codex,
        Arc::new(TitleMutatingDriver {
            seq: Arc::new(AtomicUsize::new(0)),
        }),
    );

    let engine = DaemonEngine::with_drivers_for_test(
        "local",
        sessions_dir.clone(),
        NativeHistoryRoots {
            codex_home: codex_home.clone(),
            agy_home: dir.path().join(".agy"),
            pi_home: dir.path().join(".pi/agent"),
        },
        None,
        drivers,
    );

    let grp = match engine.handle_rpc(RpcRequest::CreateSessionGroup { name: "Work Group".into() }).await.unwrap() {
        RpcResponse::SessionGroup(g) => g,
        other => panic!("unexpected: {other:?}"),
    };

    let created = match engine
        .handle_rpc(RpcRequest::CreateThread(Box::new(CreateThreadParams {
            agent: AgentKind::Codex,
            title: Some("Original Grouped Chat".into()),
            space: ThreadSpace::Session,
            group_id: Some(grp.id.clone()),
            project_id: None,
            create_subdir: true,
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
    let tid = created.summary.id.clone();
    let thread_cwd = created.summary.cwd.clone();

    // Turn 1 binds `codex-sess-1`.
    let t1_id = match engine
        .handle_rpc(RpcRequest::SendTurn(Box::new(SendTurnParams {
            thread_id: tid.clone(),
            text: "First prompt".into(),
            attachment_ids: vec![],
            browser_annotations: vec![],
            model: None,
            reasoning_effort: None,
            permission_mode: None,
            immediate: false,
        })))
        .await
        .unwrap()
    {
        RpcResponse::TurnQueued { turn_id, .. } => turn_id,
        other => panic!("unexpected: {other:?}"),
    };
    wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await {
                Ok(RpcResponse::Thread(t)) => t.turns.iter().find(|tr| tr.id == t1_id).is_some_and(|tr| tr.status == TurnStatus::Completed).then_some(()),
                _ => None,
            }
        },
        "t1 done",
    )
    .await;
    // Do NOT manually rename (`title_locked` stays 0): turn 1's driver title `"Auto CLI Title for codex-sess-1"`
    // must be locked & preserved when branching so branch 2's driver title never overwrites it!
    let before_branch = match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.unwrap() {
        RpcResponse::Thread(t) => *t,
        other => panic!("unexpected: {other:?}"),
    };
    let expected_title = before_branch.summary.title.clone();
    assert!(!expected_title.is_empty());

    // Edit & Resend Turn 1 -> spawns `codex-sess-2` and emits TitleUpdated("Auto CLI Title for codex-sess-2").
    let branched = match engine
        .handle_rpc(RpcRequest::EditAndResendTurn(Box::new(EditAndResendTurnParams {
            thread_id: tid.clone(),
            target_turn_id: t1_id.clone(),
            text: "Edited first prompt".into(),
            model: None,
            reasoning_effort: None,
            permission_mode: None,
            attachment_ids: vec![],
            browser_annotations: vec![],
        })))
        .await
        .unwrap()
    {
        RpcResponse::Thread(t) => *t,
        other => panic!("unexpected: {other:?}"),
    };
    let t1_edited_id = branched.turns[0].id.clone();
    wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await {
                Ok(RpcResponse::Thread(t)) => t
                    .turns
                    .iter()
                    .find(|tr| tr.id == t1_edited_id)
                    .is_some_and(|tr| tr.status == TurnStatus::Completed)
                    .then_some(()),
                _ => None,
            }
        },
        "t1 edited done",
    )
    .await;

    // Simulate Codex native rollouts for BOTH `codex-sess-1` and `codex-sess-2` existing on disk and trigger scan!
    let rollout_dir = codex_home.join("sessions/2026/12/29");
    std::fs::create_dir_all(&rollout_dir).unwrap();
    let cwd_json = serde_json::to_string(&thread_cwd).unwrap();
    for (sid, msg) in [("codex-sess-1", "First prompt"), ("codex-sess-2", "Edited first prompt")] {
        std::fs::write(
            rollout_dir.join(format!("rollout-{sid}.jsonl")),
            format!(
                "{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{sid}\",\"source\":\"cli\",\"cwd\":{cwd_json}}}}}\n\
                 {{\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"text\":\"{msg}\"}}]}}}}\n"
            ),
        )
        .unwrap();
    }
    let _ = engine.handle_rpc(RpcRequest::ScanNativeHistory).await.unwrap();

    // Must STILL be 1 single thread, in the exact Session Group, with original title preserved!
    let threads = match engine.handle_rpc(RpcRequest::ListThreads { include_archived: false }).await.unwrap() {
        RpcResponse::Threads(list) => list,
        other => panic!("unexpected: {other:?}"),
    };
    assert_eq!(threads.len(), 1, "scanner must NOT create ungrouped duplicate for main or branch session: {threads:?}");
    assert_eq!(threads[0].id, tid);
    assert_eq!(threads[0].space, ThreadSpace::Session);
    assert_eq!(threads[0].group_id.as_deref(), Some(grp.id.as_str()));
    assert_eq!(threads[0].title, expected_title);

    // Switching back to original branch 1/2 must restore `codex-sess-1` (proving `main` was NOT clobbered!).
    let sw1 = match engine
        .handle_rpc(RpcRequest::SwitchTurnBranch(SwitchTurnBranchParams {
            thread_id: tid.clone(),
            turn_id: t1_id,
        }))
        .await
        .unwrap()
    {
        RpcResponse::Thread(t) => *t,
        other => panic!("unexpected: {other:?}"),
    };
    assert_eq!(sw1.summary.native_session_id.as_deref(), Some("codex-sess-1"));
    assert_eq!(sw1.summary.group_id.as_deref(), Some(grp.id.as_str()));
    assert_eq!(sw1.summary.title, expected_title);
}
