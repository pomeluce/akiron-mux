//! Approval/Question interactive responses, activity group toggles, and thread Markdown/CLI exports.

use akmux_protocol::*;

use crate::state::{ToastLevel, WorkspaceState};

impl WorkspaceState
{
    pub fn respond_approval(&mut self, thread_id: &str, approval_id: &str, option_id: String) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        self.active_thread_mutation_gen = self.active_thread_mutation_gen.wrapping_add(1);
        let res = client.call(RpcRequest::RespondApproval(RespondApprovalParams {
            thread_id: thread_id.to_owned(),
            approval_id: approval_id.to_owned(),
            decision: ApprovalDecision {
                option_id: option_id.clone(),
                note: None,
            },
        }));
        match res {
            Ok(_) => {
                self.thread_cache.remove(thread_id);
                self.apply_local_approval_resolution(thread_id, approval_id, &option_id, "user");
                Ok(())
            }
            Err(err) if matches!(err.code, RpcErrorCode::Conflict | RpcErrorCode::NotFound) => {
                // The approval was already resolved/expired on the daemon (`#48`): reconcile
                // immediately with fresh Host state and guarantee the zombie popup closes.
                self.thread_cache.remove(thread_id);
                if let Ok(RpcResponse::Thread(fresh)) = client.call(RpcRequest::GetThread { thread_id: thread_id.to_owned() }) {
                    self.apply_fetched_thread(*fresh, false);
                }
                self.apply_local_approval_resolution(thread_id, approval_id, &option_id, "system");
                let msg = crate::i18n::pick(self.language, "该审批已处理，已自动同步最新状态。", "Approval was already resolved; synced latest state.").to_owned();
                self.push_toast(ToastLevel::Info, msg);
                Ok(())
            }
            Err(err) => self.record_error(Err(err)),
        }
    }

    fn apply_local_approval_resolution(&mut self, thread_id: &str, approval_id: &str, option_id: &str, resolved_by: &str)
    {
        let now = chrono::Utc::now().to_rfc3339();
        let mut still_has_pending_approval = false;
        let mut still_has_pending_question = false;
        if let Some(active) = self.active_thread.as_mut().filter(|t| t.summary.id == thread_id) {
            for turn in &mut active.turns {
                let is_active_turn = matches!(turn.status, TurnStatus::Running | TurnStatus::WaitingApproval);
                for item in &mut turn.items {
                    match item {
                        CanonicalTimelineItem::ApprovalRequest { approval_id: aid, resolution, .. } => {
                            if aid == approval_id && resolution.is_none() {
                                *resolution = Some(ApprovalResolution {
                                    option_id: option_id.to_owned(),
                                    resolved_at: now.clone(),
                                    resolved_by: Some(resolved_by.to_owned()),
                                    note: None,
                                });
                            } else if is_active_turn && resolution.is_none() {
                                still_has_pending_approval = true;
                            }
                        }
                        CanonicalTimelineItem::UserQuestionRequest { resolution: None, .. } if is_active_turn => {
                            still_has_pending_question = true;
                        }
                        _ => {}
                    }
                }
                if turn.status == TurnStatus::WaitingApproval && !still_has_pending_approval && !still_has_pending_question {
                    turn.status = TurnStatus::Running;
                }
            }
        }
        let apply_summary_pending = |summary: &mut ThreadSummary, next_pending: Option<PendingInteractionKind>| {
            summary.pending_interaction = next_pending;
            summary.attention = if next_pending.is_some() { AttentionState::Interaction } else { AttentionState::None };
            if next_pending.is_none() && summary.active_turn_status == Some(TurnStatus::WaitingApproval) {
                summary.active_turn_status = Some(TurnStatus::Running);
            }
        };
        let next_pending = if still_has_pending_approval {
            Some(PendingInteractionKind::Approval)
        } else if still_has_pending_question {
            Some(PendingInteractionKind::Question)
        } else {
            None
        };
        if let Some(active) = self.active_thread.as_mut().filter(|t| t.summary.id == thread_id) {
            apply_summary_pending(&mut active.summary, next_pending);
        }
        if let Some(t) = self.threads.iter_mut().find(|t| t.id == thread_id) {
            apply_summary_pending(t, next_pending);
        }
    }

    pub fn respond_question(&mut self, thread_id: &str, question_request_id: &str, response: QuestionResponse) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        self.active_thread_mutation_gen = self.active_thread_mutation_gen.wrapping_add(1);
        let res = client.call(RpcRequest::RespondQuestion(RespondQuestionParams {
            thread_id: thread_id.to_owned(),
            question_request_id: question_request_id.to_owned(),
            response: response.clone(),
        }));
        match res {
            Ok(_) => {
                self.thread_cache.remove(thread_id);
                self.apply_local_question_resolution(thread_id, question_request_id, &response, "user");
                Ok(())
            }
            Err(err) if matches!(err.code, RpcErrorCode::Conflict | RpcErrorCode::NotFound) => {
                self.thread_cache.remove(thread_id);
                if let Ok(RpcResponse::Thread(fresh)) = client.call(RpcRequest::GetThread { thread_id: thread_id.to_owned() }) {
                    self.apply_fetched_thread(*fresh, false);
                }
                self.apply_local_question_resolution(thread_id, question_request_id, &response, "system");
                let msg = crate::i18n::pick(self.language, "该问题已处理，已自动同步最新状态。", "Question was already resolved; synced latest state.").to_owned();
                self.push_toast(ToastLevel::Info, msg);
                Ok(())
            }
            Err(err) => self.record_error(Err(err)),
        }
    }

    fn apply_local_question_resolution(&mut self, thread_id: &str, question_request_id: &str, response: &QuestionResponse, resolved_by: &str)
    {
        if let Some(active) = self.active_thread.as_mut().filter(|t| t.summary.id == thread_id) {
            let now = chrono::Utc::now().to_rfc3339();
            for turn in &mut active.turns {
                for item in &mut turn.items {
                    if let CanonicalTimelineItem::UserQuestionRequest {
                        question_request_id: qid,
                        resolution,
                        ..
                    } = item
                    {
                        if qid == question_request_id && resolution.is_none() {
                            *resolution = Some(QuestionResolution {
                                answers: response.answers.clone(),
                                cancelled: response.cancelled,
                                resolved_at: now.clone(),
                                resolved_by: Some(resolved_by.to_owned()),
                            });
                        }
                    }
                }
                if turn.status == TurnStatus::WaitingApproval {
                    turn.status = TurnStatus::Running;
                }
            }
            active.summary.attention = AttentionState::None;
            active.summary.pending_interaction = None;
            if active.summary.active_turn_status == Some(TurnStatus::WaitingApproval) {
                active.summary.active_turn_status = Some(TurnStatus::Running);
            }
        }
        if let Some(t) = self.threads.iter_mut().find(|t| t.id == thread_id) {
            t.attention = AttentionState::None;
            t.pending_interaction = None;
            if t.active_turn_status == Some(TurnStatus::WaitingApproval) {
                t.active_turn_status = Some(TurnStatus::Running);
            }
        }
    }

    pub fn toggle_activity_group(&mut self, group_id: &str)
    {
        if !self.expanded_activity_groups.remove(group_id) {
            self.expanded_activity_groups.insert(group_id.to_owned());
        }
    }

    pub fn toggle_activity_step(&mut self, step_id: &str)
    {
        if !self.expanded_activity_steps.remove(step_id) {
            self.expanded_activity_steps.insert(step_id.to_owned());
        }
    }

    /// Exports the active thread into clean Markdown (`TL-04` Copy Markdown).
    pub fn export_active_thread_markdown(&self) -> Option<String>
    {
        let thread = self.active_thread.as_ref()?;
        let mut out = format!("# {}\n\n", thread.summary.title);
        for turn in &thread.turns {
            for item in &turn.items {
                match item {
                    CanonicalTimelineItem::UserMessage { text, .. } => {
                        let cleaned = crate::timeline_model::clean_user_display_text(text);
                        if !cleaned.is_empty() && akmux_protocol::classify_ephemeral_control_command(&cleaned).is_none() {
                            out.push_str(&format!("## User\n\n{cleaned}\n\n"));
                        }
                    }
                    CanonicalTimelineItem::AssistantMarkdown { markdown, .. } if !markdown.trim().is_empty() => {
                        out.push_str(&format!("## Assistant\n\n{markdown}\n\n"));
                    }
                    _ => {}
                }
            }
        }
        Some(out)
    }

    /// Generates the native CLI resume command for the active thread (`TL-04`).
    pub fn active_thread_resume_command(&self) -> Option<String>
    {
        let t = self.active_thread.as_ref()?;
        let sid = t.summary.native_session_id.as_deref()?;
        Some(match t.summary.agent {
            AgentKind::Codex => format!("codex resume {sid}"),
            AgentKind::Antigravity => format!("agy --resume {sid}"),
            AgentKind::Pi => format!("pi --session {sid}"),
        })
    }

    pub fn archive_threads_batch(&mut self, thread_ids: &[String]) -> (usize, usize)
    {
        let mut ok = 0usize;
        let mut failed = 0usize;
        for tid in thread_ids {
            if self.update_thread_meta(tid, None, None, Some(true)).is_ok() {
                ok += 1;
            } else {
                failed += 1;
            }
        }
        (ok, failed)
    }

    pub fn unarchive_threads_batch(&mut self, thread_ids: &[String]) -> (usize, usize)
    {
        let mut ok = 0usize;
        let mut failed = 0usize;
        for tid in thread_ids {
            if self.unarchive_thread(tid).is_ok() {
                ok += 1;
            } else {
                failed += 1;
            }
        }
        (ok, failed)
    }

    pub fn delete_threads_batch(&mut self, thread_ids: &[String], delete_native: bool) -> (usize, usize)
    {
        let mut ok = 0usize;
        let mut failed = 0usize;
        for tid in thread_ids {
            if self.delete_thread_with_mode(tid, delete_native).is_ok() {
                ok += 1;
            } else {
                failed += 1;
            }
        }
        (ok, failed)
    }
}
