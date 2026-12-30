#[allow(dead_code)]
mod common;

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use akmux_daemon::drivers::{AgentDriver, BoxFuture, DriverError, DriverEvent, DriverSession, DriverStartRequest, DriverTurnInput};
use akmux_daemon::engine::DaemonEngine;
use akmux_daemon::history::NativeHistoryRoots;
use akmux_protocol::*;
use common::wait_until;
use tokio::sync::mpsc;

struct FlakyStartDriver
{
    fail_first: Arc<std::sync::atomic::AtomicBool>,
    seen_attachments: Arc<Mutex<Vec<AttachmentRef>>>,
    session_closed: Arc<std::sync::atomic::AtomicBool>,
}

impl AgentDriver for FlakyStartDriver
{
    fn agent(&self) -> AgentKind
    {
        AgentKind::Codex
    }

    fn start_session(&self, _req: DriverStartRequest, events: mpsc::UnboundedSender<DriverEvent>) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
    {
        let should_fail = self.fail_first.swap(false, Ordering::SeqCst);
        let seen = self.seen_attachments.clone();
        let closed = self.session_closed.clone();
        Box::pin(async move {
            if should_fail {
                return Err(DriverError::Io("transient spawn error".into()));
            }
            Ok(Arc::new(RecordingSession { events, seen, closed }) as Arc<dyn DriverSession>)
        })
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

struct RecordingSession
{
    events: mpsc::UnboundedSender<DriverEvent>,
    seen: Arc<Mutex<Vec<AttachmentRef>>>,
    closed: Arc<std::sync::atomic::AtomicBool>,
}

impl DriverSession for RecordingSession
{
    fn native_session_id(&self) -> Option<String>
    {
        Some("rec-1".into())
    }

    fn send_turn(&self, input: DriverTurnInput) -> BoxFuture<'_, Result<(), DriverError>>
    {
        self.seen.lock().unwrap().extend(input.attachments);
        let events = self.events.clone();
        Box::pin(async move {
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
        self.closed.store(true, Ordering::SeqCst);
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn failed_session_start_rolls_back_turn_queue_and_staged_attachments_resolve_to_driver()
{
    use base64::Engine;

    let dir = tempfile::tempdir().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let session_closed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut drivers: HashMap<AgentKind, Arc<dyn AgentDriver>> = HashMap::new();
    drivers.insert(
        AgentKind::Codex,
        Arc::new(FlakyStartDriver {
            fail_first: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            seen_attachments: seen.clone(),
            session_closed: session_closed.clone(),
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
            title: Some("Recovery test".into()),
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

    // First send fails on start_session; queue MUST roll back so next turn runs immediately!
    assert!(engine
        .handle_rpc(RpcRequest::SendTurn(Box::new(SendTurnParams {
            thread_id: thread.summary.id.clone(),
            text: "First attempt".into(),
            attachment_ids: vec![],
            browser_annotations: vec![],
            model: None,
            reasoning_effort: None,
            permission_mode: None,
            immediate: false,
        })))
        .await
        .is_err());

    // Stage an attachment and send a second turn; queue must NOT be wedged and attachment must resolve!
    let data = b"design notes";
    engine
        .handle_rpc(RpcRequest::StageAttachmentChunk(Box::new(StageAttachmentChunkParams {
            thread_id: thread.summary.id.clone(),
            attachment_id: "att-design".into(),
            file_name: "design.md".into(),
            mime_type: "text/markdown".into(),
            total_bytes: data.len() as u64,
            offset: 0,
            data_base64: base64::engine::general_purpose::STANDARD.encode(data),
            final_chunk: true,
        })))
        .await
        .unwrap();

    let queued = engine
        .handle_rpc(RpcRequest::SendTurn(Box::new(SendTurnParams {
            thread_id: thread.summary.id.clone(),
            text: "Second attempt with attachment".into(),
            attachment_ids: vec!["att-design".into()],
            browser_annotations: vec![],
            model: None,
            reasoning_effort: None,
            permission_mode: None,
            immediate: false,
        })))
        .await
        .unwrap();
    match queued {
        RpcResponse::TurnQueued { queued_position, .. } => assert_eq!(queued_position, 0),
        other => panic!("unexpected: {other:?}"),
    }

    let recorded = wait_until(
        Duration::from_secs(5),
        || async {
            let guard = seen.lock().unwrap();
            if guard.len() == 1 {
                Some(guard.clone())
            } else {
                None
            }
        },
        "RecordingSession receiving staged attachment",
    )
    .await;
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].id, "att-design");
    assert_eq!(recorded[0].mime_type, "text/markdown");
    assert!(!recorded[0].sha256.is_empty());

    // Graceful daemon shutdown MUST close all live DriverSessions cleanly (`L1`).
    assert!(!session_closed.load(Ordering::SeqCst));
    engine.shutdown_gracefully().await;
    assert!(session_closed.load(Ordering::SeqCst));
}
