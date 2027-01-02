//! End-to-end integration tests for `#47` (driver timeout / poisoned session recovery)
//! and `#48` (approval completion finalization, conflict healing, and race resilience).

#[allow(dead_code)]
mod common;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use akmux_daemon::drivers::{AgentDriver, BoxFuture, DriverError, DriverEvent, DriverSession, DriverStartRequest, DriverTurnInput};
use akmux_daemon::engine::DaemonEngine;
use akmux_daemon::history::NativeHistoryRoots;
use akmux_protocol::*;
use common::wait_until;
use tokio::sync::{mpsc, Notify};

fn mk_engine(dir: &std::path::Path, agent: AgentKind, driver: Arc<dyn AgentDriver>) -> Arc<DaemonEngine>
{
    let mut drivers: HashMap<AgentKind, Arc<dyn AgentDriver>> = HashMap::new();
    drivers.insert(agent, driver);
    DaemonEngine::with_drivers_for_test(
        "local",
        dir.join("sessions"),
        NativeHistoryRoots {
            codex_home: dir.join(".codex"),
            agy_home: dir.join(".agy"),
            pi_home: dir.join(".pi/agent"),
        },
        None,
        drivers,
    )
}

async fn create_thread(engine: &Arc<DaemonEngine>, agent: AgentKind, title: &str) -> String
{
    match engine
        .handle_rpc(RpcRequest::CreateThread(Box::new(CreateThreadParams {
            agent,
            title: Some(title.into()),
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
        RpcResponse::Thread(t) => t.summary.id,
        other => panic!("expected Thread, got {other:?}"),
    }
}

async fn send_text(engine: &Arc<DaemonEngine>, thread_id: &str, text: &str) -> Result<RpcResponse, RpcError>
{
    engine
        .handle_rpc(RpcRequest::SendTurn(Box::new(SendTurnParams {
            thread_id: thread_id.to_owned(),
            text: text.to_owned(),
            attachment_ids: vec![],
            browser_annotations: vec![],
            model: None,
            reasoning_effort: None,
            permission_mode: None,
            immediate: false,
        })))
        .await
}

struct TimeoutPoisonDriver
{
    spawn_count: Arc<AtomicUsize>,
    first_session_closed: Arc<AtomicBool>,
}

struct TimeoutPoisonSession
{
    session_idx: usize,
    events: mpsc::UnboundedSender<DriverEvent>,
    poisoned: AtomicBool,
    closed_flag: Option<Arc<AtomicBool>>,
}

impl AgentDriver for TimeoutPoisonDriver
{
    fn agent(&self) -> AgentKind
    {
        AgentKind::Antigravity
    }

    fn start_session(&self, _req: DriverStartRequest, events: mpsc::UnboundedSender<DriverEvent>) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
    {
        let idx = self.spawn_count.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = events.send(DriverEvent::NativeSessionBound {
            native_session_id: "agy-native-1".into(),
        });
        let sess = Arc::new(TimeoutPoisonSession {
            session_idx: idx,
            events,
            poisoned: AtomicBool::new(false),
            closed_flag: (idx == 1).then(|| self.first_session_closed.clone()),
        });
        Box::pin(async move { Ok(sess as Arc<dyn DriverSession>) })
    }

    fn resume_session(
        &self,
        native_session_id: String,
        _req: DriverStartRequest,
        events: mpsc::UnboundedSender<DriverEvent>,
    ) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
    {
        let idx = self.spawn_count.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = events.send(DriverEvent::NativeSessionBound { native_session_id });
        let sess = Arc::new(TimeoutPoisonSession {
            session_idx: idx,
            events,
            poisoned: AtomicBool::new(false),
            closed_flag: None,
        });
        Box::pin(async move { Ok(sess as Arc<dyn DriverSession>) })
    }
}

impl DriverSession for TimeoutPoisonSession
{
    fn native_session_id(&self) -> Option<String>
    {
        Some("agy-native-1".into())
    }

    fn send_turn(&self, input: DriverTurnInput) -> BoxFuture<'_, Result<(), DriverError>>
    {
        let events = self.events.clone();
        if self.session_idx == 1 {
            if self.poisoned.swap(true, Ordering::SeqCst) {
                return Box::pin(async { Err(DriverError::Protocol("session busy: previous prompt still active".into())) });
            }
            return Box::pin(async { Err(DriverError::Io("agy acp RPC `session/prompt` timed out after 60s".into())) });
        }
        Box::pin(async move {
            let _ = events.send(DriverEvent::TextDelta {
                turn_id: input.turn_id.clone(),
                item_id: "m-ok".into(),
                is_reasoning: false,
                delta: "Recovered cleanly".into(),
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

    fn respond_approval(&self, approval_id: &str, _decision: ApprovalDecision) -> BoxFuture<'_, Result<(), DriverError>>
    {
        let aid = approval_id.to_owned();
        Box::pin(async move { Err(DriverError::ApprovalConflict(aid)) })
    }

    fn close(&self) -> BoxFuture<'_, Result<(), DriverError>>
    {
        if let Some(flag) = &self.closed_flag {
            flag.store(true, Ordering::SeqCst);
        }
        Box::pin(async { Ok(()) })
    }
}

#[derive(Clone, Copy)]
enum StuckApprovalMode
{
    CompleteWithoutResolve,
    DriverAlreadyResolvedOnRespond,
}

struct StuckApprovalDriver
{
    mode: StuckApprovalMode,
    gate: Arc<Notify>,
    driver_already_resolved: Arc<AtomicBool>,
}

struct StuckApprovalSession
{
    mode: StuckApprovalMode,
    events: mpsc::UnboundedSender<DriverEvent>,
    gate: Arc<Notify>,
    driver_already_resolved: Arc<AtomicBool>,
}

impl AgentDriver for StuckApprovalDriver
{
    fn agent(&self) -> AgentKind
    {
        AgentKind::Codex
    }

    fn start_session(&self, _req: DriverStartRequest, events: mpsc::UnboundedSender<DriverEvent>) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
    {
        let sess = Arc::new(StuckApprovalSession {
            mode: self.mode,
            events,
            gate: self.gate.clone(),
            driver_already_resolved: self.driver_already_resolved.clone(),
        });
        Box::pin(async move { Ok(sess as Arc<dyn DriverSession>) })
    }

    fn resume_session(&self, _id: String, req: DriverStartRequest, events: mpsc::UnboundedSender<DriverEvent>) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
    {
        self.start_session(req, events)
    }
}

impl DriverSession for StuckApprovalSession
{
    fn native_session_id(&self) -> Option<String>
    {
        Some("codex-apr-test".into())
    }

    fn send_turn(&self, input: DriverTurnInput) -> BoxFuture<'_, Result<(), DriverError>>
    {
        let events = self.events.clone();
        let mode = self.mode;
        let gate = self.gate.clone();
        Box::pin(async move {
            let aid = format!("apr-{}", input.turn_id);
            let _ = events.send(DriverEvent::ApprovalRequested {
                turn_id: input.turn_id.clone(),
                item: CanonicalTimelineItem::ApprovalRequest {
                    id: aid.clone(),
                    approval_id: aid,
                    scope: "item/commandExecution/requestApproval".into(),
                    title: "Execute command: echo ok".into(),
                    command_or_diff: "echo ok".into(),
                    options: vec![ApprovalOption {
                        option_id: "accept".into(),
                        label: "Allow once".into(),
                        kind: ApprovalOptionKind::AllowOnce,
                    }],
                    resolution: None,
                },
            });
            match mode {
                StuckApprovalMode::CompleteWithoutResolve => {
                    tokio::time::sleep(Duration::from_millis(30)).await;
                }
                StuckApprovalMode::DriverAlreadyResolvedOnRespond => {
                    gate.notified().await;
                }
            }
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
        self.gate.notify_one();
        Box::pin(async { Ok(()) })
    }

    fn respond_approval(&self, approval_id: &str, _decision: ApprovalDecision) -> BoxFuture<'_, Result<(), DriverError>>
    {
        let already = self.driver_already_resolved.load(Ordering::SeqCst);
        let aid = approval_id.to_owned();
        let gate = self.gate.clone();
        Box::pin(async move {
            gate.notify_one();
            if already {
                Err(DriverError::ApprovalConflict(aid))
            } else {
                Ok(())
            }
        })
    }

    fn close(&self) -> BoxFuture<'_, Result<(), DriverError>>
    {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn send_turn_timeout_tears_down_poisoned_session_so_next_turn_recovers()
{
    let dir = tempfile::tempdir().unwrap();
    let spawns = Arc::new(AtomicUsize::new(0));
    let closed = Arc::new(AtomicBool::new(false));
    let engine = mk_engine(
        dir.path(),
        AgentKind::Antigravity,
        Arc::new(TimeoutPoisonDriver {
            spawn_count: spawns.clone(),
            first_session_closed: closed.clone(),
        }),
    );
    let tid = create_thread(&engine, AgentKind::Antigravity, "Timeout recovery").await;

    // Turn 1 fails with driver I/O timeout; engine MUST close and drop the poisoned session (`#47`).
    let _ = send_text(&engine, &tid, "First prompt").await;
    wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.ok()? {
                RpcResponse::Thread(t) if t.turns.first().is_some_and(|tn| tn.status == TurnStatus::Failed) => Some(()),
                _ => None,
            }
        },
        "turn 1 timeout failure",
    )
    .await;
    assert!(closed.load(Ordering::SeqCst), "poisoned session must be closed after send_turn I/O/timeout failure");

    // Turn 2 MUST spawn/resume a fresh session and complete cleanly (NOT hit "session busy")!
    send_text(&engine, &tid, "Retry after timeout").await.unwrap();
    let recovered = wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.ok()? {
                RpcResponse::Thread(t) if t.turns.len() == 2 && t.turns[1].status == TurnStatus::Completed => Some(*t),
                _ => None,
            }
        },
        "turn 2 clean recovery on fresh session",
    )
    .await;
    assert_eq!(spawns.load(Ordering::SeqCst), 2);
    assert!(recovered.turns[1]
        .items
        .iter()
        .any(|it| matches!(it, CanonicalTimelineItem::AssistantMarkdown { markdown, .. } if markdown.contains("Recovered cleanly"))));
}

#[tokio::test]
async fn turn_completion_finalizes_unresolved_approval_requests_and_driver_race_converges()
{
    let dir = tempfile::tempdir().unwrap();
    let engine = mk_engine(
        dir.path(),
        AgentKind::Codex,
        Arc::new(StuckApprovalDriver {
            mode: StuckApprovalMode::CompleteWithoutResolve,
            gate: Arc::new(Notify::new()),
            driver_already_resolved: Arc::new(AtomicBool::new(false)),
        }),
    );
    let tid = create_thread(&engine, AgentKind::Codex, "Approval finalize").await;
    send_text(&engine, &tid, "Run command").await.unwrap();

    let done = wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.ok()? {
                RpcResponse::Thread(t) if t.turns.first().is_some_and(|tn| tn.status == TurnStatus::Completed) => Some(*t),
                _ => None,
            }
        },
        "turn completion",
    )
    .await;
    assert!(
        done.turns[0]
            .items
            .iter()
            .all(|it| !matches!(it, CanonicalTimelineItem::ApprovalRequest { resolution: None, .. })),
        "finished turn must NEVER leave unresolved ApprovalRequest items persisted"
    );

    // Driver already auto-resolved approval before RespondApproval arrives -> converges cleanly (`#48`).
    let dir2 = tempfile::tempdir().unwrap();
    let engine2 = mk_engine(
        dir2.path(),
        AgentKind::Codex,
        Arc::new(StuckApprovalDriver {
            mode: StuckApprovalMode::DriverAlreadyResolvedOnRespond,
            gate: Arc::new(Notify::new()),
            driver_already_resolved: Arc::new(AtomicBool::new(true)),
        }),
    );
    let tid2 = create_thread(&engine2, AgentKind::Codex, "Race converge").await;
    let RpcResponse::TurnQueued { turn_id, .. } = send_text(&engine2, &tid2, "Race test").await.unwrap() else {
        panic!("expected TurnQueued");
    };
    wait_until(
        Duration::from_secs(5),
        || async {
            match engine2.handle_rpc(RpcRequest::GetThread { thread_id: tid2.clone() }).await.ok()? {
                RpcResponse::Thread(t) if t.summary.attention == AttentionState::Interaction => Some(()),
                _ => None,
            }
        },
        "interaction pending",
    )
    .await;

    engine2
        .handle_rpc(RpcRequest::RespondApproval(RespondApprovalParams {
            thread_id: tid2,
            approval_id: format!("apr-{turn_id}"),
            decision: ApprovalDecision {
                option_id: "accept".into(),
                note: None,
            },
        }))
        .await
        .expect("racing RespondApproval when driver already auto-resolved must converge cleanly");
}
