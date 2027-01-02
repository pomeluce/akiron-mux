//! Driver event pump translating live agent driver events into storage updates, RPC events, and push alerts.

use std::sync::Arc;

use akmux_protocol::*;
use tokio::sync::mpsc;

use super::super::DaemonEngine;
use crate::drivers::DriverEvent;
use crate::storage::now_rfc3339;

impl DaemonEngine
{
    pub(super) fn spawn_driver_event_pump(self: &Arc<Self>, thread_id: ThreadId, mut rx: mpsc::UnboundedReceiver<DriverEvent>)
    {
        let engine = self.clone();
        tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                engine.process_driver_event(&thread_id, ev).await;
            }
        });
    }

    async fn process_driver_event(self: &Arc<Self>, thread_id: &str, event: DriverEvent)
    {
        match event {
            DriverEvent::NativeSessionBound { native_session_id } => {
                let branch_id = self
                    .live_threads
                    .lock()
                    .ok()
                    .and_then(|m| m.get(thread_id).and_then(|st| st.active_branch_id.clone()))
                    .or_else(|| self.storage.active_branch_id(thread_id).ok().flatten())
                    .unwrap_or_else(|| crate::storage::MAIN_BRANCH_ID.to_owned());
                if let Ok(phantoms) = self.storage.bind_thread_native_session(thread_id, &branch_id, &native_session_id) {
                    for pid in phantoms {
                        self.events.publish(RpcEvent::ThreadDeleted { thread_id: pid });
                    }
                }
            }
            DriverEvent::TitleUpdated { title } => {
                if let Ok(Some(mut summary)) = self.storage.update_thread_title_from_driver(thread_id, title) {
                    self.decorate_live_summaries(std::slice::from_mut(&mut summary));
                    self.events.publish(RpcEvent::ThreadUpdated(summary));
                }
            }
            DriverEvent::ContextUsageUpdated { mut usage } => {
                let mut skip_publish = false;
                if let Ok(mut live) = self.live_threads.lock() {
                    let st = live.entry(thread_id.to_owned()).or_default();
                    if usage.context_window.is_none() {
                        usage.context_window = st.last_context_usage.as_ref().and_then(|u| u.context_window);
                    }
                    // Never allow a zero-token telemetry frame (e.g. ACP init frame) to wipe valid
                    // context occupancy; only explicit compaction resets (`estimated: true`) may lower to 0.
                    if usage.used_tokens == 0 && !usage.estimated {
                        if let Some(prev) = st.last_context_usage.as_mut().filter(|u| u.used_tokens > 0) {
                            if usage.context_window.is_some() {
                                prev.context_window = usage.context_window;
                            }
                            skip_publish = true;
                        }
                    }
                    if !skip_publish {
                        st.last_context_usage = Some(usage.clone());
                    }
                }
                if !skip_publish {
                    let _ = self.storage.set_thread_context_usage(thread_id, &usage);
                    self.events.publish(RpcEvent::ThreadUsageUpdated {
                        thread_id: thread_id.to_owned(),
                        usage,
                    });
                }
            }
            DriverEvent::ItemUpserted { turn_id, item } => {
                let (snapshot, published_item, post_compact_usage, canonical_turn_id) = {
                    let mut published = item;
                    let mut compact_usage_update: Option<ThreadContextUsage> = None;
                    let mut resolved_tid = turn_id;
                    let snap = self.live_threads.lock().ok().and_then(|mut live| {
                        let st = live.get_mut(thread_id)?;
                        let turn = st.active_turn.as_mut()?;
                        resolved_tid = turn.id.clone();
                        // Coalesce driver-emitted compaction updates onto the turn's seeded `cmp-{turn_id}` item
                        // so manual `/compact` never produces duplicate compaction dividers.
                        if let CanonicalTimelineItem::ContextCompaction {
                            ref id,
                            status,
                            tokens_before,
                            tokens_after,
                            ref error,
                        } = published
                        {
                            let seeded_id = format!("cmp-{}", turn.id);
                            let mut coalesced = false;
                            if id != &seeded_id {
                                if let Some(CanonicalTimelineItem::ContextCompaction {
                                    status: prev_status,
                                    tokens_before: prev_before,
                                    tokens_after: prev_after,
                                    error: prev_err,
                                    ..
                                }) = turn.items.iter_mut().find(|it| it.id() == seeded_id)
                                {
                                    *prev_status = status;
                                    if tokens_before.is_some() {
                                        *prev_before = tokens_before;
                                    }
                                    if tokens_after.is_some() {
                                        *prev_after = tokens_after;
                                    }
                                    if error.is_some() {
                                        *prev_err = error.clone();
                                    }
                                    published = CanonicalTimelineItem::ContextCompaction {
                                        id: seeded_id,
                                        status: *prev_status,
                                        tokens_before: *prev_before,
                                        tokens_after: *prev_after,
                                        error: prev_err.clone(),
                                    };
                                    coalesced = true;
                                }
                            }
                            if !coalesced {
                                turn.upsert_item(published.clone());
                            }
                            if status == ToolCallStatus::Completed {
                                let cw = st.last_context_usage.as_ref().and_then(|u| u.context_window);
                                let after_tok = match &published {
                                    CanonicalTimelineItem::ContextCompaction { tokens_after, .. } => tokens_after.unwrap_or(0),
                                    _ => 0,
                                };
                                let reset = ThreadContextUsage {
                                    used_tokens: after_tok,
                                    context_window: cw,
                                    input_tokens: Some(after_tok),
                                    output_tokens: None,
                                    cached_tokens: None,
                                    estimated: true,
                                };
                                st.last_context_usage = Some(reset.clone());
                                compact_usage_update = Some(reset);
                            }
                            return Some(turn.clone());
                        }
                        turn.upsert_item(published.clone());
                        Some(turn.clone())
                    });
                    (snap, published, compact_usage_update, resolved_tid)
                };
                if let Some(turn) = snapshot {
                    let _ = self.storage.save_turn(thread_id, &turn);
                }
                self.events.publish(RpcEvent::TimelineItemUpserted {
                    thread_id: thread_id.to_owned(),
                    turn_id: canonical_turn_id,
                    item: published_item,
                });
                if let Some(usage) = post_compact_usage {
                    let _ = self.storage.set_thread_context_usage(thread_id, &usage);
                    self.events.publish(RpcEvent::ThreadUsageUpdated {
                        thread_id: thread_id.to_owned(),
                        usage,
                    });
                }
            }
            DriverEvent::TextDelta {
                turn_id,
                item_id,
                is_reasoning,
                delta,
            } => {
                let mut canonical_turn_id = turn_id;
                if let Ok(mut live) = self.live_threads.lock() {
                    if let Some(st) = live.get_mut(thread_id) {
                        if let Some(turn) = &mut st.active_turn {
                            canonical_turn_id = turn.id.clone();
                            turn.append_text_delta(&item_id, is_reasoning, &delta);
                        }
                    }
                }
                self.events.publish(RpcEvent::TimelineTextDelta {
                    thread_id: thread_id.to_owned(),
                    turn_id: canonical_turn_id,
                    item_id,
                    is_reasoning,
                    delta,
                });
            }
            DriverEvent::SubagentStarted { subagent_id, role } => {
                let item = CanonicalTimelineItem::SubagentRun {
                    id: format!("sub-{subagent_id}"),
                    subagent_id: subagent_id.clone(),
                    role,
                    status: ToolCallStatus::Running,
                    summary: String::new(),
                };
                let turn_id = self
                    .live_threads
                    .lock()
                    .ok()
                    .and_then(|mut live| {
                        let st = live.get_mut(thread_id)?;
                        st.attention.on_subagent_started(subagent_id);
                        if let Some(turn) = &mut st.active_turn {
                            turn.upsert_item(item.clone());
                        }
                        st.queue.active_turn_id().map(ToOwned::to_owned)
                    })
                    .unwrap_or_default();
                self.events.publish(RpcEvent::TimelineItemUpserted {
                    thread_id: thread_id.to_owned(),
                    turn_id,
                    item,
                });
            }
            DriverEvent::SubagentCompleted { subagent_id, summary } => {
                let item = CanonicalTimelineItem::SubagentRun {
                    id: format!("sub-{subagent_id}"),
                    subagent_id: subagent_id.clone(),
                    role: String::new(),
                    status: ToolCallStatus::Completed,
                    summary,
                };
                let (turn_id, attention_change) = self
                    .live_threads
                    .lock()
                    .ok()
                    .and_then(|mut live| {
                        let st = live.get_mut(thread_id)?;
                        let before = st.attention.state();
                        let after = st.attention.on_subagent_completed(&subagent_id);
                        if let Some(turn) = &mut st.active_turn {
                            turn.upsert_item(item.clone());
                        }
                        let tid = st.queue.active_turn_id().map(ToOwned::to_owned).unwrap_or_default();
                        Some((tid, (after != before).then_some(after)))
                    })
                    .unwrap_or_default();
                self.events.publish(RpcEvent::TimelineItemUpserted {
                    thread_id: thread_id.to_owned(),
                    turn_id,
                    item,
                });
                if let Some(attention) = attention_change {
                    self.events.publish(RpcEvent::AttentionChanged {
                        thread_id: thread_id.to_owned(),
                        attention,
                    });
                    if attention == AttentionState::Completion {
                        self.notify_completion_push(thread_id);
                    }
                }
            }
            DriverEvent::ApprovalRequested { turn_id, item } => {
                let (approval_id, approval_title) = match &item {
                    CanonicalTimelineItem::ApprovalRequest { approval_id, title, .. } => (approval_id.clone(), title.clone()),
                    _ => (String::new(), "Approval required".into()),
                };
                let (new_att, snapshot, canonical_turn_id) = if let Ok(mut live) = self.live_threads.lock() {
                    let st = live.entry(thread_id.to_owned()).or_default();
                    let att = st.attention.on_approval_requested(approval_id.clone());
                    let mut ctid = turn_id;
                    let snap = st.active_turn.as_mut().map(|turn| {
                        ctid = turn.id.clone();
                        turn.status = TurnStatus::WaitingApproval;
                        turn.upsert_item(item.clone());
                        turn.clone()
                    });
                    (att, snap, ctid)
                } else {
                    (AttentionState::Interaction, None, turn_id)
                };
                if let Some(turn) = snapshot {
                    let _ = self.storage.save_turn(thread_id, &turn);
                }
                self.events.publish(RpcEvent::TimelineItemUpserted {
                    thread_id: thread_id.to_owned(),
                    turn_id: canonical_turn_id,
                    item,
                });
                self.events.publish(RpcEvent::AttentionChanged {
                    thread_id: thread_id.to_owned(),
                    attention: new_att,
                });
                self.push.notify(
                    &self.storage,
                    self.clock.as_ref(),
                    &self.host_info.host_id,
                    &self.host_info.display_name,
                    PushEventKind::InteractionAttention,
                    approval_title,
                    Some("Waiting for your approval".into()),
                    Some(thread_id.to_owned()),
                    if approval_id.is_empty() { None } else { Some(approval_id) },
                    None,
                );
            }
            DriverEvent::ApprovalResolved { approval_id, option_id } => {
                self.resolve_driver_interaction(thread_id, &approval_id, Some(option_id.unwrap_or_else(|| "allow_once".into())));
            }
            DriverEvent::QuestionResolved { question_request_id } => {
                self.resolve_driver_interaction(thread_id, &question_request_id, None);
            }
            DriverEvent::QuestionRequested { turn_id, item } => {
                let (question_id, question_title) = match &item {
                    CanonicalTimelineItem::UserQuestionRequest { question_request_id, title, .. } => (question_request_id.clone(), title.clone()),
                    _ => (String::new(), "Question from Agent".into()),
                };
                let (new_att, snapshot, canonical_turn_id) = if let Ok(mut live) = self.live_threads.lock() {
                    let st = live.entry(thread_id.to_owned()).or_default();
                    let att = st.attention.on_question_requested(question_id.clone());
                    let mut ctid = turn_id;
                    let snap = st.active_turn.as_mut().map(|turn| {
                        ctid = turn.id.clone();
                        turn.status = TurnStatus::WaitingApproval;
                        turn.upsert_item(item.clone());
                        turn.clone()
                    });
                    (att, snap, ctid)
                } else {
                    (AttentionState::Interaction, None, turn_id)
                };
                if let Some(turn) = snapshot {
                    let _ = self.storage.save_turn(thread_id, &turn);
                }
                self.events.publish(RpcEvent::TimelineItemUpserted {
                    thread_id: thread_id.to_owned(),
                    turn_id: canonical_turn_id,
                    item,
                });
                self.events.publish(RpcEvent::AttentionChanged {
                    thread_id: thread_id.to_owned(),
                    attention: new_att,
                });
                self.push.notify(
                    &self.storage,
                    self.clock.as_ref(),
                    &self.host_info.host_id,
                    &self.host_info.display_name,
                    PushEventKind::InteractionAttention,
                    question_title,
                    Some("Waiting for your answer".into()),
                    Some(thread_id.to_owned()),
                    if question_id.is_empty() { None } else { Some(question_id) },
                    None,
                );
            }
            DriverEvent::TurnCompleted { turn_id, status, error } => {
                self.finish_turn_and_advance(thread_id, &turn_id, status, error).await;
            }
            DriverEvent::ProcessCrashed { reason } => {
                self.cleanup_thread_mcp_servers(thread_id);
                let (active_tid, crashed_turn, finalized_items, attention, next_queued, remaining_queued) = {
                    let mut live = match self.live_threads.lock() {
                        Ok(g) => g,
                        Err(_) => return,
                    };
                    if let Some(st) = live.get_mut(thread_id) {
                        st.session = None;
                        let att = st.attention.on_process_crashed();
                        let tid = st.queue.active_turn_id().map(ToOwned::to_owned);
                        let mut finalized = Vec::new();
                        let turn = st.active_turn.take().map(|mut t| {
                            t.status = TurnStatus::Failed;
                            t.completed_at = Some(now_rfc3339());
                            t.error = Some(reason.clone());
                            finalized = super::finalize_turn_items(&mut t, TurnStatus::Failed, Some(&reason));
                            t
                        });
                        let next = st.queue.finish_active();
                        let remaining = if next.is_some() { Some(st.queue.queued_previews()) } else { None };
                        (tid, turn, finalized, Some(att), next, remaining)
                    } else {
                        (None, None, Vec::new(), None, None, None)
                    }
                };
                if let Some(queued_turns) = remaining_queued {
                    self.events.publish(RpcEvent::ThreadQueueUpdated {
                        thread_id: thread_id.to_owned(),
                        queued_turns,
                    });
                }
                if let Some(turn) = crashed_turn {
                    let _ = self.storage.save_turn(thread_id, &turn);
                }
                if let Some(tid) = active_tid {
                    for item in finalized_items {
                        self.events.publish(RpcEvent::TimelineItemUpserted {
                            thread_id: thread_id.to_owned(),
                            turn_id: tid.clone(),
                            item,
                        });
                    }
                    self.events.publish(RpcEvent::TurnFinished {
                        thread_id: thread_id.to_owned(),
                        turn_id: tid,
                        status: TurnStatus::Failed,
                        error: Some(reason),
                    });
                }
                if let Some(att) = attention {
                    self.events.publish(RpcEvent::AttentionChanged {
                        thread_id: thread_id.to_owned(),
                        attention: att,
                    });
                }
                if let Some(next) = next_queued {
                    self.advance_queued_turns(thread_id.to_owned(), next).await;
                }
            }
        }
    }

    /// Resolves an active approval (`option_id = Some(...)`) or question (`option_id = None`)
    /// triggered by a driver-side event (`set_permission_mode`, `serverRequest/resolved`, or tool completion).
    fn resolve_driver_interaction(&self, thread_id: &str, interaction_id: &str, approval_option: Option<String>)
    {
        let (new_att, snapshot, resolved_item) = if let Ok(mut live) = self.live_threads.lock() {
            if let Some(st) = live.get_mut(thread_id) {
                let att = st.attention.resolve_approval(interaction_id).ok();
                let mut out_item = None;
                if let Some(turn) = &mut st.active_turn {
                    if turn.status == TurnStatus::WaitingApproval && att.is_some_and(|a| a != AttentionState::Interaction) {
                        turn.status = TurnStatus::Running;
                    }
                    for item in &mut turn.items {
                        let matched = match (&mut *item, approval_option.as_ref()) {
                            (CanonicalTimelineItem::ApprovalRequest { approval_id: aid, resolution, .. }, Some(opt)) if aid == interaction_id && resolution.is_none() => {
                                *resolution = Some(ApprovalResolution {
                                    option_id: opt.clone(),
                                    resolved_at: now_rfc3339(),
                                    resolved_by: Some("permission_mode".into()),
                                    note: None,
                                });
                                true
                            }
                            (
                                CanonicalTimelineItem::UserQuestionRequest {
                                    question_request_id: qid,
                                    resolution,
                                    ..
                                },
                                None,
                            ) if qid == interaction_id && resolution.is_none() => {
                                *resolution = Some(QuestionResolution {
                                    answers: Vec::new(),
                                    cancelled: true,
                                    resolved_at: now_rfc3339(),
                                    resolved_by: Some("system".into()),
                                });
                                true
                            }
                            _ => false,
                        };
                        if matched {
                            out_item = Some((turn.id.clone(), item.clone()));
                        }
                    }
                }
                (att, st.active_turn.clone(), out_item)
            } else {
                (None, None, None)
            }
        } else {
            (None, None, None)
        };
        if let Some(turn) = snapshot {
            let _ = self.storage.save_turn(thread_id, &turn);
        }
        if let Some((turn_id, item)) = resolved_item {
            self.events.publish(RpcEvent::TimelineItemUpserted {
                thread_id: thread_id.to_owned(),
                turn_id,
                item,
            });
        }
        if let Some(attention) = new_att {
            self.events.publish(RpcEvent::AttentionChanged {
                thread_id: thread_id.to_owned(),
                attention,
            });
        }
    }
}
