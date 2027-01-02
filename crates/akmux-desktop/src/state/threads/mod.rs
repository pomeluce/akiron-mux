//! Thread lifecycle, metadata, and turn query controllers.

mod actions;
mod attachments;
mod branches;
mod catalogs;
mod composer;
mod draft_slot;
mod groups_projects;
mod queue;

pub use attachments::{format_attachment_size, MAX_COMPOSER_ATTACHMENT_BYTES};

use akmux_protocol::*;

use super::{InspectorTab, ShellMode, ToastLevel, WorkspaceState};

impl WorkspaceState
{
    // ---- Threads (`SB-07`~`SB-13`, `TL-01`~`TL-04`) ----

    /// Checks the local thread cache; returns `true` and activates immediately if valid (zero IPC latency, `#7`).
    pub fn try_select_thread_cached(&mut self, thread_id: &str) -> bool
    {
        let switching = self.active_thread.as_ref().is_none_or(|t| t.summary.id != thread_id);
        if !switching {
            if let Some(active) = self.active_thread.as_mut() {
                if !active.locked_in_other_app {
                    if active.summary.attention == AttentionState::Completion {
                        active.summary.attention = AttentionState::None;
                        self.acknowledged_completion_threads.insert(thread_id.to_owned());
                    }
                    if let Some(t) = self.threads.iter_mut().find(|t| t.id == thread_id) {
                        if t.attention == AttentionState::Completion {
                            t.attention = AttentionState::None;
                            self.acknowledged_completion_threads.insert(thread_id.to_owned());
                        }
                    }
                    self.shell_mode = ShellMode::Workspace;
                    return true;
                }
            }
            return false;
        }
        let summary_sig = self
            .threads
            .iter()
            .find(|t| t.id == thread_id)
            .map(|t| (t.updated_at.clone(), t.is_live, t.active_turn_status));
        let cached_hit = self.thread_cache.get(thread_id).and_then(|cached| {
            let (ref upd, is_live, active_st) = summary_sig?;
            if !is_live && active_st.is_none() && cached.summary.updated_at == *upd && !cached.locked_in_other_app && !cached.turns.is_empty() {
                Some(cached.clone())
            } else {
                None
            }
        });
        if let Some(hit) = cached_hit {
            self.apply_fetched_thread(hit, true);
            return true;
        }
        false
    }

    /// Commits a fetched `Thread` into active state + LRU cache, optionally deferring secondary inspector/catalog RPCs (`#7`).
    pub fn apply_fetched_thread(&mut self, mut thread: Thread, run_sync_side_effects: bool)
    {
        let thread_id = thread.summary.id.clone();
        let switching = self.active_thread.as_ref().is_none_or(|t| t.summary.id != thread_id);
        self.last_event_seq = self.last_event_seq.max(thread.last_event_seq);
        let agent = thread.summary.agent;
        if thread.summary.attention == AttentionState::Completion {
            thread.summary.attention = AttentionState::None;
            self.acknowledged_completion_threads.insert(thread_id.clone());
        }
        if let Some(t) = self.threads.iter_mut().find(|t| t.id == thread_id) {
            let had_completion = t.attention == AttentionState::Completion || thread.summary.attention == AttentionState::Completion;
            // Sync live status/metadata from fetched thread so advancing `last_event_seq`
            // never drops `TurnStarted` / status updates for the sidebar (`#6`).
            t.title = thread.summary.title.clone();
            t.updated_at = thread.summary.updated_at.clone();
            t.is_live = thread.summary.is_live;
            t.active_turn_status = thread.summary.active_turn_status;
            t.pending_interaction = thread.summary.pending_interaction;
            t.additions = thread.summary.additions;
            t.deletions = thread.summary.deletions;
            t.attention = thread.summary.attention;
            if had_completion {
                t.attention = AttentionState::None;
                self.acknowledged_completion_threads.insert(thread_id.clone());
            }
        }
        if !switching {
            if let Some(prev) = self.active_thread.as_ref() {
                crate::state::thread_slot::preserve_authoritative_context_usage(prev, &mut thread);
            }
        }
        if self.thread_cache.len() >= 24 && !self.thread_cache.contains_key(&thread_id) {
            if let Some(evict_id) = self.thread_cache.keys().find(|k| k.as_str() != thread_id).cloned() {
                self.thread_cache.remove(&evict_id);
            }
        }
        if switching {
            if let Some(prev_tid) = self.active_thread.as_ref().map(|t| t.summary.id.clone()) {
                self.park_active_sidebar_for_thread(&prev_tid);
            } else {
                self.close_active_sidebar_and_reset();
            }
        }
        self.thread_cache.insert(thread_id.clone(), thread.clone());
        self.active_thread = Some(thread);
        self.active_thread_needs_refresh = false;
        self.active_thread_mutation_gen = self.active_thread_mutation_gen.wrapping_add(1);
        self.shell_mode = ShellMode::Workspace;
        self.pending_scroll_to_bottom = true;
        if switching {
            self.restore_sidebar_for_thread(&thread_id);
            self.prune_session_disallowed_right_tabs();
            if self.side_chat_thread.is_none() {
                self.seed_side_chat_defaults_from_composer();
            }
            if run_sync_side_effects {
                if self.inspector_open {
                    match self.inspector_tab {
                        InspectorTab::Files => {
                            let _ = self.refresh_workspace_dir(None);
                        }
                        InspectorTab::Diff => {
                            let _ = self.refresh_active_diff();
                        }
                        InspectorTab::Browser | InspectorTab::SideChat | InspectorTab::Terminal | InspectorTab::Home => {}
                    }
                }
                if self.enabled_agents.contains(&agent) {
                    if !self.agent_models.contains_key(&agent) {
                        let _ = self.refresh_agent_models(agent);
                    }
                    let _ = self.ensure_slash_commands_loaded(agent);
                }
            }
        }
    }

