mod common;

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use akmux_daemon::drivers::AgentDriver;
use akmux_daemon::engine::DaemonEngine;
use akmux_daemon::history::NativeHistoryRoots;
use akmux_protocol::*;

use common::{wait_until, FakeDriver, FakeDriverHooks, HookedFakeDriver};

#[tokio::test]
async fn streaming_approval_idempotency_queue_and_idempotent_session_reuse()
{
    let dir = tempfile::tempdir().unwrap();
    let codex_spawns = Arc::new(AtomicUsize::new(0));
    let agy_spawns = Arc::new(AtomicUsize::new(0));

    let mut drivers: HashMap<AgentKind, Arc<dyn AgentDriver>> = HashMap::new();
    drivers.insert(
        AgentKind::Codex,
        Arc::new(FakeDriver {
            agent: AgentKind::Codex,
            spawn_count: codex_spawns.clone(),
            require_approval: true,
            crash_on_turn: false,
        }),
    );
    drivers.insert(
        AgentKind::Antigravity,
        Arc::new(FakeDriver {
            agent: AgentKind::Antigravity,
            spawn_count: agy_spawns.clone(),
            require_approval: false,
            crash_on_turn: true,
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

    // Create a Session Group & Codex Thread
    let grp = match engine.handle_rpc(RpcRequest::CreateSessionGroup { name: "Work".into() }).await.unwrap() {
        RpcResponse::SessionGroup(g) => g,
        other => panic!("unexpected: {other:?}"),
    };
    let thread = match engine
        .handle_rpc(RpcRequest::CreateThread(Box::new(CreateThreadParams {
            agent: AgentKind::Codex,
            title: Some("Approval test".into()),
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

    // Send Turn 1 (blocks on approval) + Turn 2 concurrently (must queue at pos 1!)
    let t1_id = match engine
        .handle_rpc(RpcRequest::SendTurn(Box::new(SendTurnParams {
            thread_id: thread.summary.id.clone(),
            text: "First".into(),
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
        RpcResponse::TurnQueued { turn_id, queued_position, .. } => {
            assert_eq!(queued_position, 0);
            turn_id
        }
        other => panic!("unexpected: {other:?}"),
    };

    let t2_id = match engine
        .handle_rpc(RpcRequest::SendTurn(Box::new(SendTurnParams {
            thread_id: thread.summary.id.clone(),
            text: "Second".into(),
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
        RpcResponse::TurnQueued { turn_id, queued_position, .. } => {
            assert_eq!(queued_position, 1);
            turn_id
        }
        other => panic!("unexpected: {other:?}"),
    };

    // Wait for Turn 1 approval request to land and verify Interaction Attention
    let approval_1 = format!("apr-{t1_id}");
    let tid = thread.summary.id.clone();
    let snap = wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.ok()? {
                RpcResponse::Thread(t) if t.summary.attention == AttentionState::Interaction => Some(*t),
                _ => None,
            }
        },
        "Turn 1 approval Interaction attention",
    )
    .await;
    assert_eq!(snap.summary.attention, AttentionState::Interaction);

    // First approval succeeds; duplicate approval from second client MUST fail with Conflict
    engine
        .handle_rpc(RpcRequest::RespondApproval(RespondApprovalParams {
            thread_id: thread.summary.id.clone(),
            approval_id: approval_1.clone(),
            decision: ApprovalDecision {
                option_id: "allow".into(),
                note: None,
            },
        }))
        .await
        .unwrap();
    let dup = engine
        .handle_rpc(RpcRequest::RespondApproval(RespondApprovalParams {
            thread_id: thread.summary.id.clone(),
            approval_id: approval_1,
            decision: ApprovalDecision {
                option_id: "deny".into(),
                note: None,
            },
        }))
        .await
        .unwrap_err();
    assert_eq!(dup.code, RpcErrorCode::Conflict);

    // Wait for Turn 2 to dequeue and register its approval, then approve it too
    let approval_2 = format!("apr-{t2_id}");
    wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.ok()? {
                RpcResponse::Thread(t)
                    if t.turns.iter().any(|turn| {
                        turn.items.iter().any(|it| {
                            matches!(
                                it,
                                CanonicalTimelineItem::ApprovalRequest { approval_id, resolution: None, .. }
                                if approval_id == &approval_2
                            )
                        })
                    }) =>
                {
                    Some(())
                }
                _ => None,
            }
        },
        "Turn 2 approval request registered",
    )
    .await;
    engine
        .handle_rpc(RpcRequest::RespondApproval(RespondApprovalParams {
            thread_id: thread.summary.id.clone(),
            approval_id: approval_2,
            decision: ApprovalDecision {
                option_id: "allow".into(),
                note: None,
            },
        }))
        .await
        .unwrap();

    let final_thread = wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.ok()? {
                RpcResponse::Thread(t) if t.turns.len() == 2 && t.summary.attention == AttentionState::Completion => Some(*t),
                _ => None,
            }
        },
        "Turn 2 completion",
    )
    .await;
    assert_eq!(final_thread.turns.len(), 2);
    assert_eq!(final_thread.summary.attention, AttentionState::Completion);
    // Session must be spawned ONLY ONCE across both turns!
    assert_eq!(codex_spawns.load(Ordering::SeqCst), 1);

    // Test crashed Antigravity process recovery -> attention stays None (no false Completion)
    let crash_thread = match engine
        .handle_rpc(RpcRequest::CreateThread(Box::new(CreateThreadParams {
            agent: AgentKind::Antigravity,
            title: Some("Crash test".into()),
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
    {
        RpcResponse::Thread(t) => *t,
        other => panic!("unexpected: {other:?}"),
    };
    engine
        .handle_rpc(RpcRequest::SendTurn(Box::new(SendTurnParams {
            thread_id: crash_thread.summary.id.clone(),
            text: "Trigger crash".into(),
            attachment_ids: vec![],
            browser_annotations: vec![],
            model: None,
            reasoning_effort: None,
            permission_mode: None,
            immediate: false,
        })))
        .await
        .unwrap();
    let crash_tid = crash_thread.summary.id.clone();
    let crashed = wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: crash_tid.clone() }).await.ok()? {
                RpcResponse::Thread(t) if t.turns.first().is_some_and(|turn| turn.status == TurnStatus::Failed) => Some(*t),
                _ => None,
            }
        },
        "Antigravity crash turn failure",
    )
    .await;
    assert_eq!(crashed.summary.attention, AttentionState::None);
    assert_eq!(crashed.turns[0].status, TurnStatus::Failed);
}

#[tokio::test]
async fn live_permission_switch_native_rename_and_post_compaction_usage_work_end_to_end()
{
    let dir = tempfile::tempdir().unwrap();
    let hooks = Arc::new(FakeDriverHooks::default());
    let mut drivers: HashMap<AgentKind, Arc<dyn AgentDriver>> = HashMap::new();
    drivers.insert(
        AgentKind::Codex,
        Arc::new(HookedFakeDriver {
            agent: AgentKind::Codex,
            hooks: hooks.clone(),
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
            title: Some("Original".into()),
            space: ThreadSpace::Session,
            group_id: None,
            project_id: None,
            create_subdir: false,
            use_worktree: false,
            worktree_branch: None,
            model: None,
            reasoning_effort: None,
            permission_mode: Some(ApprovalPermissionMode::AutoEdit),
        })))
        .await
        .unwrap()
    {
        RpcResponse::Thread(t) => *t,
        other => panic!("unexpected: {other:?}"),
    };

    // Start a real turn so the session becomes live and reports 180K/200K usage.
    engine
        .handle_rpc(RpcRequest::SendTurn(Box::new(SendTurnParams {
            thread_id: thread.summary.id.clone(),
            text: "Hello".into(),
            attachment_ids: vec![],
            browser_annotations: vec![],
            model: None,
            reasoning_effort: None,
            permission_mode: None,
            immediate: false,
        })))
        .await
        .unwrap();
    let live_tid = thread.summary.id.clone();
    wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: live_tid.clone() }).await.ok()? {
                RpcResponse::Thread(t) if t.context_usage.as_ref().is_some_and(|cu| cu.used_tokens == 180_000) => Some(()),
                _ => None,
            }
        },
        "initial 180K context usage update",
    )
    .await;

    // 1. Live permission mode switch MUST reach the active DriverSession immediately (`#4`)!
    engine
        .handle_rpc(RpcRequest::UpdateThreadMeta(Box::new(UpdateThreadMetaParams {
            thread_id: thread.summary.id.clone(),
            title: None,
            pinned: None,
            archived: None,
            permission_mode: Some(ApprovalPermissionMode::FullAccess),
            model: None,
            reasoning_effort: None,
        })))
        .await
        .unwrap();
    let updates = hooks.permission_updates.lock().unwrap().clone();
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].0, ApprovalPermissionMode::FullAccess);
    assert_eq!(updates[0].1.as_deref(), Some("never"));
    assert_eq!(updates[0].2.as_deref(), Some("danger-full-access"));

    // 2. Rename MUST reach live DriverSession (`thread/name/set`) and lock title in storage (`#5`)!
    engine
        .handle_rpc(RpcRequest::UpdateThreadMeta(Box::new(UpdateThreadMetaParams {
            thread_id: thread.summary.id.clone(),
            title: Some("Renamed Live Thread".into()),
            pinned: None,
            archived: None,
            permission_mode: None,
            model: None,
            reasoning_effort: None,
        })))
        .await
        .unwrap();
    assert_eq!(hooks.renamed_titles.lock().unwrap().as_slice(), &["Renamed Live Thread"]);

    // 3. `/compact` MUST update live context usage from 180K down to 24K while preserving 200K window (`#3`)!
    engine
        .handle_rpc(RpcRequest::SendTurn(Box::new(SendTurnParams {
            thread_id: thread.summary.id.clone(),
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
    let refreshed = wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: live_tid.clone() }).await.ok()? {
                RpcResponse::Thread(t) if t.context_usage.as_ref().is_some_and(|cu| cu.used_tokens == 24_000) => Some(*t),
                _ => None,
            }
        },
        "post-compaction 24K context usage update",
    )
    .await;
    let cu = refreshed.context_usage.expect("live context usage preserved across GetThread");
    assert_eq!(cu.used_tokens, 24_000);
    assert_eq!(cu.context_window, Some(200_000));
}
