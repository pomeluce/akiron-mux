//! RPC handlers for Turns, Approvals, and Attachment Staging.

use std::sync::Arc;
use std::time::Duration;

use akmux_protocol::*;

use super::super::{map_storage_err, DaemonEngine};
use crate::drivers::{DriverError, DriverSession, DriverTurnInput};
use crate::storage::now_rfc3339;

const INTERACTIVE_CANCEL_TIMEOUT: Duration = Duration::from_secs(5);
const INTERACTIVE_STEER_TIMEOUT: Duration = Duration::from_secs(5);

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
                    immediate: steer_now,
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

                let is_busy_now = self.live_threads.lock().ok().is_some_and(|m| m.get(&thread_id).is_some_and(|st| st.queue.is_busy()));
                if steer_now && is_busy_now {
                    self.steer_or_prioritize_turn(&thread_id, input).await?;
                    return Ok(RpcResponse::TurnQueued {
                        thread_id,
                        turn_id,
                        queued_position: 0,
                    });
                }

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
                    // Materialize native history turns BEFORE persisting the new turn so prior
                    // turns stay ordered ahead of the new user message (`H3`, `#34`).
                    if thread.summary.read_only_history && thread.turns.is_empty() {
                        let _ = self.materialize_native_turns(&thread).await;
                    }
                    self.begin_running_turn_record(&thread, &turn_input);
                    self.dispatch_started_turn_with_grace(thread_id.clone(), turn_input).await?;
                }
                Ok(RpcResponse::TurnQueued {
                    thread_id,
                    turn_id,
                    queued_position,
                })
            }
            RpcRequest::SendQueuedTurnNow { thread_id, turn_id } => {
                let (popped, queued_turns) = {
                    let mut live = self.live_threads.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "live lock poisoned"))?;
                    match live.get_mut(&thread_id) {
                        Some(st) => {
                            let item = match turn_id.as_deref() {
                                Some(tid) => st.queue.remove_queued(tid),
                                None => st.queue.pop_last_queued(),
                            };
                            (item, st.queue.queued_previews())
                        }
                        None => (None, Vec::new()),
                    }
                };
                self.events.publish(RpcEvent::ThreadQueueUpdated {
                    thread_id: thread_id.clone(),
                    queued_turns,
                });
                let Some(input) = popped else {
                    return Ok(RpcResponse::Ok);
                };
                let is_busy_now = self.live_threads.lock().ok().is_some_and(|m| m.get(&thread_id).is_some_and(|st| st.queue.is_busy()));
                if is_busy_now {
                    self.steer_or_prioritize_turn(&thread_id, input).await?;
                } else if let Some(thread) = self.storage.get_thread(&thread_id).map_err(map_storage_err)? {
                    let (imm, _) = {
                        let mut live = self.live_threads.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "live lock poisoned"))?;
                        live.entry(thread_id.clone()).or_default().queue.enqueue(input)
                    };
                    if let Some(turn_input) = imm {
                        if thread.summary.read_only_history && thread.turns.is_empty() {
                            let _ = self.materialize_native_turns(&thread).await;
                        }
                        self.begin_running_turn_record(&thread, &turn_input);
                        self.dispatch_started_turn_with_grace(thread_id, turn_input).await?;
                    }
                }
                Ok(RpcResponse::Ok)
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
                if let Some(tid) = active_turn_id {
                    self.cancel_or_force_finish_turn(&thread_id, &tid, session).await;
                }
                Ok(RpcResponse::Ok)
            }
            RpcRequest::RespondApproval(RespondApprovalParams { thread_id, approval_id, decision }) => {
                let (session, new_attention, updated_turn, resolved_item, conflict_err) = {
                    let mut live = self.live_threads.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "live lock poisoned"))?;
                    let st = live
                        .get_mut(&thread_id)
                        .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("live thread {thread_id}")))?;
                    let att_res = st.attention.resolve_approval(&approval_id);
                    let mut out_item = None;
                    if let Some(turn) = &mut st.active_turn {
                        if let Ok(att) = att_res {
                            if turn.status == TurnStatus::WaitingApproval && att != AttentionState::Interaction {
                                turn.status = TurnStatus::Running;
                            }
                        }
                        for item in &mut turn.items {
                            if let CanonicalTimelineItem::ApprovalRequest { approval_id: aid, resolution, .. } = item {
                                if aid == &approval_id && resolution.is_none() {
                                    *resolution = Some(ApprovalResolution {
                                        option_id: decision.option_id.clone(),
                                        resolved_at: now_rfc3339(),
                                        resolved_by: Some(if att_res.is_ok() { "user" } else { "system" }.into()),
                                        note: decision.note.clone(),
                                    });
                                    out_item = Some((turn.id.clone(), item.clone()));
                                }
                            }
                        }
                    }
                    match att_res {
                        Ok(att) => (st.session.clone(), Some(att), st.active_turn.clone(), out_item, None),
                        Err(e) => (None, None, out_item.as_ref().and_then(|_| st.active_turn.clone()), out_item, Some(e)),
                    }
                };
                if let Some(turn) = updated_turn {
                    self.save_turn_logged(&thread_id, &turn);
                }
                if let Some((turn_id, item)) = resolved_item {
                    self.events.publish(RpcEvent::TimelineItemUpserted {
                        thread_id: thread_id.clone(),
                        turn_id,
                        item,
                    });
                }
                if let Some(err) = conflict_err {
                    return Err(RpcError::new(RpcErrorCode::Conflict, err.to_string()));
                }
                if let Some(sess) = session {
                    match sess.respond_approval(&approval_id, decision).await {
                        Ok(()) | Err(DriverError::ApprovalConflict(_)) => {}
                        Err(err @ (DriverError::Io(_) | DriverError::ProcessExited(_))) => {
                            self.detach_and_close_session(&thread_id, &sess).await;
                            return Err(RpcError::new(RpcErrorCode::Internal, err.to_string()));
                        }
                        Err(err) => return Err(RpcError::new(RpcErrorCode::Internal, err.to_string())),
                    }
                }
                if let Some(new_attention) = new_attention {
                    self.events.publish(RpcEvent::AttentionChanged {
                        thread_id,
                        attention: new_attention,
                    });
                }
                Ok(RpcResponse::Ok)
            }
            RpcRequest::RespondQuestion(RespondQuestionParams {
                thread_id,
                question_request_id,
                response,
            }) => {
                let (session, new_attention, updated_turn, resolved_item, conflict_err) = {
                    let mut live = self.live_threads.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "live lock poisoned"))?;
                    let st = live
                        .get_mut(&thread_id)
                        .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("live thread {thread_id}")))?;
                    let att_res = st.attention.resolve_approval(&question_request_id);
                    let mut out_item = None;
                    if let Some(turn) = &mut st.active_turn {
                        if let Ok(att) = att_res {
                            if turn.status == TurnStatus::WaitingApproval && att != AttentionState::Interaction {
                                turn.status = TurnStatus::Running;
                            }
                        }
                        for item in &mut turn.items {
                            if let CanonicalTimelineItem::UserQuestionRequest {
                                question_request_id: qid,
                                resolution,
                                ..
                            } = item
                            {
                                if qid == &question_request_id && resolution.is_none() {
                                    *resolution = Some(QuestionResolution {
                                        answers: response.answers.clone(),
                                        cancelled: response.cancelled,
                                        resolved_at: now_rfc3339(),
                                        resolved_by: Some(if att_res.is_ok() { "user" } else { "system" }.into()),
                                    });
                                    out_item = Some((turn.id.clone(), item.clone()));
                                }
                            }
                        }
                    }
                    match att_res {
                        Ok(att) => (st.session.clone(), Some(att), st.active_turn.clone(), out_item, None),
                        Err(e) => (None, None, out_item.as_ref().and_then(|_| st.active_turn.clone()), out_item, Some(e)),
                    }
                };
                if let Some(turn) = updated_turn {
                    self.save_turn_logged(&thread_id, &turn);
                }
                if let Some((turn_id, item)) = resolved_item {
                    self.events.publish(RpcEvent::TimelineItemUpserted {
                        thread_id: thread_id.clone(),
                        turn_id,
                        item,
                    });
                }
                if let Some(err) = conflict_err {
                    return Err(RpcError::new(RpcErrorCode::Conflict, err.to_string()));
                }
                if let Some(sess) = session {
                    match sess.respond_question(&question_request_id, response).await {
                        Ok(()) | Err(DriverError::ApprovalConflict(_)) => {}
                        Err(err @ (DriverError::Io(_) | DriverError::ProcessExited(_))) => {
                            self.detach_and_close_session(&thread_id, &sess).await;
                            return Err(RpcError::new(RpcErrorCode::Internal, err.to_string()));
                        }
                        Err(err) => return Err(RpcError::new(RpcErrorCode::Internal, err.to_string())),
                    }
                }
                if let Some(new_attention) = new_attention {
                    self.events.publish(RpcEvent::AttentionChanged {
                        thread_id,
                        attention: new_attention,
                    });
                }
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

    async fn steer_or_prioritize_turn(self: &Arc<Self>, thread_id: &str, input: DriverTurnInput) -> Result<(), RpcError>
    {
        let (session, active_turn_id) = {
            let live = self.live_threads.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "live lock poisoned"))?;
            match live.get(thread_id) {
                Some(st) => (st.session.clone(), st.queue.active_turn_id().map(ToOwned::to_owned)),
                None => (None, None),
            }
        };

        if let Some(sess) = session.as_ref() {
            if matches!(tokio::time::timeout(INTERACTIVE_STEER_TIMEOUT, sess.steer_turn(input.clone())).await, Ok(Ok(true))) {
                let steered_item = CanonicalTimelineItem::UserMessage {
                    id: format!("u-steer-{}", input.turn_id),
                    text: input.display_text.clone().unwrap_or_else(|| input.text.clone()),
                    attachments: input.attachments.clone(),
                    browser_annotations: input.browser_annotations.clone(),
                };
                let (updated_turn, parent_turn_id) = {
                    let mut live = self.live_threads.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "live lock poisoned"))?;
                    if let Some(st) = live.get_mut(thread_id) {
                        if let Some(turn) = &mut st.active_turn {
                            turn.upsert_item(steered_item.clone());
                            (Some(turn.clone()), Some(turn.id.clone()))
                        } else {
                            (None, active_turn_id.clone())
                        }
                    } else {
                        (None, active_turn_id.clone())
                    }
                };
                if let Some(turn) = updated_turn {
                    self.save_turn_logged(thread_id, &turn);
                } else if let Ok(Some(thread)) = self.storage.get_thread(thread_id) {
                    // Active turn finished during steer RPC; record as a new turn so the user message is never lost (`#34`).
                    self.begin_running_turn_record(&thread, &input);
                    return Ok(());
                }
                if let Some(tid) = parent_turn_id {
                    self.events.publish(RpcEvent::TimelineItemUpserted {
                        thread_id: thread_id.to_owned(),
                        turn_id: tid,
                        item: steered_item,
                    });
                }
                return Ok(());
            }
        }

        // Fallback for drivers/turns without in-place steering (e.g. Agy ACP or Codex non-steerable turn):
        // promote to front of queue and cancel the active turn so it dispatches immediately.
        let queued_turns = {
            let mut live = self.live_threads.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "live lock poisoned"))?;
            let st = live.entry(thread_id.to_owned()).or_default();
            st.queue.push_front_queued(input);
            st.queue.queued_previews()
        };
        self.events.publish(RpcEvent::ThreadQueueUpdated {
            thread_id: thread_id.to_owned(),
            queued_turns,
        });
        if let Some(active_tid) = active_turn_id {
            self.cancel_or_force_finish_turn(thread_id, &active_tid, session).await;
        }
        Ok(())
    }

    async fn detach_and_close_session(&self, thread_id: &str, sess: &Arc<dyn DriverSession>)
    {
        let detached = self.live_threads.lock().ok().and_then(|mut live| {
            let st = live.get_mut(thread_id)?;
            st.session.as_ref().is_some_and(|c| Arc::ptr_eq(c, sess)).then(|| st.session.take()).flatten()
        });
        if let Some(stale) = detached {
            let _ = stale.close().await;
        }
    }

    async fn cancel_or_force_finish_turn(self: &Arc<Self>, thread_id: &str, active_tid: &str, session: Option<Arc<dyn DriverSession>>)
    {
        if let Some(sess) = session {
            let cancel_ok = matches!(tokio::time::timeout(INTERACTIVE_CANCEL_TIMEOUT, sess.cancel_turn(active_tid)).await, Ok(Ok(())));
            if !cancel_ok {
                self.detach_and_close_session(thread_id, &sess).await;
                self.finish_turn_and_advance(thread_id, active_tid, TurnStatus::Cancelled, None).await;
            }
        } else {
            self.finish_turn_and_advance(thread_id, active_tid, TurnStatus::Cancelled, None).await;
        }
    }
}