    /// Merges a silent background `GetThread` revalidation only when no newer local mutation
    /// (`respond_approval`, `respond_question`, `send_turn`) occurred while the RPC was in flight (`#48`).
    pub fn merge_background_thread_refresh_if_fresh(&mut self, thread: Thread, was_pinned_to_bottom: bool, expected_gen: u64) -> bool
    {
        if self.active_thread_mutation_gen != expected_gen {
            self.active_thread_needs_refresh = false;
            return false;
        }
        self.merge_background_thread_refresh(thread, was_pinned_to_bottom)
    }

    /// Merges a silent background `GetThread` revalidation into the currently open thread
    /// without resetting inspector state or interrupting the user's scroll position (`#1`, v3.7).
    /// Returns `true` only when visible thread state (lock banner, turns, usage, model, or summary) changed.
    pub fn merge_background_thread_refresh(&mut self, mut thread: Thread, was_pinned_to_bottom: bool) -> bool
    {
        let thread_id = thread.summary.id.clone();
        self.last_event_seq = self.last_event_seq.max(thread.last_event_seq);
        if thread.summary.attention == AttentionState::Completion {
            thread.summary.attention = AttentionState::None;
            self.acknowledged_completion_threads.insert(thread_id.clone());
        }
        self.thread_cache.insert(thread_id.clone(), thread.clone());
        if let Some(slot) = self.threads.iter_mut().find(|t| t.id == thread_id) {
            *slot = thread.summary.clone();
        }
        let Some(active) = self.active_thread.as_ref() else {
            self.active_thread_needs_refresh = false;
            return false;
        };
        if active.summary.id != thread_id {
            return false;
        }
        crate::state::thread_slot::preserve_authoritative_context_usage(active, &mut thread);
        self.thread_cache.insert(thread_id.clone(), thread.clone());
        self.active_thread_needs_refresh = false;
        let turns_changed = active.turns != thread.turns;
        let prev_items: usize = active.turns.iter().map(|t| t.items.len()).sum();
        let next_items: usize = thread.turns.iter().map(|t| t.items.len()).sum();
        let turns_grew = thread.turns.len() > active.turns.len() || next_items > prev_items;
        let changed = turns_changed
            || active.locked_in_other_app != thread.locked_in_other_app
            || active.locked_by_app != thread.locked_by_app
            || active.summary != thread.summary
            || active.context_usage != thread.context_usage
            || active.model != thread.model
            || active.reasoning_effort != thread.reasoning_effort
            || active.queued_turn_count != thread.queued_turn_count
            || active.queued_turns != thread.queued_turns;
        if !changed {
            return false;
        }
        self.active_thread = Some(thread);
        if turns_grew && was_pinned_to_bottom {
            self.pending_scroll_to_bottom = true;
        }
        true
    }

    pub fn select_thread(&mut self, thread_id: &str) -> Result<(), RpcError>
    {
        let switching = self.active_thread.as_ref().is_none_or(|t| t.summary.id != thread_id);
        if switching && self.try_select_thread_cached(thread_id) {
            return Ok(());
        }
        self.reload_thread(thread_id)
    }

