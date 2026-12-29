//! RPC handlers for Turns, Approvals, and Attachment Staging.

use std::sync::Arc;

use akmux_protocol::*;

use super::super::{map_storage_err, DaemonEngine};
use crate::drivers::DriverTurnInput;
use crate::storage::now_rfc3339;

impl DaemonEngine
{
    pub(super) async fn handle_turns_rpc(self: &Arc<Self>, req: RpcRequest) -> Result<RpcResponse, RpcError>
    {
        match req {
            RpcRequest::SendTurn(params) => {
                let SendTurnParams {
                    thread_id,
                    text,
                    attachment_ids,
                    browser_annotations,
                    model,
                    reasoning_effort,
                    permission_mode,
                } = *params;
                if let Some(perm) = permission_mode {
                    let _ = self.storage.set_thread_permission_mode(&thread_id, perm);
                }
                let thread = self
                    .storage
                    .get_thread(&thread_id)
                    .map_err(map_storage_err)?
                    .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("thread {thread_id}")))?;
                self.require_agent_enabled(thread.summary.agent)?;
                let resolved_model = model.clone().or(thread.model.clone());
                let resolved_effort = reasoning_effort.clone().or(thread.reasoning_effort.clone());
                let is_global_model = self.agents.get(thread.summary.agent).is_some_and(|a| a.descriptor().model_scope == AgentModelScope::Global);
                if (model.is_some() || reasoning_effort.is_some()) && !is_global_model {
                    let _ = self.storage.set_thread_model_exact(&thread_id, resolved_model.as_deref(), resolved_effort.as_deref());
                }
                let turn_id = format!("turn-{}", uuid::Uuid::new_v4());
                let attachments = self.attachments.resolve_attachments(&thread_id, &attachment_ids);
                let effective_perm = permission_mode.unwrap_or(thread.permission_mode);
                let unattended = self.thread_mcp_policies.lock().ok().and_then(|m| m.get(&thread_id).and_then(|p| p.unattended_policy));
                let (approval_policy, sandbox_mode) = self.agents.resolve_permission_policy(thread.summary.agent, effective_perm, unattended);

                let input = DriverTurnInput {
                    turn_id: turn_id.clone(),
                    text,
                    display_text: None,
                    parent_turn_id: None,
                    branch_id: None,
                    attachments,
                    browser_annotations,
                    model: resolved_model,
                    reasoning_effort: resolved_effort,
                    permission_mode: effective_perm,
                    approval_policy,
                    sandbox_mode,
                };

                let (immediate, queued_position, queued_snapshot) = {
                    let mut live = self.live_threads.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "live lock poisoned"))?;
                    let entry = live.entry(thread_id.clone()).or_default();
                    let (imm, pos) = entry.queue.enqueue(input);
                    let snap = if imm.is_none() { Some(entry.queue.queued_previews()) } else { None };
                    (imm, pos, snap)
                };

                if let Some(queued_turns) = queued_snapshot {
                    self.events.publish(RpcEvent::ThreadQueueUpdated {
                        thread_id: thread_id.clone(),
                        queued_turns,
                    });
                }

                if let Some(turn_input) = immediate {
                    if let Err(err) = self.try_start_turn_once(&thread_id, turn_input).await {
                        if let Some(next) = self.handle_turn_finished(&thread_id, &turn_id, TurnStatus::Failed, Some(err.message.clone())).await {
                            let engine_clone = self.clone();
                            let tid_clone = thread_id.clone();
                            tokio::spawn(async move {
                                engine_clone.advance_queued_turns(tid_clone, next).await;
                            });
                        }
                        return Err(err);
                    }
                }
                Ok(RpcResponse::TurnQueued {
                    thread_id,
                    turn_id,
                    queued_position,
                })
            }
            RpcRequest::RecallQueuedTurn { thread_id, turn_id } => {
                let (recalled, queued_turns) = {
                    let mut live = self.live_threads.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "live lock poisoned"))?;
                    match live.get_mut(&thread_id) {
                        Some(st) => {
                            let popped = match turn_id.as_deref() {
                                Some(tid) => st.queue.remove_queued(tid),
                                None => st.queue.pop_last_queued(),
                            };
                            let preview = popped.map(|q| QueuedTurnPreview {
                                turn_id: q.turn_id,
                                text: q.text,
                                attachments: q.attachments,
                                browser_annotations: q.browser_annotations,
                            });
                            (preview, st.queue.queued_previews())
                        }
                        None => (None, Vec::new()),
                    }
                };
                if recalled.is_some() {
                    self.events.publish(RpcEvent::ThreadQueueUpdated {
                        thread_id: thread_id.clone(),
                        queued_turns: queued_turns.clone(),
                    });
                }
                Ok(RpcResponse::QueuedTurnRecalled {
                    thread_id,
                    recalled,
                    queued_turns,
                })
            }
            RpcRequest::CancelTurn { thread_id } => {
                let (session, active_turn_id) = {
                    let live = self.live_threads.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "live lock poisoned"))?;
                    match live.get(&thread_id) {
                        Some(st) => (st.session.clone(), st.queue.active_turn_id().map(ToOwned::to_owned)),
                        None => (None, None),
                    }
                };
                if let (Some(sess), Some(tid)) = (session, active_turn_id) {
                    sess.cancel_turn(&tid).await.map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
                }
                Ok(RpcResponse::Ok)
            }
            RpcRequest::RespondApproval(RespondApprovalParams { thread_id, approval_id, decision }) => {
                let (session, new_attention, updated_turn, resolved_item) = {
                    let mut live = self.live_threads.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "live lock poisoned"))?;
                    let st = live
                        .get_mut(&thread_id)
                        .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("live thread {thread_id}")))?;
                    let att = st
                        .attention
                        .resolve_approval(&approval_id)
                        .map_err(|e| RpcError::new(RpcErrorCode::Conflict, e.to_string()))?;
                    let mut out_item = None;
                    if let Some(turn) = &mut st.active_turn {
                        if turn.status == TurnStatus::WaitingApproval && att != AttentionState::Interaction {
                            turn.status = TurnStatus::Running;
                        }
                        for item in &mut turn.items {
                            if let CanonicalTimelineItem::ApprovalRequest { approval_id: aid, resolution, .. } = item {
                                if aid == &approval_id {
                                    *resolution = Some(ApprovalResolution {
                                        option_id: decision.option_id.clone(),
                                        resolved_at: now_rfc3339(),
                                        resolved_by: Some("user".into()),
                                        note: decision.note.clone(),
                                    });
                                    out_item = Some((turn.id.clone(), item.clone()));
                                }
                            }
                        }
                    }
                    (st.session.clone(), att, st.active_turn.clone(), out_item)
                };
                if let Some(turn) = updated_turn {
                    let _ = self.storage.save_turn(&thread_id, &turn);
                }
                if let Some((turn_id, item)) = resolved_item {
                    self.events.publish(RpcEvent::TimelineItemUpserted {
                        thread_id: thread_id.clone(),
                        turn_id,
                        item,
                    });
                }
                if let Some(sess) = session {
                    sess.respond_approval(&approval_id, decision)
                        .await
                        .map_err(|e| RpcError::new(RpcErrorCode::Conflict, e.to_string()))?;
                }
                self.events.publish(RpcEvent::AttentionChanged {
                    thread_id,
                    attention: new_attention,
                });
                Ok(RpcResponse::Ok)
            }
            RpcRequest::RespondQuestion(RespondQuestionParams {
                thread_id,
                question_request_id,
                response,
            }) => {
                let (session, new_attention, updated_turn, resolved_item) = {
                    let mut live = self.live_threads.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "live lock poisoned"))?;
                    let st = live
                        .get_mut(&thread_id)
                        .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("live thread {thread_id}")))?;
                    let att = st
                        .attention
                        .resolve_approval(&question_request_id)
                        .map_err(|e| RpcError::new(RpcErrorCode::Conflict, e.to_string()))?;
                    let mut out_item = None;
                    if let Some(turn) = &mut st.active_turn {
                        if turn.status == TurnStatus::WaitingApproval && att != AttentionState::Interaction {
                            turn.status = TurnStatus::Running;
                        }
                        for item in &mut turn.items {
                            if let CanonicalTimelineItem::UserQuestionRequest {
                                question_request_id: qid,
                                resolution,
                                ..
                            } = item
                            {
                                if qid == &question_request_id {
                                    *resolution = Some(QuestionResolution {
                                        answers: response.answers.clone(),
                                        cancelled: response.cancelled,
                                        resolved_at: now_rfc3339(),
                                        resolved_by: Some("user".into()),
                                    });
                                    out_item = Some((turn.id.clone(), item.clone()));
                                }
                            }
                        }
                    }
                    (st.session.clone(), att, st.active_turn.clone(), out_item)
                };
                if let Some(turn) = updated_turn {
                    let _ = self.storage.save_turn(&thread_id, &turn);
                }
                if let Some((turn_id, item)) = resolved_item {
                    self.events.publish(RpcEvent::TimelineItemUpserted {
                        thread_id: thread_id.clone(),
                        turn_id,
                        item,
                    });
                }
                if let Some(sess) = session {
                    sess.respond_question(&question_request_id, response)
                        .await
                        .map_err(|e| RpcError::new(RpcErrorCode::Conflict, e.to_string()))?;
                }
                self.events.publish(RpcEvent::AttentionChanged {
                    thread_id,
                    attention: new_attention,
                });
                Ok(RpcResponse::Ok)
            }
            RpcRequest::StageAttachmentChunk(params) => {
                let StageAttachmentChunkParams {
                    thread_id,
                    attachment_id,
                    file_name,
                    mime_type,
                    total_bytes,
                    offset,
                    data_base64,
                    final_chunk,
                } = *params;
                let res = self
                    .attachments
                    .stage_chunk(&thread_id, &attachment_id, &file_name, &mime_type, total_bytes, offset, &data_base64, final_chunk)
                    .map_err(|e| RpcError::new(RpcErrorCode::InvalidRequest, e.to_string()))?;
                match res {
                    Some(att) => Ok(RpcResponse::AttachmentStaged(att)),
                    None => Ok(RpcResponse::Ok),
                }
            }
            _ => unreachable!("routed exclusively from handle_rpc_inner"),
        }
    }
}
