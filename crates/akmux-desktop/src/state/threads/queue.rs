//! Queued turn inspection, immediate steering (`#10`), recall, and discard helpers.

use akmux_protocol::*;

use super::super::WorkspaceState;

impl WorkspaceState
{
    /// Immediately steers/dispatches a queued turn into the active session (`#10`).
    pub fn send_queued_turn_now(&mut self, is_side_chat: bool, turn_id: Option<String>) -> Result<(), RpcError>
    {
        let target = if is_side_chat { self.side_chat_thread.as_ref() } else { self.active_thread.as_ref() };
        let Some(thread_id) = target.map(|t| t.summary.id.clone()) else {
            return Ok(());
        };
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::SendQueuedTurnNow {
            thread_id: thread_id.clone(),
            turn_id: turn_id.clone(),
        });
        let _ = self.record_error(res)?;
        let slot = if is_side_chat { &mut self.side_chat_thread } else { &mut self.active_thread };
        if let Some(t) = slot.as_mut().filter(|t| t.summary.id == thread_id) {
            if let Some(ref tid) = turn_id {
                t.queued_turns.retain(|q| &q.turn_id != tid);
                self.queued_draft_overrides.remove(tid);
            } else if let Some(popped) = t.queued_turns.pop() {
                self.queued_draft_overrides.remove(&popped.turn_id);
            }
            t.queued_turn_count = t.queued_turns.len() as u32;
        }
        self.pending_scroll_to_bottom = true;
        Ok(())
    }

    /// Returns the raw user-typed text for a locally queued turn when available, falling back
    /// to the daemon's stored prompt text for remote/reconnected queued entries.
    pub fn queued_turn_display_text<'a>(&'a self, item: &'a QueuedTurnPreview) -> &'a str
    {
        self.queued_draft_overrides.get(&item.turn_id).map(|(raw, _)| raw.as_str()).unwrap_or(&item.text)
    }

    fn pop_queued_turn_for_thread(&mut self, is_side_chat: bool, turn_id: Option<String>) -> Result<Option<(ThreadId, QueuedTurnPreview)>, RpcError>
    {
        let target = if is_side_chat { self.side_chat_thread.as_ref() } else { self.active_thread.as_ref() };
        let (thread_id, has_queued) = match target {
            Some(t) => (t.summary.id.clone(), !t.queued_turns.is_empty() || t.queued_turn_count > 0),
            None => return Ok(None),
        };
        if !has_queued && turn_id.is_none() {
            return Ok(None);
        }
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::RecallQueuedTurn {
            thread_id: thread_id.clone(),
            turn_id,
        });
        let RpcResponse::QueuedTurnRecalled { recalled, queued_turns, .. } = self.record_error(res)? else {
            return Ok(None);
        };
        self.thread_cache.remove(&thread_id);
        let slot = if is_side_chat { self.side_chat_thread.as_mut() } else { self.active_thread.as_mut() };
        if let Some(thr) = slot {
            if thr.summary.id == thread_id {
                thr.queued_turn_count = queued_turns.len() as u32;
                thr.queued_turns = queued_turns;
            }
        }
        Ok(recalled.map(|item| (thread_id, item)))
    }

    /// Atomically recalls an unconsumed queued turn from the active thread's daemon queue
    /// (LIFO when `turn_id` is `None`) and restores its raw text + chips into the draft.
    pub fn recall_queued_turn(&mut self, turn_id: Option<String>) -> Result<Option<String>, RpcError>
    {
        let Some((thread_id, item)) = self.pop_queued_turn_for_thread(false, turn_id)? else {
            return Ok(None);
        };
        let (raw_text, restored_mentions) = self.queued_draft_overrides.remove(&item.turn_id).unwrap_or((item.text, Vec::new()));
        let draft = self.drafts.entry(thread_id).or_default();
        for m in restored_mentions {
            if !draft.mentions.iter().any(|existing| existing.kind == m.kind) {
                draft.mentions.push(m);
            }
        }
        for att in item.attachments {
            if !draft.attachments.iter().any(|a| a.id == att.id) {
                draft.attachments.push(att);
            }
        }
        draft.browser_annotations.extend(item.browser_annotations);
        Ok(Some(raw_text))
    }

    /// Atomically removes an unconsumed queued turn from the active thread without modifying the composer draft.
    pub fn discard_queued_turn(&mut self, turn_id: String) -> Result<bool, RpcError>
    {
        if let Some((_, item)) = self.pop_queued_turn_for_thread(false, Some(turn_id))? {
            self.queued_draft_overrides.remove(&item.turn_id);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Atomically recalls an unconsumed queued turn from the Side Chat thread (`↑` in Side Chat).
    pub fn recall_side_chat_queued_turn(&mut self, turn_id: Option<String>) -> Result<Option<String>, RpcError>
    {
        Ok(self.pop_queued_turn_for_thread(true, turn_id)?.map(|(_, item)| item.text))
    }

    /// Atomically discards a queued turn from the Side Chat thread without modifying the composer input.
    pub fn discard_side_chat_queued_turn(&mut self, turn_id: String) -> Result<bool, RpcError>
    {
        Ok(self.pop_queued_turn_for_thread(true, Some(turn_id))?.is_some())
    }
}
