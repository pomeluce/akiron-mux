#[allow(dead_code)]
mod common;

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use akmux_daemon::drivers::{AgentDriver, BoxFuture, DriverError, DriverEvent, DriverSession, DriverStartRequest, DriverTurnInput};
use akmux_daemon::engine::DaemonEngine;
use akmux_daemon::history::NativeHistoryRoots;
use akmux_protocol::*;
use tokio::sync::mpsc;

use common::wait_until;

struct PiDiskWritingDriver
{
    pi_sessions_dir: std::path::PathBuf,
    seq: Arc<AtomicUsize>,
}

struct PiDiskWritingSession
{
    sid: String,
    events: mpsc::UnboundedSender<DriverEvent>,
}

impl AgentDriver for PiDiskWritingDriver
{
    fn agent(&self) -> AgentKind
    {
        AgentKind::Pi
    }

    fn start_session(&self, req: DriverStartRequest, events: mpsc::UnboundedSender<DriverEvent>) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
    {
        let n = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
        let sid = format!("pi-br-{n}");
        std::fs::create_dir_all(&self.pi_sessions_dir).unwrap();
        let file = self.pi_sessions_dir.join(format!("2026-12-29_{sid}.jsonl"));
        let cwd_json = serde_json::to_string(&req.cwd).unwrap();
        std::fs::write(
            &file,
            format!(
                "{{\"type\":\"session\",\"version\":3,\"id\":\"{sid}\",\"timestamp\":\"2026-12-29T00:00:00Z\",\"cwd\":{cwd_json}}}\n\
                 {{\"type\":\"message\",\"id\":\"m1\",\"parentId\":null,\"timestamp\":\"2026-12-29T00:00:01Z\",\"message\":{{\"role\":\"user\",\"content\":\"Prompt {n}\"}}}}\n"
            ),
        )
        .unwrap();
        let _ = events.send(DriverEvent::NativeSessionBound { native_session_id: sid.clone() });
        let sess = Arc::new(PiDiskWritingSession { sid, events });
        Box::pin(async move { Ok(sess as Arc<dyn DriverSession>) })
    }

    fn resume_session(
        &self,
        native_session_id: String,
        _req: DriverStartRequest,
        events: mpsc::UnboundedSender<DriverEvent>,
    ) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
    {
        let sess = Arc::new(PiDiskWritingSession { sid: native_session_id, events });
        Box::pin(async move { Ok(sess as Arc<dyn DriverSession>) })
    }
}

impl DriverSession for PiDiskWritingSession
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
            let _ = events.send(DriverEvent::ItemUpserted {
                turn_id: input.turn_id.clone(),
                item: CanonicalTimelineItem::AssistantMarkdown {
                    id: format!("a-{}", input.turn_id),
                    markdown: format!("Reply {sid}"),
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

#[tokio::test]
async fn deleting_branched_thread_permanently_deletes_every_branch_native_session_with_zero_resurrection()
{
    let dir = tempfile::tempdir().unwrap();
    let pi_home = dir.path().join(".pi/agent");
    let pi_sessions_dir = pi_home.join("sessions/--test--");
    let mut drivers: HashMap<AgentKind, Arc<dyn AgentDriver>> = HashMap::new();
    drivers.insert(
        AgentKind::Pi,
        Arc::new(PiDiskWritingDriver {
            pi_sessions_dir: pi_sessions_dir.clone(),
            seq: Arc::new(AtomicUsize::new(0)),
        }),
    );

    let engine = DaemonEngine::with_drivers_for_test(
        "local",
        dir.path().join("sessions"),
        NativeHistoryRoots {
            codex_home: dir.path().join(".codex"),
            agy_home: dir.path().join(".agy"),
            pi_home,
        },
        None,
        drivers,
    );

    let created = match engine
        .handle_rpc(RpcRequest::CreateThread(Box::new(CreateThreadParams {
            agent: AgentKind::Pi,
            title: Some("Multi-branch delete test".into()),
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
    let tid = created.summary.id;

    // Branch 1 -> creates `2026-12-29_pi-br-1.jsonl`
    let t1_id = match engine
        .handle_rpc(RpcRequest::SendTurn(Box::new(SendTurnParams {
            thread_id: tid.clone(),
            text: "Branch 1".into(),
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
        "branch 1 complete",
    )
    .await;

    // Branch 2 & Branch 3 -> create `pi-br-2.jsonl` and `pi-br-3.jsonl`
    for label in ["Branch 2", "Branch 3"] {
        let br = match engine
            .handle_rpc(RpcRequest::EditAndResendTurn(Box::new(EditAndResendTurnParams {
                thread_id: tid.clone(),
                target_turn_id: t1_id.clone(),
                text: label.into(),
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
        let new_tid = br.turns[0].id.clone();
        wait_until(
            Duration::from_secs(5),
            || async {
                match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await {
                    Ok(RpcResponse::Thread(t)) => t
                        .turns
                        .iter()
                        .find(|tr| tr.id == new_tid)
                        .is_some_and(|tr| tr.status == TurnStatus::Completed)
                        .then_some(()),
                    _ => None,
                }
            },
            "edited branch complete",
        )
        .await;
    }

    let f1 = pi_sessions_dir.join("2026-12-29_pi-br-1.jsonl");
    let f2 = pi_sessions_dir.join("2026-12-29_pi-br-2.jsonl");
    let f3 = pi_sessions_dir.join("2026-12-29_pi-br-3.jsonl");
    assert!(f1.is_file() && f2.is_file() && f3.is_file(), "all 3 branch native files must exist before delete");

    // Permanently delete the conversation -> MUST delete ALL 3 native branch files on disk!
    engine
        .handle_rpc(RpcRequest::DeleteThread(DeleteThreadParams {
            thread_id: tid,
            delete_native: true,
        }))
        .await
        .unwrap();

    assert!(!f1.exists(), "branch 1 native file must be deleted");
    assert!(!f2.exists(), "branch 2 native file must be deleted");
    assert!(!f3.exists(), "branch 3 native file must be deleted");

    // Rescanning native history must resurrect ZERO scattered branches!
    let after_scan = match engine.handle_rpc(RpcRequest::ScanNativeHistory).await.unwrap() {
        RpcResponse::Threads(list) => list,
        other => panic!("unexpected: {other:?}"),
    };
    assert!(after_scan.is_empty(), "no deleted branch may reappear after scan: {after_scan:?}");
}
