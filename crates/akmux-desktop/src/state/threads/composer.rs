//! Composer draft, mention chips, slash-command dispatch, and turn submission controllers.

use akmux_protocol::*;

use crate::composer_triggers::{assemble_prompt_with_mentions, ComposerMentionChip, ComposerMentionKind};
use crate::state::{ComposerSubmitOutcome, InspectorTab, ShellMode, ToastLevel, WorkspaceState};

impl WorkspaceState
{
    /// Enters ChatGPT/Codex-style blank New Thread Draft without writing an empty Thread (`SB-03`, `D13`).
    pub fn enter_new_thread_draft(&mut self, space: ThreadSpace, group_id: Option<String>, project_id: Option<String>)
    {
        self.shell_mode = ShellMode::Workspace;
        if let Some(prev_tid) = self.active_thread.take().map(|t| t.summary.id) {
            self.park_active_sidebar_for_thread(&prev_tid);
        } else {
            self.close_active_sidebar_and_reset();
        }
        self.new_thread_draft.space = space;
        self.new_thread_draft.group_id = if space == ThreadSpace::Session { group_id } else { None };
        self.new_thread_draft.project_id = if space == ThreadSpace::Project { project_id } else { None };
        self.new_thread_draft.permission_mode = self.host_workspace_settings.default_permission_mode;
        if space != ThreadSpace::Project {
            self.new_thread_draft.use_worktree = false;
            self.new_thread_draft.worktree_branch.clear();
        }
        self.prune_session_disallowed_right_tabs();
        self.reset_new_thread_draft_to_default_agent();
        if let Some(agent) = self.new_thread_draft.agent {
            if !self.agent_models.contains_key(&agent) {
                let _ = self.refresh_agent_models(agent);
            }
            let _ = self.ensure_slash_commands_loaded(agent);
        }
    }

    pub fn save_composer_text(&mut self, text: String)
    {
        if let Some(active) = &self.active_thread {
            self.drafts.entry(active.summary.id.clone()).or_default().text = text;
        } else {
            self.new_thread_draft.text = text;
        }
    }

    pub fn current_composer_text(&self) -> String
    {
        if let Some(active) = &self.active_thread {
            self.drafts.get(&active.summary.id).map(|d| d.text.clone()).unwrap_or_default()
        } else {
            self.new_thread_draft.text.clone()
        }
    }

    pub fn current_mentions(&self) -> &[ComposerMentionChip]
    {
        if let Some(active) = &self.active_thread {
            self.drafts.get(&active.summary.id).map(|d| d.mentions.as_slice()).unwrap_or(&[])
        } else {
            &self.new_thread_draft.mentions
        }
    }

    pub fn add_composer_mention(&mut self, chip: ComposerMentionChip)
    {
        let list = if let Some(active) = &self.active_thread {
            &mut self.drafts.entry(active.summary.id.clone()).or_default().mentions
        } else {
            &mut self.new_thread_draft.mentions
        };
        if !list.iter().any(|c| c.kind == chip.kind) {
            list.push(chip);
        }
    }

    pub fn remove_composer_mention(&mut self, chip_id: &str)
    {
        if let Some(active) = &self.active_thread {
            if let Some(d) = self.drafts.get_mut(&active.summary.id) {
                d.mentions.retain(|c| c.id != chip_id);
            }
        } else {
            self.new_thread_draft.mentions.retain(|c| c.id != chip_id);
        }
    }

    /// Unified Composer submit handler (`SB-03`, `CP-03`, `CP-04`, `CP-10`, `D5`):
    /// - Executes local workspace & ephemeral control commands (`/files`, `/diff`, `/browser`,
    ///   `/new`, `/fork`, `/schedule`, `/clear`, `/model`, `/thinking`, `/name`) without polluting chat bubbles
    /// - Lazily persists `NewThreadDraft` on first real user message
    /// - Expands `@` / `$` / `#` mention chips into structured context preamble
    pub fn submit_composer_input(&mut self, raw_text: String) -> Result<ComposerSubmitOutcome, RpcError>
    {
        self.submit_composer_input_with_mode(raw_text, false)
    }

