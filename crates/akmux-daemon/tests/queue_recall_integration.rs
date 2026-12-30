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
async fn recall_queued_turns_atomically_prevents_execution_and_emits_queue_events()
{
    let dir = tempfile::tempdir().unwrap();
    let codex_spawns = Arc::new(AtomicUsize::new(0));
    let mut drivers: HashMap<AgentKind, Arc<dyn AgentDriver>> = HashMap::new();
    drivers.insert(
        AgentKind::Codex,
        Arc::new(FakeDriver {
            agent: AgentKind::Codex,
            spawn_count: codex_spawns,
            require_approval: true,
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
    let mut sub = engine.events().subscribe();
    let thread = match engine
        .handle_rpc(RpcRequest::CreateThread(Box::new(CreateThreadParams {
            agent: AgentKind::Codex,
            title: Some("Queue recall test".into()),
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

    let send = |text: &str| {
        RpcRequest::SendTurn(Box::new(SendTurnParams {
            thread_id: tid.clone(),
            text: text.into(),
            attachment_ids: vec![],
            browser_annotations: vec![],
            model: None,
            reasoning_effort: None,
            permission_mode: None,
            immediate: false,
        }))
    };

    let t1_id = match engine.handle_rpc(send("Active turn")).await.unwrap() {
        RpcResponse::TurnQueued { turn_id, queued_position, .. } => {
            assert_eq!(queued_position, 0);
            turn_id
        }
        other => panic!("unexpected: {other:?}"),
    };
    let t2_id = match engine.handle_rpc(send("Keep queued")).await.unwrap() {
        RpcResponse::TurnQueued { turn_id, queued_position, .. } => {
            assert_eq!(queued_position, 1);
            turn_id
        }
        other => panic!("unexpected: {other:?}"),
    };
    let t3_id = match engine.handle_rpc(send("Recall me")).await.unwrap() {
        RpcResponse::TurnQueued { turn_id, queued_position, .. } => {
            assert_eq!(queued_position, 2);
            turn_id
        }
        other => panic!("unexpected: {other:?}"),
    };

    let snap = wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.ok()? {
                RpcResponse::Thread(t) if t.summary.attention == AttentionState::Interaction && t.queued_turn_count == 2 => Some(*t),
                _ => None,
            }
        },
        "Turn 1 approval with 2 queued turns",
    )
    .await;
    assert_eq!(snap.queued_turn_count, 2);
    assert_eq!(snap.queued_turns.len(), 2);
    assert_eq!(snap.queued_turns[0].text, "Keep queued");
    assert_eq!(snap.queued_turns[1].text, "Recall me");

    // LIFO recall removes t3 ("Recall me") atomically while preserving t2.
    match engine
        .handle_rpc(RpcRequest::RecallQueuedTurn {
            thread_id: tid.clone(),
            turn_id: None,
        })
        .await
        .unwrap()
    {
        RpcResponse::QueuedTurnRecalled { recalled, queued_turns, .. } => {
            let item = recalled.expect("must recall latest queued turn");
            assert_eq!(item.turn_id, t3_id);
            assert_eq!(item.text, "Recall me");
            assert_eq!(queued_turns.len(), 1);
            assert_eq!(queued_turns[0].turn_id, t2_id);
        }
        other => panic!("unexpected: {other:?}"),
    }

    // Complete Turn 1 -> Turn 2 starts & waits on approval -> Turn 2 can no longer be recalled!
    engine
        .handle_rpc(RpcRequest::RespondApproval(RespondApprovalParams {
            thread_id: tid.clone(),
            approval_id: format!("apr-{t1_id}"),
            decision: ApprovalDecision {
                option_id: "allow".into(),
                note: None,
            },
        }))
        .await
        .unwrap();
    let approval_2 = format!("apr-{t2_id}");
    wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.ok()? {
                RpcResponse::Thread(t)
                    if t.queued_turn_count == 0
                        && t.turns.iter().any(|turn| {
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
        "Turn 2 dequeued and awaiting approval",
    )
    .await;

    match engine
        .handle_rpc(RpcRequest::RecallQueuedTurn {
            thread_id: tid.clone(),
            turn_id: None,
        })
        .await
        .unwrap()
    {
        RpcResponse::QueuedTurnRecalled { recalled, queued_turns, .. } => {
            assert!(recalled.is_none(), "already-consumed turn must never be recalled");
            assert!(queued_turns.is_empty());
        }
        other => panic!("unexpected: {other:?}"),
    }

    // Complete Turn 2 and verify Turn 3 was NEVER executed.
    engine
        .handle_rpc(RpcRequest::RespondApproval(RespondApprovalParams {
            thread_id: tid.clone(),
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
    assert!(final_thread.turns.iter().all(|t| t.id != t3_id));

    let mut saw_queue_updated = false;
    while let Ok(env) = sub.try_recv() {
        if matches!(env.event, RpcEvent::ThreadQueueUpdated { .. }) {
            saw_queue_updated = true;
        }
    }
    assert!(saw_queue_updated, "daemon must publish ThreadQueueUpdated events");
}

#[tokio::test]
async fn send_queued_turn_now_promotes_and_dispatches_ahead_of_other_queued_turns()
{
    let dir = tempfile::tempdir().unwrap();
    let codex_spawns = Arc::new(AtomicUsize::new(0));
    let mut drivers: HashMap<AgentKind, Arc<dyn AgentDriver>> = HashMap::new();
    drivers.insert(
        AgentKind::Codex,
        Arc::new(FakeDriver {
            agent: AgentKind::Codex,
            spawn_count: codex_spawns,
            require_approval: true,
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
            title: Some("Steer now test".into()),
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
    let send = |text: &str| {
        RpcRequest::SendTurn(Box::new(SendTurnParams {
            thread_id: tid.clone(),
            text: text.into(),
            attachment_ids: vec![],
            browser_annotations: vec![],
            model: None,
            reasoning_effort: None,
            permission_mode: None,
            immediate: false,
        }))
    };

    let _t1 = engine.handle_rpc(send("First active")).await.unwrap();
    let t2_id = match engine.handle_rpc(send("Normal queued")).await.unwrap() {
        RpcResponse::TurnQueued { turn_id, .. } => turn_id,
        other => panic!("unexpected: {other:?}"),
    };
    let t3_id = match engine.handle_rpc(send("Urgent steer")).await.unwrap() {
        RpcResponse::TurnQueued { turn_id, .. } => turn_id,
        other => panic!("unexpected: {other:?}"),
    };

    wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.ok()? {
                RpcResponse::Thread(t) if t.summary.attention == AttentionState::Interaction && t.queued_turn_count == 2 => Some(()),
                _ => None,
            }
        },
        "Turn 1 waiting with 2 queued turns",
    )
    .await;

    // Immediately promote t3 ahead of t2 (FakeDriver doesn't implement native steer -> cancels t1 & runs t3 next).
    engine
        .handle_rpc(RpcRequest::SendQueuedTurnNow {
            thread_id: tid.clone(),
            turn_id: Some(t3_id.clone()),
        })
        .await
        .unwrap();

    let apr_t3 = format!("apr-{t3_id}");
    let after_promote = wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.ok()? {
                RpcResponse::Thread(t)
                    if t.turns.iter().any(|turn| {
                        turn.id == t3_id
                            && turn
                                .items
                                .iter()
                                .any(|it| matches!(it, CanonicalTimelineItem::ApprovalRequest { approval_id, resolution: None, .. } if approval_id == &apr_t3))
                    }) =>
                {
                    Some(*t)
                }
                _ => None,
            }
        },
        "Promoted turn t3 started ahead of t2",
    )
    .await;
    assert_eq!(after_promote.queued_turns.len(), 1);
    assert_eq!(after_promote.queued_turns[0].turn_id, t2_id);
}
