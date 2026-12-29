use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use akmux_daemon::drivers::{AgentDriver, BoxFuture, DriverError, DriverEvent, DriverSession, DriverStartRequest, DriverTurnInput, SessionReconfigureOutcome};
use akmux_protocol::*;
use tokio::sync::{mpsc, Notify};

/// Polls an async condition until it yields `Some(T)` or `timeout` elapses.
/// Replaces fragile fixed `tokio::time::sleep(...)` waits that flake under loaded Windows CI.
#[allow(dead_code)]
pub async fn wait_until<T, F, Fut>(timeout: Duration, mut check: F, desc: &str) -> T
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Option<T>>,
{
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(val) = check().await {
            return val;
        }
        assert!(Instant::now() < deadline, "timed out after {timeout:?} waiting for: {desc}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Deterministic Fake AgentDriver for testing both Codex and Antigravity end-to-end
/// through the real `DaemonEngine` RPC interface.
pub struct FakeDriver
{
    pub agent: AgentKind,
    pub spawn_count: Arc<AtomicUsize>,
    pub require_approval: bool,
    pub crash_on_turn: bool,
}

pub type PermissionUpdateLog = Arc<Mutex<Vec<(ApprovalPermissionMode, Option<String>, Option<String>)>>>;

#[derive(Default)]
pub struct FakeDriverHooks
{
    pub permission_updates: PermissionUpdateLog,
    pub renamed_titles: Arc<Mutex<Vec<String>>>,
}

pub struct HookedFakeDriver
{
    pub agent: AgentKind,
    pub hooks: Arc<FakeDriverHooks>,
}

struct HookedFakeSession
{
    native_id: String,
    events: mpsc::UnboundedSender<DriverEvent>,
    hooks: Arc<FakeDriverHooks>,
}

impl AgentDriver for HookedFakeDriver
{
    fn agent(&self) -> AgentKind
    {
        self.agent
    }

    fn start_session(&self, _req: DriverStartRequest, events: mpsc::UnboundedSender<DriverEvent>) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
    {
        let native_id = format!("hooked-{}", self.agent.key());
        let _ = events.send(DriverEvent::NativeSessionBound {
            native_session_id: native_id.clone(),
        });
        let sess = Arc::new(HookedFakeSession {
            native_id,
            events,
            hooks: self.hooks.clone(),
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
        let sess = Arc::new(HookedFakeSession {
            native_id: native_session_id,
            events,
            hooks: self.hooks.clone(),
        });
        Box::pin(async move { Ok(sess as Arc<dyn DriverSession>) })
    }
}

impl DriverSession for HookedFakeSession
{
    fn native_session_id(&self) -> Option<String>
    {
        Some(self.native_id.clone())
    }

    fn send_turn(&self, input: DriverTurnInput) -> BoxFuture<'_, Result<(), DriverError>>
    {
        let events = self.events.clone();
        Box::pin(async move {
            let _ = events.send(DriverEvent::ContextUsageUpdated {
                usage: ThreadContextUsage {
                    used_tokens: 180_000,
                    context_window: Some(200_000),
                    input_tokens: Some(180_000),
                    output_tokens: None,
                    cached_tokens: None,
                    estimated: false,
                },
            });
            if akmux_protocol::extract_compact_instructions(&input.text).is_some() {
                let _ = events.send(DriverEvent::ItemUpserted {
                    turn_id: input.turn_id.clone(),
                    item: CanonicalTimelineItem::ContextCompaction {
                        id: format!("cmp-{}", input.turn_id),
                        status: ToolCallStatus::Completed,
                        tokens_before: Some(180_000),
                        tokens_after: Some(24_000),
                        error: None,
                    },
                });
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
        Box::pin(async { Ok(()) })
    }

    fn respond_approval(&self, _approval_id: &str, _decision: ApprovalDecision) -> BoxFuture<'_, Result<(), DriverError>>
    {
        Box::pin(async { Ok(()) })
    }

    fn set_permission_mode(
        &self,
        mode: ApprovalPermissionMode,
        approval_policy: Option<String>,
        sandbox_mode: Option<String>,
    ) -> BoxFuture<'_, Result<SessionReconfigureOutcome, DriverError>>
    {
        self.hooks.permission_updates.lock().unwrap().push((mode, approval_policy, sandbox_mode));
        Box::pin(async { Ok(SessionReconfigureOutcome::Applied) })
    }

    fn rename_session(&self, title: &str) -> BoxFuture<'_, Result<(), DriverError>>
    {
        self.hooks.renamed_titles.lock().unwrap().push(title.to_owned());
        Box::pin(async { Ok(()) })
    }

    fn close(&self) -> BoxFuture<'_, Result<(), DriverError>>
    {
        Box::pin(async { Ok(()) })
    }
}

struct FakeSession
{
    native_id: String,
    events: mpsc::UnboundedSender<DriverEvent>,
    require_approval: bool,
    crash_on_turn: bool,
    approval_gate: Arc<Notify>,
    last_decision: Arc<Mutex<Option<ApprovalDecision>>>,
    cancelled: Arc<Mutex<bool>>,
}

impl AgentDriver for FakeDriver
{
    fn agent(&self) -> AgentKind
    {
        self.agent
    }

    fn start_session(&self, _req: DriverStartRequest, events: mpsc::UnboundedSender<DriverEvent>) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
    {
        let count = self.spawn_count.fetch_add(1, Ordering::SeqCst) + 1;
        let native_id = format!("fake-{}-{count}", self.agent.key());
        let _ = events.send(DriverEvent::NativeSessionBound {
            native_session_id: native_id.clone(),
        });
        let sess = Arc::new(FakeSession {
            native_id,
            events,
            require_approval: self.require_approval,
            crash_on_turn: self.crash_on_turn,
            approval_gate: Arc::new(Notify::new()),
            last_decision: Arc::new(Mutex::new(None)),
            cancelled: Arc::new(Mutex::new(false)),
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
        self.spawn_count.fetch_add(1, Ordering::SeqCst);
        let _ = events.send(DriverEvent::NativeSessionBound {
            native_session_id: native_session_id.clone(),
        });
        let sess = Arc::new(FakeSession {
            native_id: native_session_id,
            events,
            require_approval: self.require_approval,
            crash_on_turn: self.crash_on_turn,
            approval_gate: Arc::new(Notify::new()),
            last_decision: Arc::new(Mutex::new(None)),
            cancelled: Arc::new(Mutex::new(false)),
        });
        Box::pin(async move { Ok(sess as Arc<dyn DriverSession>) })
    }
}

impl DriverSession for FakeSession
{
    fn native_session_id(&self) -> Option<String>
    {
        Some(self.native_id.clone())
    }

    fn send_turn(&self, input: DriverTurnInput) -> BoxFuture<'_, Result<(), DriverError>>
    {
        let events = self.events.clone();
        let require_approval = self.require_approval;
        let crash = self.crash_on_turn;
        let gate = self.approval_gate.clone();
        let decision_slot = self.last_decision.clone();
        let cancelled = self.cancelled.clone();

        Box::pin(async move {
            if crash {
                let _ = events.send(DriverEvent::ProcessCrashed { reason: "simulated crash".into() });
                return Ok(());
            }
            let _ = events.send(DriverEvent::TextDelta {
                turn_id: input.turn_id.clone(),
                item_id: "r-1".into(),
                is_reasoning: true,
                delta: "Thinking...".into(),
            });
            let _ = events.send(DriverEvent::SubagentStarted {
                subagent_id: "sub-1".into(),
                role: "Researcher".into(),
            });
            let _ = events.send(DriverEvent::SubagentCompleted {
                subagent_id: "sub-1".into(),
                summary: "Done".into(),
            });

            if require_approval {
                let approval_id = format!("apr-{}", input.turn_id);
                let _ = events.send(DriverEvent::ApprovalRequested {
                    turn_id: input.turn_id.clone(),
                    item: CanonicalTimelineItem::ApprovalRequest {
                        id: approval_id.clone(),
                        approval_id,
                        scope: "command".into(),
                        title: "Run echo hi".into(),
                        command_or_diff: "echo hi".into(),
                        options: vec![
                            ApprovalOption {
                                option_id: "allow".into(),
                                label: "Allow".into(),
                                kind: ApprovalOptionKind::AllowOnce,
                            },
                            ApprovalOption {
                                option_id: "deny".into(),
                                label: "Deny".into(),
                                kind: ApprovalOptionKind::DenyOnce,
                            },
                        ],
                        resolution: None,
                    },
                });
                gate.notified().await;
            }

            if *cancelled.lock().unwrap() {
                let _ = events.send(DriverEvent::TurnCompleted {
                    turn_id: input.turn_id,
                    status: TurnStatus::Cancelled,
                    error: None,
                });
                return Ok(());
            }

            let decision_note = decision_slot.lock().unwrap().as_ref().map(|d| d.option_id.clone()).unwrap_or_else(|| "auto".into());
            let _ = events.send(DriverEvent::TextDelta {
                turn_id: input.turn_id.clone(),
                item_id: "m-1".into(),
                is_reasoning: false,
                delta: format!("Reply ({decision_note}): {}", input.text),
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
        *self.cancelled.lock().unwrap() = true;
        self.approval_gate.notify_one();
        Box::pin(async { Ok(()) })
    }

    fn respond_approval(&self, _approval_id: &str, decision: ApprovalDecision) -> BoxFuture<'_, Result<(), DriverError>>
    {
        *self.last_decision.lock().unwrap() = Some(decision);
        self.approval_gate.notify_one();
        Box::pin(async { Ok(()) })
    }

    fn close(&self) -> BoxFuture<'_, Result<(), DriverError>>
    {
        Box::pin(async { Ok(()) })
    }
}