    pub fn submit_composer_input_with_mode(&mut self, raw_text: String, immediate: bool) -> Result<ComposerSubmitOutcome, RpcError>
    {
        let trimmed = raw_text.trim();
        let has_attachments = !self.current_attachments().is_empty();
        let has_browser_annos = match &self.active_thread {
            Some(t) => self.drafts.get(&t.summary.id).is_some_and(|d| !d.browser_annotations.is_empty()),
            None => !self.new_thread_draft.browser_annotations.is_empty(),
        };
        if trimmed.is_empty() && !has_attachments && !has_browser_annos {
            return Ok(ComposerSubmitOutcome::Empty);
        }
        if let Some(cmd_rest) = trimmed.strip_prefix('/') {
            let mut parts = cmd_rest.splitn(2, char::is_whitespace);
            let cmd = parts.next().unwrap_or("").to_ascii_lowercase();
            let arg = parts.next().map(str::trim).unwrap_or("");
            match cmd.as_str() {
                "new" | "clear" => {
                    let space = self.new_thread_draft.space;
                    let gid = self.new_thread_draft.group_id.clone();
                    let pid = self.new_thread_draft.project_id.clone();
                    self.enter_new_thread_draft(space, gid, pid);
                    if cmd == "clear" {
                        self.push_toast(ToastLevel::Info, crate::i18n::text(self.language, "toast.cleared_draft"));
                    }
                    return Ok(ComposerSubmitOutcome::HandledWorkspaceCommand);
                }
                "model" => {
                    if arg.is_empty() {
                        return Ok(ComposerSubmitOutcome::OpenAgentModelPicker);
                    }
                    let agent = self.selected_composer_agent();
                    let matched = agent
                        .and_then(|a| self.agent_models.get(&a))
                        .and_then(|list| {
                            let q = arg.to_ascii_lowercase();
                            list.iter()
                                .find(|m| m.id.eq_ignore_ascii_case(arg) || m.display_name.eq_ignore_ascii_case(arg))
                                .or_else(|| {
                                    list.iter()
                                        .find(|m| m.id.to_ascii_lowercase().contains(&q) || m.display_name.to_ascii_lowercase().contains(&q))
                                })
                                .map(|m| m.id.clone())
                        })
                        .unwrap_or_else(|| arg.to_owned());
                    self.select_composer_model(matched.clone());
                    self.push_toast(ToastLevel::Success, format!("{} {matched}", crate::i18n::text(self.language, "toast.model_switched")));
                    return Ok(ComposerSubmitOutcome::HandledWorkspaceCommand);
                }
                "thinking" | "effort" => {
                    if arg.is_empty() {
                        return Ok(ComposerSubmitOutcome::OpenAgentModelPicker);
                    }
                    let level = arg.to_ascii_lowercase();
                    self.select_composer_thinking(Some(level.clone()));
                    self.push_toast(ToastLevel::Success, format!("{} {level}", crate::i18n::text(self.language, "toast.thinking_switched")));
                    return Ok(ComposerSubmitOutcome::HandledWorkspaceCommand);
                }
                "name" | "rename" if !arg.is_empty() => {
                    if let Some(tid) = self.active_thread.as_ref().map(|t| t.summary.id.clone()) {
                        let _ = self.update_thread_meta(&tid, Some(arg.to_owned()), None, None);
                        self.push_toast(ToastLevel::Success, crate::i18n::text(self.language, "toast.thread_renamed"));
                    }
                    return Ok(ComposerSubmitOutcome::HandledWorkspaceCommand);
                }
                "files" => {
                    let _ = self.open_right_tool(InspectorTab::Files);
                    return Ok(ComposerSubmitOutcome::HandledWorkspaceCommand);
                }
                "diff" => {
                    let _ = self.open_right_tool(InspectorTab::Diff);
                    return Ok(ComposerSubmitOutcome::HandledWorkspaceCommand);
                }
                "browser" => {
                    let _ = self.open_right_tool(InspectorTab::Browser);
                    if !arg.is_empty() {
                        let _ = self.navigate_browser(arg.to_owned());
                    }
                    return Ok(ComposerSubmitOutcome::HandledWorkspaceCommand);
                }
                "terminal" => {
                    let _ = self.open_right_tool(InspectorTab::Terminal);
                    return Ok(ComposerSubmitOutcome::HandledWorkspaceCommand);
                }
                "side" => {
                    let _ = self.open_right_tool(InspectorTab::SideChat);
                    return Ok(ComposerSubmitOutcome::HandledWorkspaceCommand);
                }
                "fork" => {
                    if self.active_thread.is_some() {
                        let _ = self.fork_active_thread();
                    }
                    return Ok(ComposerSubmitOutcome::HandledWorkspaceCommand);
                }
                "schedule" => {
                    return Ok(ComposerSubmitOutcome::OpenScheduleModal);
                }
                "compact" => {
                    if self.active_thread.is_none() {
                        self.push_toast(ToastLevel::Info, crate::i18n::text(self.language, "toast.nothing_to_compact"));
                        return Ok(ComposerSubmitOutcome::HandledWorkspaceCommand);
                    }
                    self.send_turn(raw_text)?;
                    return Ok(ComposerSubmitOutcome::SentTurn);
                }
                _ => {}
            }
        }

        // Persist NewThreadDraft lazily upon first message (`SB-03` Decision A1 / `D13`)
        let mut created_fresh_thread_id: Option<String> = None;
        if self.active_thread.is_none() {
            let agent = self.selected_composer_agent().ok_or_else(|| {
                let err = RpcError::new(RpcErrorCode::InvalidRequest, "no Agents enabled on this Host; enable one in Settings → Agents");
                let msg = crate::i18n::format_user_error(&err, self.language);
                self.push_toast(ToastLevel::Warning, msg);
                err
            })?;
            let draft = self.new_thread_draft.clone();
            let branch = if draft.worktree_branch.trim().is_empty() {
                None
            } else {
                Some(draft.worktree_branch.trim().to_owned())
            };
            let initial_title = akmux_protocol::sanitize_user_message(&raw_text)
                .and_then(|s| s.lines().find(|l| !l.trim().is_empty()).map(|l| l.trim().chars().take(60).collect::<String>()))
                .filter(|s| !s.is_empty())
                .or_else(|| draft.attachments.first().map(|a| a.file_name.clone()));
            let created = self.create_thread_with_options_and_title(
                agent,
                initial_title,
                draft.space,
                draft.group_id,
                draft.project_id,
                draft.create_subdir,
                draft.use_worktree,
                branch,
                draft.model,
                draft.thinking,
            )?;
            created_fresh_thread_id = Some(created.summary.id.clone());
            let td = self.drafts.entry(created.summary.id.clone()).or_default();
            td.mentions = std::mem::take(&mut self.new_thread_draft.mentions);
            td.attachments = std::mem::take(&mut self.new_thread_draft.attachments);
            td.browser_annotations = std::mem::take(&mut self.new_thread_draft.browser_annotations);
        }

        if let Err(err) = self.send_turn_with_mode(raw_text, immediate) {
            // If sending the very first message fails before a real CLI session exists,
            // clean up the just-created empty thread so no orphan `"New ... Thread"` remains!
            if let Some(tid) = created_fresh_thread_id {
                if let Some(draft) = self.drafts.remove(&tid) {
                    self.new_thread_draft.text = draft.text;
                    self.new_thread_draft.mentions = draft.mentions;
                    self.new_thread_draft.attachments = draft.attachments;
                    self.new_thread_draft.browser_annotations = draft.browser_annotations;
                }
                let _ = self.delete_thread_with_mode(&tid, false);
            }
            return Err(err);
        }
        Ok(ComposerSubmitOutcome::SentTurn)
    }

