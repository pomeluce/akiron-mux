//! RPC handlers for ChatGPT-style message edit-and-resend branching and branch switching.

use std::sync::Arc;

use akmux_protocol::*;

use super::super::{map_storage_err, DaemonEngine};
use crate::drivers::DriverTurnInput;

impl DaemonEngine
{
    pub(super) async fn handle_edit_and_resend_turn(self: &Arc<Self>, params: EditAndResendTurnParams) -> Result<RpcResponse, RpcError>
    {
        let EditAndResendTurnParams {
            thread_id,
            target_turn_id,
            text,
            attachment_ids,
            browser_annotations,
            model,
            reasoning_effort,
            permission_mode,
        } = params;

        let clean_text = text.trim().to_owned();
        if clean_text.is_empty() && attachment_ids.is_empty() && browser_annotations.is_empty() {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "edited message cannot be empty"));
        }

        // Guard against branching while a turn is actively running on this thread.
        let idle_session = {
            let mut live = self.live_threads.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "live lock poisoned"))?;
            if let Some(st) = live.get_mut(&thread_id) {
                if st.active_turn.is_some() || st.queue.active_turn_id().is_some() {
                    return Err(RpcError::new(
                        RpcErrorCode::Conflict,
                        "Cannot edit and branch while a turn is running; stop the active turn first.",
                    ));
                }
                st.last_context_usage = None;
                st.active_branch_id = None;
                st.session.take()
            } else {
                None
            }
        };
        if let Some(sess) = idle_session {
            let _ = sess.close().await;
        }
        self.cleanup_thread_mcp_servers(&thread_id);

        if let Some(perm) = permission_mode {
            let _ = self.storage.set_thread_permission_mode(&thread_id, perm);
        }

        let thread = self
            .storage
            .get_thread(&thread_id)
            .map_err(map_storage_err)?
            .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("thread {thread_id}")))?;
        self.require_agent_enabled(thread.summary.agent)?;

        // Materialize read-only native history into SQLite first so `target_turn_id` exists in `thread_turns`.
        if thread.summary.read_only_history && thread.turns.is_empty() {
            let _ = self.materialize_native_turns(&thread).await?;
        }

        let branch_ctx = self.storage.prepare_edit_branch_context(&thread_id, &target_turn_id).map_err(map_storage_err)?;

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

        let driver_prompt = build_branched_driver_prompt(&branch_ctx.ancestor_turns, &clean_text);
        let new_branch_id = branch_ctx.new_branch_id.clone();
        let input = DriverTurnInput {
            turn_id: turn_id.clone(),
            text: driver_prompt,
            display_text: Some(clean_text),
            parent_turn_id: branch_ctx.parent_turn_id,
            branch_id: Some(branch_ctx.new_branch_id),
            attachments,
            browser_annotations,
            model: resolved_model,
            reasoning_effort: resolved_effort,
            permission_mode: effective_perm,
            approval_policy,
            sandbox_mode,
        };

        let (immediate, _pos) = {
            let mut live = self.live_threads.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "live lock poisoned"))?;
            let entry = live.entry(thread_id.clone()).or_default();
            entry.active_branch_id = Some(new_branch_id);
            entry.queue.enqueue(input)
        };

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

        self.handle_get_thread_rpc(thread_id).await
    }

    pub(super) async fn handle_switch_turn_branch(self: &Arc<Self>, params: SwitchTurnBranchParams) -> Result<RpcResponse, RpcError>
    {
        let SwitchTurnBranchParams { thread_id, turn_id } = params;

        let idle_session = {
            let mut live = self.live_threads.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "live lock poisoned"))?;
            if let Some(st) = live.get_mut(&thread_id) {
                if st.active_turn.is_some() || st.queue.active_turn_id().is_some() {
                    return Err(RpcError::new(
                        RpcErrorCode::Conflict,
                        "Cannot switch conversation branch while a turn is running; stop the active turn first.",
                    ));
                }
                st.last_context_usage = None;
                st.active_branch_id = None;
                st.session.take()
            } else {
                None
            }
        };
        if let Some(sess) = idle_session {
            let _ = sess.close().await;
        }
        self.cleanup_thread_mcp_servers(&thread_id);

        let _ = self.storage.switch_turn_branch(&thread_id, &turn_id).map_err(map_storage_err)?;
        let resp = self.handle_get_thread_rpc(thread_id).await?;
        if let RpcResponse::Thread(ref thr) = resp {
            self.events.publish(RpcEvent::ThreadUpdated(thr.summary.clone()));
        }
        Ok(resp)
    }
}

/// Builds the prompt sent to a fresh Agent CLI session when branching mid-thread,
/// preserving prior conversation context while keeping the timeline user bubble clean.
fn build_branched_driver_prompt(ancestor_turns: &[Turn], edited_user_text: &str) -> String
{
    if ancestor_turns.is_empty() {
        return edited_user_text.to_owned();
    }
    const MAX_CONTEXT_CHARS: usize = 24_000;
    let mut history_blocks = Vec::new();
    for turn in ancestor_turns {
        let mut user_parts = Vec::new();
        let mut assistant_parts = Vec::new();
        for item in &turn.items {
            match item {
                CanonicalTimelineItem::UserMessage { text, .. } => {
                    if let Some(clean) = akmux_protocol::sanitize_user_message(text) {
                        if !clean.is_empty() {
                            user_parts.push(clean);
                        }
                    }
                }
                CanonicalTimelineItem::AssistantMarkdown { markdown, .. } if !markdown.trim().is_empty() => {
                    assistant_parts.push(markdown.trim().to_owned());
                }
                _ => {}
            }
        }
        if !user_parts.is_empty() {
            history_blocks.push(format!("User:\n{}", user_parts.join("\n")));
        }
        if !assistant_parts.is_empty() {
            history_blocks.push(format!("Assistant:\n{}", assistant_parts.join("\n\n")));
        }
    }
    if history_blocks.is_empty() {
        return edited_user_text.to_owned();
    }

    let mut joined = history_blocks.join("\n\n---\n\n");
    if joined.chars().count() > MAX_CONTEXT_CHARS {
        let tail: String = joined.chars().rev().take(MAX_CONTEXT_CHARS).collect::<Vec<_>>().into_iter().rev().collect();
        joined = format!("…[earlier conversation truncated]\n\n{tail}");
    }

    format!(
        "<prior_conversation_context>\n\
         The user branched this conversation from an earlier point. Below is the preceding conversation context up to the branch point:\n\n\
         {joined}\n\
         </prior_conversation_context>\n\n\
         {edited_user_text}"
    )
}
