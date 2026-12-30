#[allow(dead_code)]
mod common;

use std::collections::HashMap;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use akmux_daemon::drivers::{AgentDriver, BoxFuture, DriverError, DriverEvent, DriverSession, DriverStartRequest, DriverTurnInput, McpHttpEndpoint};
use akmux_daemon::engine::DaemonEngine;
use akmux_daemon::history::NativeHistoryRoots;
use akmux_daemon::mcp::workspace_mcp::WorkspaceInspectionMcpServer;
use akmux_daemon::mcp::LocalMcpHttpServer;
use akmux_daemon::scheduler::FakeClock;
use akmux_protocol::*;
use chrono::{Duration as ChronoDuration, TimeZone, Utc};
use common::wait_until;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, Notify};

type SandboxPolicyLog = Arc<Mutex<Vec<(Option<String>, Option<String>)>>>;

struct EchoAgentDriver
{
    agent: AgentKind,
    fail_keyword: Option<String>,
    received_prompts: Arc<Mutex<Vec<String>>>,
    received_mcps: Arc<Mutex<Vec<McpHttpEndpoint>>>,
    received_sandboxes: SandboxPolicyLog,
    gate_first_turn: Option<Arc<Notify>>,
}

struct EchoSession
{
    agent: AgentKind,
    events: mpsc::UnboundedSender<DriverEvent>,
    fail_keyword: Option<String>,
    received_prompts: Arc<Mutex<Vec<String>>>,
    gate_first_turn: Option<Arc<Notify>>,
}

impl AgentDriver for EchoAgentDriver
{
    fn agent(&self) -> AgentKind
    {
        self.agent
    }

    fn start_session(&self, req: DriverStartRequest, events: mpsc::UnboundedSender<DriverEvent>) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
    {
        self.received_mcps.lock().unwrap().extend(req.mcp_endpoints);
        self.received_sandboxes.lock().unwrap().push((req.sandbox_mode, req.approval_policy));
        let sess = Arc::new(EchoSession {
            agent: self.agent,
            events,
            fail_keyword: self.fail_keyword.clone(),
            received_prompts: self.received_prompts.clone(),
            gate_first_turn: self.gate_first_turn.clone(),
        });
        Box::pin(async move { Ok(sess as Arc<dyn DriverSession>) })
    }

    fn resume_session(
        &self,
        _native_session_id: String,
        req: DriverStartRequest,
        events: mpsc::UnboundedSender<DriverEvent>,
    ) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
    {
        self.start_session(req, events)
    }
}

impl DriverSession for EchoSession
{
    fn native_session_id(&self) -> Option<String>
    {
        Some(format!("echo-{}", self.agent.key()))
    }

