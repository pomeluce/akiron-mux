//! In-memory turn execution, queue recall, and interaction response handlers.

use akmux_protocol::*;

use super::seed::InMemoryHostData;

impl InMemoryHostData
{
    pub(super) fn handle_stage_attachment_chunk(&mut self, params: StageAttachmentChunkParams) -> Result<RpcResponse, RpcError>
    {
        if !params.final_chunk {
            return Ok(RpcResponse::Ok);
        }
        let att = AttachmentRef {
            id: params.attachment_id.clone(),
            file_name: params.file_name.clone(),
            host_path: format!("/tmp/in-memory-attachments/{}/{}", params.thread_id, params.file_name),
            mime_type: params.mime_type,
            size_bytes: params.total_bytes,
            sha256: format!("inmem-{}", params.attachment_id),
        };
        self.staged_attachments.insert((params.thread_id, params.attachment_id), att.clone());
        Ok(RpcResponse::AttachmentStaged(att))
    }

    pub(super) fn handle_send_turn(&mut self, params: SendTurnParams, now: String) -> Result<RpcResponse, RpcError>
    {
        let SendTurnParams {
            thread_id,
            text,
            attachment_ids,
            browser_annotations,
            ..
        } = params;
        let attachments: Vec<AttachmentRef> = attachment_ids
            .iter()
            .filter_map(|aid| self.staged_attachments.get(&(thread_id.clone(), aid.clone())).cloned())
            .collect();
        let total_tree_turns = self.turn_trees.get(&thread_id).map_or(0, Vec::len);
        let t = self
            .threads
            .iter_mut()
            .find(|t| t.summary.id == thread_id)
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, thread_id.clone()))?;
        let turn_id = format!("turn-{}", total_tree_turns.max(t.turns.len()) + t.queued_turns.len() + 1);
        if matches!(t.summary.active_turn_status, Some(TurnStatus::Running | TurnStatus::WaitingApproval)) {
            t.queued_turns.push(QueuedTurnPreview {
                turn_id: turn_id.clone(),
                text,
                attachments,
                browser_annotations,
            });
            t.queued_turn_count = t.queued_turns.len() as u32;
            return Ok(RpcResponse::TurnQueued {
                thread_id,
                turn_id,
                queued_position: t.queued_turn_count,
            });
        }
        let items = if akmux_protocol::extract_compact_instructions(&text).is_some() && attachments.is_empty() && browser_annotations.is_empty() {
            vec![CanonicalTimelineItem::ContextCompaction {
                id: format!("cmp-{turn_id}"),
                status: ToolCallStatus::Completed,
                tokens_before: None,
                tokens_after: None,
                error: None,
            }]
        } else {
            vec![
                CanonicalTimelineItem::UserMessage {
                    id: format!("u-{turn_id}"),
                    text: text.clone(),
                    attachments,
                    browser_annotations,
                },
                CanonicalTimelineItem::AssistantMarkdown {
                    id: format!("a-{turn_id}"),
                    markdown: format!("Received on `{}`: {text}", t.summary.agent.display_name()),
                },
            ]
        };
        let parent_turn_id = t.turns.last().map(|prev| prev.id.clone());
        let new_turn = Turn {
            id: turn_id.clone(),
            parent_turn_id,
            branch_info: None,
            status: TurnStatus::Completed,
            started_at: now.clone(),
            completed_at: Some(now),
            items,
            error: None,
        };
        let ts = new_turn.started_at.clone();
        self.append_turn_to_tree(&thread_id, new_turn.clone());
        let host_id = self.info.host_id.clone();
        self.seq = self.seq.saturating_add(1);
        self.events.push_back(RpcEventEnvelope {
            host_id: host_id.clone(),
            event_seq: self.seq,
            timestamp: ts.clone(),
            event: RpcEvent::TurnStarted {
                thread_id: thread_id.clone(),
                turn: new_turn,
            },
        });
        self.seq = self.seq.saturating_add(1);
        self.events.push_back(RpcEventEnvelope {
            host_id,
            event_seq: self.seq,
            timestamp: ts,
            event: RpcEvent::TurnFinished {
                thread_id: thread_id.clone(),
                turn_id: turn_id.clone(),
                status: TurnStatus::Completed,
                error: None,
            },
        });
        Ok(RpcResponse::TurnQueued {
            thread_id,
            turn_id,
            queued_position: 0,
        })
    }

    pub(super) fn handle_recall_queued_turn(&mut self, thread_id: String, turn_id: Option<String>) -> Result<RpcResponse, RpcError>
    {
        let t = self
            .threads
            .iter_mut()
            .find(|t| t.summary.id == thread_id)
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, thread_id.clone()))?;
        let recalled = match turn_id.as_deref() {
            Some(tid) => t.queued_turns.iter().position(|q| q.turn_id == tid).map(|i| t.queued_turns.remove(i)),
            None => t.queued_turns.pop(),
        };
        t.queued_turn_count = t.queued_turns.len() as u32;
        Ok(RpcResponse::QueuedTurnRecalled {
            thread_id,
            recalled,
            queued_turns: t.queued_turns.clone(),
        })
    }

    pub(super) fn handle_respond_approval(&mut self, params: RespondApprovalParams, now: String) -> Result<RpcResponse, RpcError>
    {
        let RespondApprovalParams { thread_id, approval_id, decision } = params;
        let t = self
            .threads
            .iter_mut()
            .find(|t| t.summary.id == thread_id)
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, thread_id))?;
        for turn in &mut t.turns {
            for item in &mut turn.items {
                if let CanonicalTimelineItem::ApprovalRequest { approval_id: aid, resolution, .. } = item {
                    if aid == &approval_id {
                        *resolution = Some(ApprovalResolution {
                            option_id: decision.option_id.clone(),
                            resolved_at: now.clone(),
                            resolved_by: Some("user".into()),
                            note: decision.note.clone(),
                        });
                    }
                }
            }
        }
        t.summary.attention = AttentionState::None;
        t.summary.pending_interaction = None;
        Ok(RpcResponse::Ok)
    }

    pub(super) fn handle_respond_question(&mut self, params: RespondQuestionParams, now: String) -> Result<RpcResponse, RpcError>
    {
        let RespondQuestionParams {
            thread_id,
            question_request_id,
            response,
        } = params;
        let t = self
            .threads
            .iter_mut()
            .find(|t| t.summary.id == thread_id)
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, thread_id))?;
        for turn in &mut t.turns {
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
                            resolved_at: now.clone(),
                            resolved_by: Some("user".into()),
                        });
                    }
                }
            }
            if turn.status == TurnStatus::WaitingApproval {
                turn.status = TurnStatus::Running;
            }
        }
        t.summary.attention = AttentionState::None;
        t.summary.pending_interaction = None;
        Ok(RpcResponse::Ok)
    }
}
