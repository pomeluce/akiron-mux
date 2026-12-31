//! Live event polling & deterministic `RpcEventEnvelope` merging.

use akmux_protocol::*;
use base64::Engine;

use super::WorkspaceState;

impl WorkspaceState
{
    pub fn poll_events(&mut self) -> bool
    {
        self.active_timeline_grew = false;
        self.side_chat_timeline_grew = false;
        let mut changed = self.prune_expired_toasts();
        let Some(client) = self.active_client() else {
            return changed;
        };
        if let Some(frame_bytes) = client.take_latest_binary_frame() {
            self.browser_latest_frame_base64 = Some(base64::engine::general_purpose::STANDARD.encode(frame_bytes));
            changed = true;
        }
        let batch = client.drain_events();
        if batch.is_empty() {
            return changed;
        }
        let before_seq = self.last_event_seq;
        for env in batch {
            self.apply_event(env);
        }
        changed || self.last_event_seq > before_seq
    }

    /// Merges streaming `RpcEventEnvelope`s deterministically into local Desktop state.
    pub fn apply_event(&mut self, env: RpcEventEnvelope)
    {
        if env.host_id != self.active_host_id || env.event_seq <= self.last_event_seq {
            return;
        }
        self.last_event_seq = env.event_seq;
        match env.event {
            RpcEvent::SessionGroupsUpdated { groups } => self.session_groups = groups,
            RpcEvent::ProjectsUpdated { mut projects } => {
                for incoming in &mut projects {
                    if incoming.current_branch.is_none() {
                        if let Some(prev) = self.projects.iter().find(|p| p.id == incoming.id) {
                            incoming.current_branch = prev.current_branch.clone();
                            incoming.is_dirty = prev.is_dirty;
                        }
                    }
                }
                self.projects = projects;
            }
            RpcEvent::ProviderSnapshotsUpdated { snapshots } => {
                if env.host_id == self.settings_provider_host_id {
                    let host_id = self.settings_provider_host_id.clone();
                    self.set_provider_snapshots_for_host(&host_id, snapshots);
                }
            }
            RpcEvent::HostStatusChanged { status, reason } => {
                if let Some(h) = self.hosts.iter_mut().find(|h| h.host_id == env.host_id) {
                    h.status = status;
                    h.status_reason = reason;
                }
            }
            RpcEvent::EnabledAgentsUpdated { agents } => {
                self.enabled_agents = agents.clone();
                self.archived_threads.retain(|t| agents.contains(&t.agent));
                self.slash_commands_cache.clear();
                self.thread_cache.clear();
                if let Some(h) = self.hosts.iter_mut().find(|h| h.host_id == env.host_id) {
                    h.enabled_agents = agents.clone();
                }
                if env.host_id == self.settings_provider_host_id {
                    for snap in &mut self.provider_snapshots {
                        snap.enabled = agents.contains(&snap.agent);
                    }
                }
                self.reconcile_draft_agent_and_model();
            }
            RpcEvent::SkillsUpdated { skills } => {
                self.slash_commands_cache.clear();
                if env.host_id == self.skills_host_id {
                    self.skills = skills;
                }
            }
            RpcEvent::ThreadsSnapshotReplaced { mut threads } => {
                for t in &mut threads {
                    if t.attention == AttentionState::Completion && self.acknowledged_completion_threads.contains(&t.id) {
                        t.attention = AttentionState::None;
                    }
                }
                self.threads = threads;
                self.thread_cache.clear();
                if let Some(active) = &self.active_thread {
                    if !self.enabled_agents.contains(&active.summary.agent) {
                        self.active_thread = None;
                        self.active_thread_needs_refresh = false;
                        self.close_active_sidebar_and_reset();
                    } else if !active.summary.is_live && active.summary.native_session_id.is_some() {
                        self.active_thread_needs_refresh = true;
                    }
                }
            }
            RpcEvent::ThreadUpdated(mut summary) => {
                if !self.enabled_agents.contains(&summary.agent) {
                    return;
                }
                if summary.attention == AttentionState::Completion && self.acknowledged_completion_threads.contains(&summary.id) {
                    summary.attention = AttentionState::None;
                }
                // Always invalidate cached thread snapshot so external lock/CLI changes are never masked.
                self.thread_cache.remove(&summary.id);
                if summary.archived {
                    self.threads.retain(|t| t.id != summary.id);
                    if let Some(existing) = self.archived_threads.iter_mut().find(|t| t.id == summary.id) {
                        *existing = summary.clone();
                    } else {
                        self.archived_threads.insert(0, summary.clone());
                    }
                    self.archived_threads.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
                    if self.active_thread.as_ref().is_some_and(|t| t.summary.id == summary.id) {
                        self.active_thread = None;
                        self.active_thread_needs_refresh = false;
                        self.close_active_sidebar_and_reset();
                    }
                    self.cleanup_parked_sidebar_for_thread(&summary.id);
                    if self.side_chat_thread.as_ref().is_some_and(|t| t.summary.id == summary.id) {
                        self.side_chat_thread = None;
                    }
                    self.for_each_parked_side_chat(|slot| {
                        if slot.as_ref().is_some_and(|t| t.summary.id == summary.id) {
                            *slot = None;
                        }
                    });
                    return;
                }
                self.archived_threads.retain(|t| t.id != summary.id);
                if let Some(existing) = self.threads.iter_mut().find(|t| t.id == summary.id) {
                    *existing = summary.clone();
                } else {
                    self.threads.insert(0, summary.clone());
                }
                if let Some(active) = &mut self.active_thread {
                    if active.summary.id == summary.id {
                        active.summary = summary.clone();
                        if !summary.is_live && summary.active_turn_status.is_none() && summary.native_session_id.is_some() {
                            self.active_thread_needs_refresh = true;
                        }
                    }
                }
                if let Some(side) = &mut self.side_chat_thread {
                    if side.summary.id == summary.id {
                        side.summary = summary.clone();
                    }
                }
                self.for_each_parked_side_chat(|slot| {
                    if let Some(side) = slot.as_mut().filter(|t| t.summary.id == summary.id) {
                        side.summary = summary.clone();
                    }
                });
            }
            RpcEvent::ThreadDeleted { thread_id } => {
                self.threads.retain(|t| t.id != thread_id);
                self.archived_threads.retain(|t| t.id != thread_id);
                self.thread_cache.remove(&thread_id);
                self.acknowledged_completion_threads.remove(&thread_id);
                if self.active_thread.as_ref().is_some_and(|t| t.summary.id == thread_id) {
                    self.active_thread = None;
                    self.close_active_sidebar_and_reset();
                }
                self.cleanup_parked_sidebar_for_thread(&thread_id);
                if self.side_chat_thread.as_ref().is_some_and(|t| t.summary.id == thread_id) {
                    self.side_chat_thread = None;
                }
                self.for_each_parked_side_chat(|slot| {
                    if slot.as_ref().is_some_and(|t| t.summary.id == thread_id) {
                        *slot = None;
                    }
                });
            }
            RpcEvent::TurnStarted { thread_id, turn } => {
                self.thread_cache.remove(&thread_id);
                self.acknowledged_completion_threads.remove(&thread_id);
                self.queued_draft_overrides.remove(&turn.id);
                if let Some(t) = self.threads.iter_mut().find(|t| t.id == thread_id) {
                    t.active_turn_status = Some(TurnStatus::Running);
                    t.attention = AttentionState::None;
                    t.pending_interaction = None;
                }
                super::thread_slot::apply_turn_started(
                    &mut self.active_thread,
                    &thread_id,
                    turn.clone(),
                    &mut self.pending_scroll_to_bottom,
                    &mut self.active_timeline_grew,
                );
                super::thread_slot::apply_turn_started(
                    &mut self.side_chat_thread,
                    &thread_id,
                    turn.clone(),
                    &mut self.side_chat_pending_scroll_to_bottom,
                    &mut self.side_chat_timeline_grew,
                );
                self.for_each_parked_side_chat(|slot| {
                    let (mut sc, mut gr) = (false, false);
                    super::thread_slot::apply_turn_started(slot, &thread_id, turn.clone(), &mut sc, &mut gr);
                });
            }
            RpcEvent::TimelineItemUpserted { thread_id, turn_id, item } => {
                let mut notify_question_title: Option<String> = None;
                match &item {
                    CanonicalTimelineItem::ApprovalRequest { resolution: None, .. } => {
                        if let Some(t) = self.threads.iter_mut().find(|t| t.id == thread_id) {
                            t.pending_interaction = Some(PendingInteractionKind::Approval);
                            t.active_turn_status = Some(TurnStatus::WaitingApproval);
                            t.attention = AttentionState::Interaction;
                        }
                    }
                    CanonicalTimelineItem::UserQuestionRequest {
                        question_request_id,
                        title,
                        resolution: None,
                        ..
                    } => {
                        let already_known = self.active_thread.as_ref().filter(|t| t.summary.id == thread_id).is_some_and(|t| {
                            t.turns
                                .iter()
                                .flat_map(|tn| &tn.items)
                                .any(|it| matches!(it, CanonicalTimelineItem::UserQuestionRequest { question_request_id: qid, .. } if qid == question_request_id))
                        });
                        let viewing_same_thread = self.shell_mode == super::ShellMode::Workspace && self.active_thread.as_ref().is_some_and(|t| t.summary.id == thread_id);
                        if !already_known && !viewing_same_thread && self.preferences.notify_on_question {
                            notify_question_title = Some(title.clone());
                        }
                        if let Some(t) = self.threads.iter_mut().find(|t| t.id == thread_id) {
                            if t.pending_interaction != Some(PendingInteractionKind::Approval) {
                                t.pending_interaction = Some(PendingInteractionKind::Question);
                            }
                            t.active_turn_status = Some(TurnStatus::WaitingApproval);
                            t.attention = AttentionState::Interaction;
                        }
                    }
                    _ => {}
                }
                super::thread_slot::apply_item_upserted(&mut self.active_thread, &thread_id, &turn_id, item.clone(), &mut self.active_timeline_grew);
                super::thread_slot::apply_item_upserted(&mut self.side_chat_thread, &thread_id, &turn_id, item.clone(), &mut self.side_chat_timeline_grew);
                self.for_each_parked_side_chat(|slot| {
                    let mut gr = false;
                    super::thread_slot::apply_item_upserted(slot, &thread_id, &turn_id, item.clone(), &mut gr);
                });
                if let Some(q_title) = notify_question_title {
                    let msg = match self.language {
                        crate::i18n::Language::ZhCn => format!("智能体有待回答问题：{q_title}"),
                        crate::i18n::Language::English => format!("Agent question waiting for reply: {q_title}"),
                    };
                    self.push_toast(super::ToastLevel::Info, msg);
                }
            }
            RpcEvent::TimelineTextDelta {
                thread_id,
                turn_id,
                item_id,
                is_reasoning,
                delta,
            } => {
                super::thread_slot::apply_text_delta(
                    &mut self.active_thread,
                    &thread_id,
                    &turn_id,
                    &item_id,
                    is_reasoning,
                    &delta,
                    &mut self.active_timeline_grew,
                );
                super::thread_slot::apply_text_delta(
                    &mut self.side_chat_thread,
                    &thread_id,
                    &turn_id,
                    &item_id,
                    is_reasoning,
                    &delta,
                    &mut self.side_chat_timeline_grew,
                );
                self.for_each_parked_side_chat(|slot| {
                    let mut gr = false;
                    super::thread_slot::apply_text_delta(slot, &thread_id, &turn_id, &item_id, is_reasoning, &delta, &mut gr);
                });
            }
            RpcEvent::TurnFinished {
                thread_id,
                turn_id,
                status,
                error,
            } => {
                self.thread_cache.remove(&thread_id);
                self.official_quota.needs_refresh = true;
                if let Some(t) = self.threads.iter_mut().find(|t| t.id == thread_id) {
                    t.active_turn_status = Some(status);
                    t.pending_interaction = None;
                }
                super::thread_slot::apply_turn_finished(&mut self.active_thread, &thread_id, &turn_id, status, error.clone(), &mut self.active_timeline_grew);
                super::thread_slot::apply_turn_finished(&mut self.side_chat_thread, &thread_id, &turn_id, status, error.clone(), &mut self.side_chat_timeline_grew);
                self.for_each_parked_side_chat(|slot| {
                    let mut gr = false;
                    super::thread_slot::apply_turn_finished(slot, &thread_id, &turn_id, status, error.clone(), &mut gr);
                });
            }
            RpcEvent::ThreadQueueUpdated { thread_id, queued_turns } => {
                self.thread_cache.remove(&thread_id);
                super::thread_slot::apply_queue_updated(&mut self.active_thread, &thread_id, queued_turns.clone());
                super::thread_slot::apply_queue_updated(&mut self.side_chat_thread, &thread_id, queued_turns.clone());
                self.for_each_parked_side_chat(|slot| {
                    super::thread_slot::apply_queue_updated(slot, &thread_id, queued_turns.clone());
                });
            }
            RpcEvent::AttentionChanged { thread_id, mut attention } => {
                let is_focused = self.shell_mode == super::ShellMode::Workspace && self.active_thread.as_ref().is_some_and(|a| a.summary.id == thread_id);
                if attention == AttentionState::Completion {
                    if is_focused {
                        self.acknowledged_completion_threads.insert(thread_id.clone());
                        attention = AttentionState::None;
                    } else {
                        self.acknowledged_completion_threads.remove(&thread_id);
                    }
                }
                if let Some(t) = self.threads.iter_mut().find(|t| t.id == thread_id) {
                    t.attention = attention;
                    if attention != AttentionState::Interaction {
                        t.pending_interaction = None;
                        if t.active_turn_status == Some(TurnStatus::WaitingApproval) {
                            t.active_turn_status = Some(TurnStatus::Running);
                        }
                    }
                }
                super::thread_slot::apply_attention_changed(&mut self.active_thread, &thread_id, attention);
                super::thread_slot::apply_attention_changed(&mut self.side_chat_thread, &thread_id, attention);
                self.for_each_parked_side_chat(|slot| {
                    super::thread_slot::apply_attention_changed(slot, &thread_id, attention);
                });
            }
            RpcEvent::AutomationInboxUpdated { items } => {
                self.automation_inbox = items;
            }
            RpcEvent::ThreadUsageUpdated { thread_id, usage } => {
                if let Some(active) = &mut self.active_thread {
                    if active.summary.id == thread_id {
                        super::thread_slot::merge_live_context_usage(&mut active.context_usage, usage.clone());
                    }
                }
                if let Some(cached) = self.thread_cache.get_mut(&thread_id) {
                    super::thread_slot::merge_live_context_usage(&mut cached.context_usage, usage.clone());
                }
                if let Some(side) = &mut self.side_chat_thread {
                    if side.summary.id == thread_id {
                        super::thread_slot::merge_live_context_usage(&mut side.context_usage, usage.clone());
                    }
                }
                self.for_each_parked_side_chat(|slot| {
                    if let Some(side) = slot.as_mut().filter(|t| t.summary.id == thread_id) {
                        super::thread_slot::merge_live_context_usage(&mut side.context_usage, usage.clone());
                    }
                });
            }
            RpcEvent::AntigravityModelConfigUpdated { config } => {
                self.apply_agy_global_model_config(config);
            }
            RpcEvent::TerminalOutput { session_id, data_base64 } => {
                if let Some(sess) = self.terminal_sessions.values_mut().find(|s| s.session_id == session_id) {
                    sess.feed_output_base64(&data_base64);
                } else if self.pending_terminal_outputs.contains_key(&session_id) || self.pending_terminal_outputs.len() < 8 {
                    let buf = self.pending_terminal_outputs.entry(session_id).or_default();
                    if buf.len() < 64 {
                        buf.push(data_base64);
                    }
                }
            }
            RpcEvent::TerminalExited { session_id, .. } => {
                self.pending_terminal_outputs.remove(&session_id);
                let exited_pty = self.terminal_sessions.iter().find(|(_, s)| s.session_id == session_id).map(|(k, _)| k.clone());
                if let Some(pty_id) = exited_pty {
                    self.terminal_sessions.remove(&pty_id);
                    // Automatically close the Right Sidebar terminal tab when the Host shell exits (`#4a`).
                    let tab_id = self
                        .right_tabs
                        .iter()
                        .find(|t| matches!(&t.kind, super::RightTabKind::Terminal { pty_id: pid } if pid == &pty_id))
                        .map(|t| t.id.clone());
                    if let Some(tid) = tab_id {
                        let _ = self.close_right_tab(&tid);
                    } else {
                        self.remove_exited_parked_terminal_tab(&pty_id);
                    }
                }
            }
            RpcEvent::WorkspaceFilesChanged { cwd } => {
                if self.active_cwd().as_deref() == Some(cwd.as_str()) {
                    self.workspace_files_dirty = true;
                }
            }
        }
    }
}