    fn send_turn(&self, input: DriverTurnInput) -> BoxFuture<'_, Result<(), DriverError>>
    {
        self.received_prompts.lock().unwrap().push(input.text.clone());
        let events = self.events.clone();
        let agent_name = self.agent.display_name().to_owned();
        let fail = self.fail_keyword.as_ref().is_some_and(|kw| input.text.contains(kw));
        let gate = self.gate_first_turn.clone();

        Box::pin(async move {
            if let Some(notify) = gate {
                notify.notified().await;
            }
            if fail {
                let _ = events.send(DriverEvent::TurnCompleted {
                    turn_id: input.turn_id,
                    status: TurnStatus::Failed,
                    error: Some("simulated stage failure".into()),
                });
                return Ok(());
            }
            let _ = events.send(DriverEvent::TextDelta {
                turn_id: input.turn_id.clone(),
                item_id: format!("m-{}", input.turn_id),
                is_reasoning: false,
                delta: format!("[{agent_name}]: {}", input.text),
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

fn init_git_repo(path: &std::path::Path)
{
    std::fs::create_dir_all(path).unwrap();
    for args in [
        vec!["init", "-b", "main"],
        vec!["config", "user.email", "ci@akmux.dev"],
        vec!["config", "user.name", "CI"],
        vec!["config", "core.autocrlf", "false"],
    ] {
        assert!(Command::new("git").args(args).current_dir(path).status().unwrap().success());
    }
    std::fs::write(path.join("README.md"), "# Repo\n").unwrap();
    assert!(Command::new("git").args(["add", "."]).current_dir(path).status().unwrap().success());
    assert!(Command::new("git").args(["commit", "-m", "init"]).current_dir(path).status().unwrap().success());
}

#[tokio::test]
async fn git_discard_outside_registered_project_is_unauthorized()
{
    let dir = tempfile::tempdir().unwrap();
    let repo_dir = dir.path().join("repo");
    init_git_repo(&repo_dir);

    let engine = DaemonEngine::with_drivers_for_test(
        "local",
        dir.path().join("sessions"),
        NativeHistoryRoots {
            codex_home: dir.path().join(".codex"),
            agy_home: dir.path().join(".agy"),
            pi_home: dir.path().join(".pi/agent"),
        },
        None,
        HashMap::new(),
    );

    let unauth = engine
        .handle_rpc(RpcRequest::GitDiscardFile(GitPathParams {
            cwd: dir.path().to_string_lossy().into_owned(),
            path: "anything.txt".into(),
        }))
        .await
        .unwrap_err();
    assert_eq!(unauth.code, RpcErrorCode::Unauthorized);
}

#[tokio::test]
async fn scheduler_fake_clock_thread_bound_rollover_orphan_pause_and_mcp_attachment()
{
    let dir = tempfile::tempdir().unwrap();
    let start_time = Utc.with_ymd_and_hms(2026, 3, 1, 17, 59, 0).unwrap();
    let clock = FakeClock::new(start_time);

    let prompts = Arc::new(Mutex::new(Vec::new()));
    let mcps = Arc::new(Mutex::new(Vec::new()));
    let sandboxes = Arc::new(Mutex::new(Vec::new()));
    let mut drivers: HashMap<AgentKind, Arc<dyn AgentDriver>> = HashMap::new();
    drivers.insert(
        AgentKind::Codex,
        Arc::new(EchoAgentDriver {
            agent: AgentKind::Codex,
            fail_keyword: None,
            received_prompts: prompts.clone(),
            received_mcps: mcps.clone(),
            received_sandboxes: sandboxes.clone(),
            gate_first_turn: None,
        }),
    );

    let engine = DaemonEngine::with_test_harness(
        "local",
        dir.path().join("sessions"),
        NativeHistoryRoots {
            codex_home: dir.path().join(".codex"),
            agy_home: dir.path().join(".agy"),
            pi_home: dir.path().join(".pi/agent"),
        },
        None,
        drivers,
        Arc::new(clock.clone()),
    );

    // Create dedicated "Daily Report" thread and add an ad-hoc user note
    let thr = match engine
        .handle_rpc(RpcRequest::CreateThread(Box::new(CreateThreadParams {
            agent: AgentKind::Codex,
            title: Some("Daily Report".into()),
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
            thread_id: thr.summary.id.clone(),
            text: "Manual note: shipped Phase 2 Worktree manager".into(),
            attachment_ids: vec![],
            browser_annotations: vec![],
            model: None,
            reasoning_effort: None,
            permission_mode: None,
            immediate: false,
        })))
        .await
        .unwrap();
    wait_until(
        Duration::from_secs(5),
        || async {
            engine
                .storage()
                .get_thread(&thr.summary.id)
                .ok()
                .flatten()
                .filter(|t| t.turns.first().is_some_and(|turn| turn.status == TurnStatus::Completed))
        },
        "manual note turn completion",
    )
    .await;

    // Attach Thread-Bound daily schedule (18:00 UTC) with Workspace Inspection MCP enabled & PeriodicRollover(max_turns=2)
    let task = ScheduledTask {
        id: "sched-daily".into(),
        title: "18:00 Daily Summary".into(),
        prompt_or_goal: "Combine manual notes with all today's sessions".into(),
        agent: AgentKind::Codex,
        model: None,
        reasoning_effort: None,
        recurrence: ScheduleRecurrence::Daily { hour: 18, minute: 0 },
        repeat_enabled: true,
        timezone: "UTC".into(),
        start_at: None,
        end_at: None,
        enabled: true,
        paused_reason: None,
        target: ScheduleExecutionTarget::ThreadBound {
            thread_id: thr.summary.id.clone(),
            rollover: ContextRolloverPolicy::PeriodicRollover { max_turns: 2 },
        },
        concurrency: ConcurrencyPolicy::Queue,
        missed_run: MissedRunPolicy::RunOnceOnWake,
        unattended: UnattendedPolicy::ReadOnly,
        notification_policy: ScheduleNotificationPolicy::Important,
        max_duration_secs: 60,
        workspace_inspection: WorkspaceInspectionScope {
            enabled: true,
            lookback_hours: 24,
            project_ids: vec![],
            group_ids: vec![],
        },
        enable_browser_mcp: false,
        next_run_at: None,
        last_run_at: None,
        created_at: start_time.to_rfc3339(),
        updated_at: start_time.to_rfc3339(),
    };
    engine.handle_rpc(RpcRequest::SaveScheduledTask { task: Box::new(task) }).await.unwrap();

    // Before 18:00 -> 0 fired
    assert_eq!(engine.tick_scheduler().await.unwrap(), 0);

    // Advance 2 minutes to 18:01 -> fires ONCE on bound thread!
    clock.advance(ChronoDuration::minutes(2));
    assert_eq!(engine.tick_scheduler().await.unwrap(), 1);

    let updated_thr = wait_until(
        Duration::from_secs(5),
        || async {
            engine
                .storage()
                .get_thread(&thr.summary.id)
                .ok()
                .flatten()
                .filter(|t| t.turns.len() == 2 && t.turns[1].status == TurnStatus::Completed)
        },
        "scheduled turn completion on bound thread",
    )
    .await;
    // Contains both the manual ad-hoc note turn AND the scheduled summary turn!
    assert_eq!(updated_thr.turns.len(), 2);

    // Simulate sleeping across 5 days -> RunOnceOnWake fires AT MOST ONCE AND triggers PeriodicRollover (since turns == 2)!
    clock.advance(ChronoDuration::days(5));
    assert_eq!(engine.tick_scheduler().await.unwrap(), 1);

    // Verify task target rolled over cleanly to a new thread ID and started the rolled-over session!
    let rolled_tid = wait_until(
        Duration::from_secs(5),
        || async {
            let tasks = engine.storage().list_scheduled_tasks().ok()?;
            let tid = match &tasks.first()?.target {
                ScheduleExecutionTarget::ThreadBound { thread_id, .. } => thread_id.clone(),
                _ => return None,
            };
            let has_mcp = !mcps.lock().unwrap().is_empty();
            let has_sb = sandboxes
                .lock()
                .unwrap()
                .iter()
                .any(|(sb, ap)| sb.as_deref() == Some("read-only") && ap.as_deref() == Some("never"));
            (tid != thr.summary.id && has_mcp && has_sb).then_some(tid)
        },
        "scheduled task periodic rollover and sandbox/MCP session start",
    )
    .await;
    assert_ne!(rolled_tid, thr.summary.id);
    // And second tick right away does NOT re-fire (no avalanche catch-up!)
    assert_eq!(engine.tick_scheduler().await.unwrap(), 0);

    // Verify rolled-over session received BOTH ReadOnly sandbox enforcement AND Workspace MCP with Bearer token!
    assert!(sandboxes
        .lock()
        .unwrap()
        .iter()
        .any(|(sb, ap)| sb.as_deref() == Some("read-only") && ap.as_deref() == Some("never")));
    assert!(mcps.lock().unwrap().iter().any(|ep| !ep.bearer_token.is_empty()));

    // Deleting the rolled-over bound thread auto-pauses the schedule & flags Automations Inbox!
    engine
        .handle_rpc(RpcRequest::DeleteThread(DeleteThreadParams {
            thread_id: rolled_tid,
            delete_native: false,
        }))
        .await
        .unwrap();
    let paused_task = engine.storage().list_scheduled_tasks().unwrap().into_iter().next().unwrap();
    assert!(!paused_task.enabled);
    assert!(paused_task.paused_reason.is_some());

    let inbox = match engine.handle_rpc(RpcRequest::ListAutomationInbox).await.unwrap() {
        RpcResponse::AutomationInbox(items) => items,
        other => panic!("unexpected: {other:?}"),
    };
    assert!(inbox.iter().any(|i| i.kind == AutomationInboxKind::ScheduledTaskPaused && i.needs_attention));
}

#[tokio::test]
async fn local_http_mcp_server_enforces_bearer_token_and_serves_workspace_tools()
{
    let storage = akmux_daemon::storage::DaemonStorage::open_in_memory().unwrap();
    let handler = Arc::new(WorkspaceInspectionMcpServer::new(
        "local",
        storage,
        WorkspaceInspectionScope {
            enabled: true,
            lookback_hours: 24,
            project_ids: vec![],
            group_ids: vec![],
        },
    ));
    let server = LocalMcpHttpServer::start(handler).await.unwrap();
    let parsed = url::Url::parse(server.url()).unwrap();
    assert_eq!(parsed.host_str(), Some("127.0.0.1"));
    let port = parsed.port().unwrap();

    // 1. Missing Authorization header -> 401 Unauthorized
    let mut s1 = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
    let req1 = format!("POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    s1.write_all(req1.as_bytes()).await.unwrap();
    let mut resp1 = String::new();
    s1.read_to_string(&mut resp1).await.unwrap();
    assert!(resp1.starts_with("HTTP/1.1 401"));

    // 2. Valid Bearer token sent across TWO fragmented TCP writes -> 200 OK with 3 read-only tools!
    let mut s2 = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let head2 = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n",
        server.bearer_token(),
        body.len()
    );
    s2.write_all(head2.as_bytes()).await.unwrap();
    s2.flush().await.unwrap();
    tokio::time::sleep(Duration::from_millis(10)).await;
    s2.write_all(body.as_bytes()).await.unwrap();
    let mut resp2 = String::new();
    s2.read_to_string(&mut resp2).await.unwrap();
    assert!(resp2.starts_with("HTTP/1.1 200"));
    assert!(resp2.contains("akmux_list_threads"));
    assert!(resp2.contains("akmux_get_thread_summary"));
    assert!(resp2.contains("akmux_list_project_activity"));
}