    /// Forces a fresh `GetThread` RPC from the Host daemon and refreshes `thread_cache`.
    pub fn reload_thread(&mut self, thread_id: &str) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::GetThread { thread_id: thread_id.to_owned() });
        if let RpcResponse::Thread(thread) = self.record_error(res)? {
            self.apply_fetched_thread(*thread, true);
        }
        Ok(())
    }

    pub fn create_thread(&mut self, agent: AgentKind, space: ThreadSpace, group_id: Option<String>, project_id: Option<String>, use_worktree: bool) -> Result<Thread, RpcError>
    {
        self.create_thread_with_options(agent, space, group_id, project_id, false, use_worktree, None, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_thread_with_options(
        &mut self,
        agent: AgentKind,
        space: ThreadSpace,
        group_id: Option<String>,
        project_id: Option<String>,
        create_subdir: bool,
        use_worktree: bool,
        worktree_branch: Option<String>,
        model: Option<String>,
        reasoning_effort: Option<String>,
    ) -> Result<Thread, RpcError>
    {
        self.create_thread_with_options_and_title(
            agent,
            None,
            space,
            group_id,
            project_id,
            create_subdir,
            use_worktree,
            worktree_branch,
            model,
            reasoning_effort,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_thread_with_options_and_title(
        &mut self,
        agent: AgentKind,
        title: Option<String>,
        space: ThreadSpace,
        group_id: Option<String>,
        project_id: Option<String>,
        create_subdir: bool,
        use_worktree: bool,
        worktree_branch: Option<String>,
        model: Option<String>,
        reasoning_effort: Option<String>,
    ) -> Result<Thread, RpcError>
    {
        if !self.enabled_agents.contains(&agent) {
            let err = RpcError::new(
                RpcErrorCode::InvalidRequest,
                format!("Agent `{}` is disabled on this Host. Enable it in Settings → Agents.", agent.display_name()),
            );
            let msg = crate::i18n::format_user_error(&err, self.language);
            self.push_toast(ToastLevel::Warning, msg);
            return Err(err);
        }
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let permission_mode = Some(self.new_thread_draft.permission_mode);
        let res = client.call(RpcRequest::CreateThread(Box::new(CreateThreadParams {
            agent,
            title,
            space,
            group_id,
            project_id,
            create_subdir,
            use_worktree,
            worktree_branch,
            model,
            reasoning_effort,
            permission_mode,
        })));
        match self.record_error(res)? {
            RpcResponse::Thread(thread) => {
                let thread = *thread;
                if let Some(prev_tid) = self.active_thread.as_ref().map(|t| t.summary.id.clone()) {
                    if prev_tid != thread.summary.id {
                        self.park_active_sidebar_for_thread(&prev_tid);
                    }
                }
                self.threads.retain(|t| t.id != thread.summary.id);
                self.threads.insert(0, thread.summary.clone());
                self.active_thread = Some(thread.clone());
                self.shell_mode = ShellMode::Workspace;
                self.pending_scroll_to_bottom = true;
                Ok(thread)
            }
            _ => {
                let err = RpcError::new(RpcErrorCode::Internal, "unexpected CreateThread response");
                let msg = crate::i18n::format_user_error(&err, self.language);
                self.push_toast(ToastLevel::Error, msg);
                Err(err)
            }
        }
    }

    pub fn cancel_active_turn(&mut self) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let thread_id = self
            .active_thread
            .as_ref()
            .map(|t| t.summary.id.clone())
            .ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "no active thread"))?;
        let res = client.call(RpcRequest::CancelTurn { thread_id });
        self.record_error(res)?;
        Ok(())
    }

    pub fn fork_active_thread(&mut self) -> Result<Thread, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let thread_id = self
            .active_thread
            .as_ref()
            .map(|t| t.summary.id.clone())
            .ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "no active thread"))?;
        let res = client.call(RpcRequest::ForkThread { thread_id });
        match self.record_error(res)? {
            RpcResponse::Thread(forked) => {
                let forked = *forked;
                if let Some(prev_tid) = self.active_thread.as_ref().map(|t| t.summary.id.clone()) {
                    self.park_active_sidebar_for_thread(&prev_tid);
                }
                self.threads.retain(|t| t.id != forked.summary.id);
                self.threads.insert(0, forked.summary.clone());
                self.active_thread = Some(forked.clone());
                self.pending_scroll_to_bottom = true;
                Ok(forked)
            }
            _ => Err(RpcError::new(RpcErrorCode::Internal, "unexpected ForkThread response")),
        }
    }

    pub fn update_thread_meta(&mut self, thread_id: &str, title: Option<String>, pinned: Option<bool>, archived: Option<bool>) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::UpdateThreadMeta(Box::new(UpdateThreadMetaParams {
            thread_id: thread_id.to_owned(),
            title: title.clone(),
            pinned,
            archived,
            permission_mode: None,
            model: None,
            reasoning_effort: None,
        })));
        self.record_error(res)?;
        self.apply_local_thread_meta_update(thread_id, title, pinned, archived);
        Ok(())
    }

    pub(crate) fn apply_local_thread_meta_update(&mut self, thread_id: &str, title: Option<String>, pinned: Option<bool>, archived: Option<bool>)
    {
        self.thread_cache.remove(thread_id);
        let mut archived_snapshot: Option<ThreadSummary> = None;
        if let Some(t) = self.threads.iter_mut().find(|t| t.id == thread_id) {
            if let Some(ti) = &title {
                t.title = ti.clone();
            }
            if let Some(p) = pinned {
                t.pinned = p;
            }
            if let Some(a) = archived {
                t.archived = a;
            }
            if archived == Some(true) {
                t.is_live = false;
                archived_snapshot = Some(t.clone());
            }
        }
        if archived == Some(true) {
            self.threads.retain(|t| t.id != thread_id);
            if let Some(snap) = archived_snapshot {
                self.archived_threads.retain(|t| t.id != thread_id);
                self.archived_threads.insert(0, snap);
                self.archived_threads.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
            }
        } else if archived == Some(false) {
            if let Some(pos) = self.archived_threads.iter().position(|t| t.id == thread_id) {
                let mut restored = self.archived_threads.remove(pos);
                restored.archived = false;
                if let Some(ti) = &title {
                    restored.title = ti.clone();
                }
                if let Some(p) = pinned {
                    restored.pinned = p;
                }
                if !self.threads.iter().any(|t| t.id == thread_id) {
                    self.threads.insert(0, restored);
                }
            }
        }
        if let Some(active) = &mut self.active_thread {
            if active.summary.id == thread_id {
                if let Some(ti) = title {
                    active.summary.title = ti;
                }
                if let Some(p) = pinned {
                    active.summary.pinned = p;
                }
                if archived == Some(true) {
                    self.active_thread = None;
                    self.close_active_sidebar_and_reset();
                }
            }
        }
        if archived == Some(true) {
            self.cleanup_parked_sidebar_for_thread(thread_id);
        }
        if archived == Some(true) && self.side_chat_thread.as_ref().is_some_and(|t| t.summary.id == thread_id) {
            self.side_chat_thread = None;
        }
    }

    pub fn refresh_archived_threads(&mut self) -> Result<Vec<ThreadSummary>, RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::ListThreads { include_archived: true });
        if let RpcResponse::Threads(all) = self.record_error(res)? {
            let mut archived: Vec<ThreadSummary> = all.into_iter().filter(|t| t.archived && self.enabled_agents.contains(&t.agent)).collect();
            archived.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
            let archived_ids: std::collections::HashSet<&str> = archived.iter().map(|t| t.id.as_str()).collect();
            self.threads.retain(|t| !archived_ids.contains(t.id.as_str()));
            self.archived_threads = archived.clone();
            return Ok(archived);
        }
        Ok(self.archived_threads.clone())
    }

    pub fn unarchive_thread(&mut self, thread_id: &str) -> Result<(), RpcError>
    {
        self.update_thread_meta(thread_id, None, None, Some(false))
    }

    pub fn delete_thread(&mut self, thread_id: &str) -> Result<(), RpcError>
    {
        self.delete_thread_with_mode(thread_id, false)
    }

    pub fn delete_thread_permanently(&mut self, thread_id: &str) -> Result<(), RpcError>
    {
        self.delete_thread_with_mode(thread_id, true)
    }

    pub(super) fn delete_thread_with_mode(&mut self, thread_id: &str, delete_native: bool) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let res = client.call(RpcRequest::DeleteThread(DeleteThreadParams {
            thread_id: thread_id.to_owned(),
            delete_native,
        }));
        self.record_error(res)?;
        self.apply_local_thread_deleted(thread_id);
        Ok(())
    }

    pub(crate) fn apply_local_thread_deleted(&mut self, thread_id: &str)
    {
        self.threads.retain(|t| t.id != thread_id);
        self.archived_threads.retain(|t| t.id != thread_id);
        self.thread_cache.remove(thread_id);
        self.drafts.remove(thread_id);
        if self.active_thread.as_ref().is_some_and(|t| t.summary.id == thread_id) {
            self.active_thread = None;
            self.close_active_sidebar_and_reset();
        }
        self.cleanup_parked_sidebar_for_thread(thread_id);
        if self.side_chat_thread.as_ref().is_some_and(|t| t.summary.id == thread_id) {
            self.side_chat_thread = None;
        }
    }
}