    pub fn send_turn(&mut self, text: String) -> Result<(), RpcError>
    {
        self.send_turn_with_mode(text, false)
    }

    pub fn send_turn_with_mode(&mut self, text: String, force_immediate: bool) -> Result<(), RpcError>
    {
        let client = self.active_client().ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, "no active host"))?;
        let thread_id = self
            .active_thread
            .as_ref()
            .map(|t| t.summary.id.clone())
            .ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "no active thread selected"))?;

        let (mut attachments_backup, browser_annotations, mentions, model, reasoning_effort) = self
            .drafts
            .get_mut(&thread_id)
            .map(|d| {
                let atts = std::mem::take(&mut d.attachments);
                let annos = std::mem::take(&mut d.browser_annotations);
                let ments = std::mem::take(&mut d.mentions);
                (atts, annos, ments, d.model.clone(), d.reasoning_effort.clone())
            })
            .unwrap_or_default();
        if text.trim().is_empty() && attachments_backup.is_empty() && browser_annotations.is_empty() {
            return Ok(());
        }
        let attachment_ids = match self.stage_draft_attachments(client.as_ref(), &thread_id, &mut attachments_backup) {
            Ok(ids) => ids,
            Err(err) => {
                let d = self.drafts.entry(thread_id).or_default();
                d.attachments = attachments_backup;
                d.browser_annotations = browser_annotations;
                d.mentions = mentions;
                d.text = text;
                let _ = self.record_error::<()>(Err(err.clone()));
                return Err(err);
            }
        };

        if mentions.iter().any(|m| matches!(m.kind, ComposerMentionKind::GitDiff)) && self.diff_patch.is_empty() {
            let _ = self.refresh_active_diff();
        }
        let browser_url = self
            .browser_session
            .as_ref()
            .and_then(|s| s.tabs.iter().find(|t| t.active).or_else(|| s.tabs.first()))
            .map(|t| t.url.as_str());
        let mut browser_errs: Vec<String> = self
            .browser_console_entries
            .iter()
            .filter(|c| matches!(c.level, BrowserConsoleLevel::Error | BrowserConsoleLevel::Warning))
            .map(|c| format!("[{:?}] {}", c.level, c.message))
            .collect();
        browser_errs.extend(self.browser_network_errors.iter().cloned());

        let final_text = assemble_prompt_with_mentions(&text, &mentions, &self.diff_patch, browser_url, &browser_errs);

        let permission_mode = Some(self.selected_composer_permission());
        let immediate = force_immediate || self.preferences.follow_up_mode == crate::preferences::FollowUpMode::Steer;
        let res = client.call(RpcRequest::SendTurn(Box::new(SendTurnParams {
            thread_id: thread_id.clone(),
            text: final_text.clone(),
            attachment_ids,
            browser_annotations: browser_annotations.clone(),
            model,
            reasoning_effort,
            permission_mode,
            immediate,
        })));
        let resp = match self.record_error(res) {
            Ok(resp) => resp,
            Err(err) => {
                if err.diagnostic == Some(DiagnosticCode::SessionLockedInOtherApp) {
                    if let Some(active) = self.active_thread.as_mut() {
                        if active.summary.id == thread_id {
                            active.locked_in_other_app = true;
                        }
                    }
                }
                let d = self.drafts.entry(thread_id).or_default();
                d.attachments = attachments_backup;
                d.browser_annotations = browser_annotations;
                d.mentions = mentions;
                d.text = text;
                return Err(err);
            }
        };
        if let Some(d) = self.drafts.get_mut(&thread_id) {
            d.text.clear();
        }
        self.new_thread_draft.text.clear();
        self.thread_cache.remove(&thread_id);
        if let RpcResponse::TurnQueued { turn_id, queued_position, .. } = resp {
            if queued_position > 0 {
                self.queued_draft_overrides.insert(turn_id.clone(), (text, mentions));
                if let Some(active) = self.active_thread.as_mut() {
                    if active.summary.id == thread_id {
                        if !active.queued_turns.iter().any(|q| q.turn_id == turn_id) {
                            active.queued_turns.push(QueuedTurnPreview {
                                turn_id,
                                text: final_text,
                                attachments: attachments_backup,
                                browser_annotations,
                            });
                        }
                        active.queued_turn_count = active.queued_turns.len() as u32;
                    }
                }
                return Ok(());
            }
            // Optimistically update active thread + sidebar immediately without a blocking GetThread
            // round-trip (`#6`, `#7`); live daemon events smoothly reconcile streaming deltas.
            let steered_in_place = immediate
                && self
                    .active_thread
                    .as_ref()
                    .filter(|t| t.summary.id == thread_id)
                    .is_some_and(|t| matches!(t.summary.active_turn_status, Some(TurnStatus::Running | TurnStatus::WaitingApproval)));
            if !steered_in_place {
                let is_compact = akmux_protocol::extract_compact_instructions(&final_text).is_some() && attachments_backup.is_empty() && browser_annotations.is_empty();
                let item = if is_compact {
                    CanonicalTimelineItem::ContextCompaction {
                        id: format!("cmp-{turn_id}"),
                        status: ToolCallStatus::Running,
                        tokens_before: None,
                        tokens_after: None,
                        error: None,
                    }
                } else {
                    CanonicalTimelineItem::UserMessage {
                        id: format!("u-{turn_id}"),
                        text: final_text,
                        attachments: attachments_backup,
                        browser_annotations,
                    }
                };
                if let Some(active) = self.active_thread.as_mut().filter(|t| t.summary.id == thread_id) {
                    if !active.turns.iter().any(|t| t.id == turn_id) {
                        active.turns.push(Turn {
                            id: turn_id,
                            parent_turn_id: None,
                            branch_info: None,
                            status: TurnStatus::Running,
                            started_at: chrono::Utc::now().to_rfc3339(),
                            completed_at: None,
                            items: vec![item],
                            error: None,
                        });
                    }
                    active.summary.active_turn_status = Some(TurnStatus::Running);
                    active.summary.is_live = true;
                }
                if let Some(sum) = self.threads.iter_mut().find(|t| t.id == thread_id) {
                    sum.active_turn_status = Some(TurnStatus::Running);
                    sum.is_live = true;
                    sum.attention = AttentionState::None;
                }
            }
        }
        self.pending_scroll_to_bottom = true;
        let _ = self.poll_events();
        Ok(())
    }
}
