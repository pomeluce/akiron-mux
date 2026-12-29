//! Conversation branching controllers: inline Edit & Resend and sibling branch switching.

use akmux_protocol::*;

use super::{ToastLevel, WorkspaceState};

impl WorkspaceState
{
    /// Edits a previously sent user message (`target_turn_id`) and resends it as a new sibling
    /// conversation branch, preserving the original branch and all of its subsequent turns.
    pub fn edit_and_resend_turn(&mut self, thread_id: &str, target_turn_id: &str, text: String) -> Result<Thread, RpcError>
    {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "message cannot be empty"));
        }
        let active_meta = self.active_thread.as_ref().filter(|t| t.summary.id == thread_id).map(|t| {
            (
                t.model.clone(),
                t.reasoning_effort.clone(),
                Some(t.permission_mode),
                matches!(t.summary.active_turn_status, Some(TurnStatus::Running | TurnStatus::WaitingApproval)),
            )
        });
        if let Some((_, _, _, true)) = active_meta {
            let msg = crate::i18n::text(self.language, "toast.stop_turn_before_branch");
            self.push_toast(ToastLevel::Warning, msg);
            return Err(RpcError::new(RpcErrorCode::Conflict, msg));
        }

        let (model, reasoning_effort, permission_mode) = active_meta
            .map(|(m, r, p, _)| (m, r, p))
            .unwrap_or_else(|| (self.selected_composer_model(), self.selected_composer_thinking(), None));

        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::EditAndResendTurn(Box::new(EditAndResendTurnParams {
            thread_id: thread_id.to_owned(),
            target_turn_id: target_turn_id.to_owned(),
            text: trimmed.to_owned(),
            model,
            reasoning_effort,
            permission_mode,
            attachment_ids: Vec::new(),
            browser_annotations: Vec::new(),
        })));
        match self.record_error(res)? {
            RpcResponse::Thread(updated) => {
                let updated = *updated;
                self.apply_branch_thread_update(updated.clone(), true);
                Ok(updated)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected EditAndResendTurn response")),
        }
    }

    /// Switches the active conversation branch at the fork point containing `turn_id`.
    pub fn switch_turn_branch(&mut self, thread_id: &str, turn_id: &str) -> Result<Thread, RpcError>
    {
        let is_running = self
            .active_thread
            .as_ref()
            .filter(|t| t.summary.id == thread_id)
            .is_some_and(|t| matches!(t.summary.active_turn_status, Some(TurnStatus::Running | TurnStatus::WaitingApproval)));
        if is_running {
            let msg = crate::i18n::text(self.language, "toast.stop_turn_before_branch");
            self.push_toast(ToastLevel::Warning, msg);
            return Err(RpcError::new(RpcErrorCode::Conflict, msg));
        }

        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::SwitchTurnBranch(SwitchTurnBranchParams {
            thread_id: thread_id.to_owned(),
            turn_id: turn_id.to_owned(),
        }));
        match self.record_error(res)? {
            RpcResponse::Thread(updated) => {
                let updated = *updated;
                self.apply_branch_thread_update(updated.clone(), false);
                Ok(updated)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected SwitchTurnBranch response")),
        }
    }

    fn apply_branch_thread_update(&mut self, updated: Thread, scroll_to_bottom: bool)
    {
        let tid = updated.summary.id.clone();
        if let Some(existing) = self.threads.iter_mut().find(|t| t.id == tid) {
            *existing = updated.summary.clone();
        }
        self.thread_cache.insert(tid.clone(), updated.clone());
        if self.active_thread.as_ref().is_some_and(|t| t.summary.id == tid) {
            self.active_thread = Some(updated);
            if scroll_to_bottom {
                self.pending_scroll_to_bottom = true;
            }
        }
    }
}
