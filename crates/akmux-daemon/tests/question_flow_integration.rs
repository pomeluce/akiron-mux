//! Integration tests verifying interactive Question request -> WaitingApproval -> RespondQuestion
//! end-to-end through `DaemonEngine`.

#[allow(dead_code)]
mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use akmux_daemon::drivers::{AgentDriver, BoxFuture, DriverError, DriverEvent, DriverSession, DriverStartRequest, DriverTurnInput};
use akmux_daemon::engine::DaemonEngine;
use akmux_daemon::history::NativeHistoryRoots;
use akmux_protocol::*;
use common::wait_until;
use tokio::sync::{mpsc, Notify};

struct QuestionFakeDriver
{
    gate: Arc<Notify>,
    received: Arc<Mutex<Option<QuestionResponse>>>,
}

struct QuestionFakeSession
{
    events: mpsc::UnboundedSender<DriverEvent>,
    gate: Arc<Notify>,
    received: Arc<Mutex<Option<QuestionResponse>>>,
}

impl AgentDriver for QuestionFakeDriver
{
    fn agent(&self) -> AgentKind
    {
        AgentKind::Codex
    }

    fn start_session(&self, _req: DriverStartRequest, events: mpsc::UnboundedSender<DriverEvent>) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
    {
        let sess = Arc::new(QuestionFakeSession {
            events,
            gate: self.gate.clone(),
            received: self.received.clone(),
        });
        Box::pin(async move { Ok(sess as Arc<dyn DriverSession>) })
    }

    fn resume_session(&self, _id: String, req: DriverStartRequest, events: mpsc::UnboundedSender<DriverEvent>) -> BoxFuture<'_, Result<Arc<dyn DriverSession>, DriverError>>
    {
        self.start_session(req, events)
    }
}

impl DriverSession for QuestionFakeSession
{
    fn native_session_id(&self) -> Option<String>
    {
        Some("q-native-1".into())
    }

    fn send_turn(&self, input: DriverTurnInput) -> BoxFuture<'_, Result<(), DriverError>>
    {
        let events = self.events.clone();
        let gate = self.gate.clone();
        let received = self.received.clone();
        Box::pin(async move {
            let _ = events.send(DriverEvent::QuestionRequested {
                turn_id: input.turn_id.clone(),
                item: CanonicalTimelineItem::UserQuestionRequest {
                    id: "codex-q-1".into(),
                    question_request_id: "codex-q-1".into(),
                    title: "Storage".into(),
                    questions: vec![UserQuestionItem {
                        id: "db".into(),
                        header: "Storage".into(),
                        question: "Which database?".into(),
                        options: vec![
                            QuestionOption {
                                label: "SQLite".into(),
                                description: "Local".into(),
                            },
                            QuestionOption {
                                label: "Postgres".into(),
                                description: "Server".into(),
                            },
                        ],
                        is_multi_select: false,
                        allow_other: true,
                        is_secret: false,
                        placeholder: None,
                        prefill: None,
                    }],
                    resolution: None,
                },
            });
            gate.notified().await;
            let picked = received
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|r| r.answers.first())
                .and_then(|a| a.answers.first())
                .cloned()
                .unwrap_or_default();
            let _ = events.send(DriverEvent::TextDelta {
                turn_id: input.turn_id.clone(),
                item_id: "m-1".into(),
                is_reasoning: false,
                delta: format!("Using {picked}"),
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
        self.gate.notify_one();
        Box::pin(async { Ok(()) })
    }

    fn respond_approval(&self, approval_id: &str, _decision: ApprovalDecision) -> BoxFuture<'_, Result<(), DriverError>>
    {
        let id = approval_id.to_owned();
        Box::pin(async move { Err(DriverError::ApprovalConflict(id)) })
    }

    fn respond_question(&self, _question_request_id: &str, response: QuestionResponse) -> BoxFuture<'_, Result<(), DriverError>>
    {
        *self.received.lock().unwrap() = Some(response);
        self.gate.notify_one();
        Box::pin(async { Ok(()) })
    }

    fn close(&self) -> BoxFuture<'_, Result<(), DriverError>>
    {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn interactive_question_sets_interaction_attention_and_resumes_turn_after_answer()
{
    let dir = tempfile::tempdir().unwrap();
    let gate = Arc::new(Notify::new());
    let received = Arc::new(Mutex::new(None));
    let mut drivers: HashMap<AgentKind, Arc<dyn AgentDriver>> = HashMap::new();
    drivers.insert(
        AgentKind::Codex,
        Arc::new(QuestionFakeDriver {
            gate: gate.clone(),
            received: received.clone(),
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
            title: Some("Question Test".into()),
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

    engine
        .handle_rpc(RpcRequest::SendTurn(Box::new(SendTurnParams {
            thread_id: tid.clone(),
            text: "Build storage".into(),
            attachment_ids: vec![],
            browser_annotations: vec![],
            model: None,
            reasoning_effort: None,
            permission_mode: None,
            immediate: false,
        })))
        .await
        .unwrap();
    let waiting = wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.ok()? {
                RpcResponse::Thread(t) if t.summary.attention == AttentionState::Interaction => Some(*t),
                _ => None,
            }
        },
        "question Interaction attention",
    )
    .await;
    assert_eq!(waiting.summary.attention, AttentionState::Interaction);
    assert_eq!(waiting.summary.pending_interaction, Some(PendingInteractionKind::Question));
    assert_eq!(waiting.turns[0].status, TurnStatus::WaitingApproval);
    assert!(waiting.turns[0].items.iter().any(|it| matches!(
        it,
        CanonicalTimelineItem::UserQuestionRequest {
            question_request_id,
            resolution: None,
            ..
        } if question_request_id == "codex-q-1"
    )));

    engine
        .handle_rpc(RpcRequest::RespondQuestion(RespondQuestionParams {
            thread_id: tid.clone(),
            question_request_id: "codex-q-1".into(),
            response: QuestionResponse {
                answers: vec![QuestionAnswerEntry {
                    question_id: "db".into(),
                    answers: vec!["Postgres".into()],
                }],
                cancelled: false,
            },
        }))
        .await
        .unwrap();
    let done = wait_until(
        Duration::from_secs(5),
        || async {
            match engine.handle_rpc(RpcRequest::GetThread { thread_id: tid.clone() }).await.ok()? {
                RpcResponse::Thread(t) if t.turns.first().is_some_and(|turn| turn.status == TurnStatus::Completed) => Some(*t),
                _ => None,
            }
        },
        "question turn completion",
    )
    .await;
    assert_eq!(done.turns[0].status, TurnStatus::Completed);
    assert_eq!(done.summary.pending_interaction, None);
    assert_eq!(done.summary.attention, AttentionState::Completion);
    assert!(done.turns[0].items.iter().any(|it| matches!(
        it,
        CanonicalTimelineItem::UserQuestionRequest {
            resolution: Some(QuestionResolution { cancelled: false, .. }),
            ..
        }
    )));
    assert!(done.turns[0]
        .items
        .iter()
        .any(|it| matches!(it, CanonicalTimelineItem::AssistantMarkdown { markdown, .. } if markdown.contains("Using Postgres"))));
}
