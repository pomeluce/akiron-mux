//! Workspace navigation, scroll memory, anchor bounds, inline rename, pickers, and composer submission.

use akmux_protocol::*;
use gpui_kit::*;

use super::automations;
use super::{ActiveOverlay, AkironMuxApp, InlineRenameTarget, SavedThreadScroll};
use crate::i18n;
use crate::state::{ComposerSubmitOutcome, InspectorTab, SettingsSection, ShellMode, ToastLevel};

impl AkironMuxApp
{
    /// Zero-cost bounds tracker placed inside any button that anchors an upward/downward/context popover (`D3`, `D10`).
    pub(in crate::ui) fn anchor_tracker(&self, name: impl Into<String>) -> AnyElement
    {
        let key = name.into();
        let slot = self.anchor_bounds.clone();
        canvas(
            move |bounds, _, _| {
                if let Ok(mut map) = slot.lock() {
                    map.insert(key.clone(), bounds);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    pub(in crate::ui) fn get_anchor_bounds(&self, name: &str) -> Option<Bounds<Pixels>>
    {
        self.anchor_bounds.lock().ok().and_then(|m| m.get(name).copied())
    }

    pub(in crate::ui) fn get_window_size(&self) -> Size<Pixels>
    {
        self.window_bounds.lock().map(|b| b.size).unwrap_or_else(|_| size(px(1280.), px(820.)))
    }

    pub(in crate::ui) fn persist_composer_draft(&mut self, cx: &App)
    {
        let text = self.composer_input.read(cx).value().to_string();
        self.state.save_composer_text(text);
    }

    pub(in crate::ui) fn restore_composer_draft(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let text = self.state.current_composer_text();
        self.composer_history.reset_browsing();
        self.composer_input.update(cx, |i, cx| i.set_value(text, window, cx));
        self.trigger_selected_index = 0;
        self.trigger_last_key.clear();
        self.trigger_dismissed_key = None;
    }

    /// Captures the active thread's scroll offset while `timeline-scroll` is mounted (`#12`).
    pub(in crate::ui) fn capture_active_thread_scroll(&mut self)
    {
        if self.state.shell_mode != ShellMode::Workspace || self.scroll_restore_guard_frames > 0 || self.pending_scroll_restore.is_some() || self.state.pending_scroll_to_bottom {
            return;
        }
        let Some(tid) = self.state.active_thread.as_ref().map(|t| t.summary.id.clone()) else {
            return;
        };
        let max_y = f32::from(self.timeline_scroll_handle.max_offset().y);
        if max_y <= 1.0 {
            return;
        }
        let cur_y = f32::from(self.timeline_scroll_handle.offset().y).clamp(-max_y, 0.0);
        let pinned_to_bottom = (max_y + cur_y) <= 48.0;
        self.thread_scroll_positions.insert(
            tid,
            SavedThreadScroll {
                offset_y: cur_y,
                pinned_to_bottom,
            },
        );
    }

    pub(in crate::ui) fn open_settings_preserving_scroll(&mut self, section: Option<SettingsSection>, cx: &mut Context<Self>)
    {
        self.capture_active_thread_scroll();
        self.state.open_settings(section);
        cx.notify();
    }

    pub(in crate::ui) fn toggle_automations_preserving_scroll(&mut self, cx: &mut Context<Self>)
    {
        if self.state.shell_mode == ShellMode::Automations {
            self.return_to_workspace_preserving_scroll(cx);
        } else {
            self.capture_active_thread_scroll();
            self.state.toggle_automations_mode();
            cx.notify();
        }
    }

    pub(in crate::ui) fn return_to_workspace_preserving_scroll(&mut self, cx: &mut Context<Self>)
    {
        self.active_overlay = ActiveOverlay::None;
        self.shortcut_capturing = false;
        self.state.exit_settings();
        self.state.shell_mode = ShellMode::Workspace;
        if let Some(tid) = self.state.active_thread.as_ref().map(|t| t.summary.id.clone()) {
            if let Some(saved) = self.thread_scroll_positions.get(&tid).copied() {
                self.state.pending_scroll_to_bottom = false;
                self.pending_scroll_restore = Some(saved);
                self.scroll_restore_guard_frames = 3;
            }
        }
        cx.notify();
    }

    /// Frame-rate-independent smooth fade for timeline minimap while position tracks cursor 1:1 in real time (`#5`, `#7`).
    pub(in crate::ui) fn step_minimap_animation(&mut self) -> bool
    {
        let target_i = if self.minimap_hover_pos.is_some() { 1.0_f32 } else { 0.0_f32 };
        if let Some(pos) = self.minimap_hover_pos {
            self.minimap_anim_pos = pos;
        }
        if self.state.preferences.effective_reduce_motion() {
            let changed = (self.minimap_anim_intensity - target_i).abs() > 0.001;
            self.minimap_anim_intensity = target_i;
            self.minimap_last_tick = None;
            return changed;
        }
        let di = target_i - self.minimap_anim_intensity;
        if di.abs() <= 0.008 {
            let changed = (self.minimap_anim_intensity - target_i).abs() > 0.0001;
            self.minimap_anim_intensity = target_i;
            self.minimap_last_tick = None;
            return changed;
        }
        let now = std::time::Instant::now();
        let dt = self
            .minimap_last_tick
            .map(|prev| now.duration_since(prev).as_secs_f32())
            .unwrap_or(0.016)
            .clamp(0.004, 0.08);
        self.minimap_last_tick = Some(now);
        // Fast ~65ms entry fade, smooth ~110ms exit fade independent of thread render frame rate
        let rate = if target_i > 0.5 { 28.0_f32 } else { 16.0_f32 };
        let alpha = 1.0 - (-dt * rate).exp();
        self.minimap_anim_intensity = (self.minimap_anim_intensity + di * alpha).clamp(0.0, 1.0);
        true
    }

    pub(in crate::ui) fn switch_to_thread(&mut self, thread_id: &str, window: &mut Window, cx: &mut Context<Self>)
    {
        self.capture_active_thread_scroll();
        self.persist_composer_draft(cx);
        self.timeline_visible_tail_limit = 60;
        self.thread_load_seq = self.thread_load_seq.wrapping_add(1);
        let req_seq = self.thread_load_seq;

        // Instant <1ms switch when cached locally, plus silent background revalidation so
        // external CLI lock status and new CLI messages/compactions sync immediately (`#1`, `#7`).
        if self.state.try_select_thread_cached(thread_id) {
            self.loading_thread_id = None;
            self.finish_thread_switch_ui(thread_id, window, cx);
            self.spawn_silent_thread_revalidation(thread_id, cx);
            return;
        }

        // Non-blocking background `GetThread` fetch so large history files never freeze the GPUI main thread (`#7`).
        let Some(client) = self.state.active_client() else {
            return;
        };
        self.loading_thread_id = Some(thread_id.to_owned());
        self.state.shell_mode = ShellMode::Workspace;
        let tid_owned = thread_id.to_owned();
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let tid_rpc = tid_owned.clone();
            let res = cx
                .background_executor()
                .spawn(async move { client.call(RpcRequest::GetThread { thread_id: tid_rpc }) })
                .await;

            let post_agent_cwd = this
                .update_in(cx, |app, window, cx| {
                    if app.thread_load_seq != req_seq {
                        return None;
                    }
                    app.loading_thread_id = None;
                    match res {
                        Ok(RpcResponse::Thread(thread)) => {
                            let agent = thread.summary.agent;
                            let cwd = Some(thread.summary.cwd.clone());
                            app.state.apply_fetched_thread(*thread, false);
                            app.finish_thread_switch_ui(&tid_owned, window, cx);
                            if app.state.inspector_open {
                                match app.state.inspector_tab {
                                    InspectorTab::Files => {
                                        let _ = app.state.refresh_workspace_dir(None);
                                    }
                                    InspectorTab::Diff => {
                                        let _ = app.state.refresh_active_diff();
                                    }
                                    _ => {}
                                }
                            }
                            let need_models = app.state.enabled_agents.contains(&agent) && !app.state.agent_models.contains_key(&agent);
                            let need_slash = app.state.enabled_agents.contains(&agent) && !app.state.slash_commands_cache.contains_key(&(agent, cwd.clone()));
                            cx.notify();
                            if need_models || need_slash {
                                app.state.active_client().map(|c| (c, agent, cwd, need_models, need_slash))
                            } else {
                                if let Some(cached_cmds) = app.state.slash_commands_cache.get(&(agent, cwd)).cloned() {
                                    app.state.slash_commands = cached_cmds;
                                }
                                None
                            }
                        }
                        Ok(_) => None,
                        Err(err) => {
                            let msg = i18n::format_user_error(&err, app.state.language);
                            app.state.push_toast(ToastLevel::Error, msg);
                            cx.notify();
                            None
                        }
                    }
                })
                .ok()
                .flatten();

            if let Some((c, agent, cwd, need_models, need_slash)) = post_agent_cwd {
                let (models_opt, cmds_opt) = cx
                    .background_executor()
                    .spawn(async move {
                        let m = if need_models {
                            match c.call(RpcRequest::ListAgentModels { agent }) {
                                Ok(RpcResponse::AgentModels(list)) => Some(list),
                                _ => None,
                            }
                        } else {
                            None
                        };
                        let cmds = if need_slash {
                            match c.call(RpcRequest::ListSlashCommands(ListSlashCommandsParams { agent, cwd: cwd.clone() })) {
                                Ok(RpcResponse::SlashCommands(list)) => Some((cwd, list)),
                                _ => None,
                            }
                        } else {
                            None
                        };
                        (m, cmds)
                    })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if let Some(list) = models_opt {
                        app.state.agent_models.insert(agent, list);
                    }
                    if let Some((c_key, list)) = cmds_opt {
                        app.state.slash_commands = list.clone();
                        app.state.slash_commands_cache.insert((agent, c_key), list);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn finish_thread_switch_ui(&mut self, thread_id: &str, window: &mut Window, cx: &mut Context<Self>)
    {
        self.state.update_preferences(|pr| pr.last_opened_thread_id = Some(thread_id.to_owned()));
        if let Some(saved) = self.thread_scroll_positions.get(thread_id).copied() {
            self.state.pending_scroll_to_bottom = false;
            self.pending_scroll_restore = Some(saved);
            self.scroll_restore_guard_frames = 3;
        } else {
            self.pending_scroll_restore = None;
            self.scroll_restore_guard_frames = 2;
        }
        self.minimap_hovered_idx = None;
        self.minimap_hover_pos = None;
        self.minimap_anim_intensity = 0.0;
        self.editing_message_target = None;
        self.restore_composer_draft(window, cx);
    }

    pub(in crate::ui) fn switch_to_new_draft(&mut self, space: ThreadSpace, group_id: Option<String>, project_id: Option<String>, window: &mut Window, cx: &mut Context<Self>)
    {
        self.capture_active_thread_scroll();
        self.persist_composer_draft(cx);
        self.state.enter_new_thread_draft(space, group_id, project_id);
        self.pending_scroll_restore = None;
        self.minimap_hovered_idx = None;
        self.minimap_hover_pos = None;
        self.minimap_anim_intensity = 0.0;
        self.editing_message_target = None;
        self.restore_composer_draft(window, cx);
    }

    pub(in crate::ui) fn start_inline_rename(&mut self, target: InlineRenameTarget, current_value: String, window: &mut Window, cx: &mut Context<Self>)
    {
        self.active_overlay = ActiveOverlay::None;
        self.inline_rename_target = Some(target);
        self.inline_name_input.update(cx, |i, cx| {
            i.set_value(current_value, window, cx);
            i.focus(window, cx);
        });
        cx.notify();
    }

    pub(in crate::ui) fn commit_inline_rename(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let Some(target) = self.inline_rename_target.take() else {
            return;
        };
        let next = self.inline_name_input.read(cx).value().trim().to_owned();
        if !next.is_empty() {
            match target {
                InlineRenameTarget::SidebarGroup(gid) => {
                    let _ = self.state.rename_session_group(&gid, &next);
                }
                InlineRenameTarget::SidebarThread(tid) | InlineRenameTarget::TopThreadTitle(tid) => {
                    let _ = self.state.update_thread_meta(&tid, Some(next), None, None);
                }
            }
        }
        self.inline_name_input.update(cx, |i, cx| i.set_value("", window, cx));
        cx.notify();
    }

    pub(in crate::ui) fn cancel_inline_rename(&mut self, cx: &mut Context<Self>)
    {
        if self.inline_rename_target.take().is_some() {
            cx.notify();
        }
    }

    pub(in crate::ui) fn copy_to_clipboard(&mut self, text: String, notice: &str, cx: &mut Context<Self>)
    {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.state.push_toast(ToastLevel::Success, notice);
        cx.notify();
    }

    pub(in crate::ui) fn open_agent_model_picker(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        if self.state.enabled_agents.is_empty() {
            self.state.open_settings(Some(SettingsSection::Agents));
            cx.notify();
            return;
        }
        let focused = self.state.selected_composer_agent().or_else(|| self.state.enabled_agents.first().copied());
        self.picker_focused_agent = focused;
        // Pre-fetch model lists for all enabled agents once so hovering across agents never blocks or jitters.
        let enabled_snapshot = self.state.enabled_agents.clone();
        for a in enabled_snapshot {
            let _ = self.state.refresh_agent_models(a);
        }
        self.picker_focused_model = self.state.selected_composer_model().or_else(|| {
            focused
                .and_then(|a| self.state.agent_models.get(&a))
                .and_then(|list| list.iter().find(|m| m.is_default).or_else(|| list.first()))
                .map(|m| m.id.clone())
        });
        self.model_search_input.update(cx, |i, cx| i.set_value("", window, cx));
        self.active_overlay = ActiveOverlay::ComposerAgentModelPicker;
        cx.notify();
    }

    pub(in crate::ui) fn open_side_chat_agent_model_picker(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        if self.state.enabled_agents.is_empty() {
            self.state.open_settings(Some(SettingsSection::Agents));
            cx.notify();
            return;
        }
        self.state.seed_side_chat_defaults_from_composer();
        let focused = self.state.selected_side_chat_agent().or_else(|| self.state.enabled_agents.first().copied());
        self.picker_focused_agent = focused;
        let enabled_snapshot = self.state.enabled_agents.clone();
        for a in enabled_snapshot {
            let _ = self.state.refresh_agent_models(a);
        }
        self.picker_focused_model = self.state.selected_side_chat_model().or_else(|| {
            focused
                .and_then(|a| self.state.agent_models.get(&a))
                .and_then(|list| list.iter().find(|m| m.is_default).or_else(|| list.first()))
                .map(|m| m.id.clone())
        });
        self.model_search_input.update(cx, |i, cx| i.set_value("", window, cx));
        self.active_overlay = ActiveOverlay::SideChatAgentModelPicker;
        cx.notify();
    }

    pub(in crate::ui) fn submit_composer_from_ui(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let raw = self.composer_input.read(cx).value().to_string();
        if raw.trim().is_empty() {
            return;
        }
        match self.state.submit_composer_input(raw.clone()) {
            Ok(ComposerSubmitOutcome::Empty) => {}
            Ok(ComposerSubmitOutcome::OpenScheduleModal) => {
                self.composer_history.reset_browsing();
                self.composer_input.update(cx, |inp, cx| inp.set_value("", window, cx));
                self.open_thread_schedule_modal(window, cx);
            }
            Ok(ComposerSubmitOutcome::OpenAgentModelPicker) => {
                self.composer_history.reset_browsing();
                self.composer_input.update(cx, |inp, cx| inp.set_value("", window, cx));
                self.open_agent_model_picker(window, cx);
            }
            Ok(ComposerSubmitOutcome::SentTurn) => {
                self.composer_history.record_submitted(&raw);
                self.pending_scroll_restore = None;
                self.composer_input.update(cx, |inp, cx| inp.set_value("", window, cx));
                self.trigger_selected_index = 0;
                self.trigger_last_key.clear();
                self.trigger_dismissed_key = None;
            }
            Ok(ComposerSubmitOutcome::HandledWorkspaceCommand) => {
                self.composer_history.reset_browsing();
                self.pending_scroll_restore = None;
                self.composer_input.update(cx, |inp, cx| inp.set_value("", window, cx));
                self.trigger_selected_index = 0;
                self.trigger_last_key.clear();
                self.trigger_dismissed_key = None;
            }
            Err(_) => {}
        }
        cx.notify();
    }

    pub(in crate::ui) fn open_thread_schedule_modal(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let lang = self.state.language;
        let ws = self.state.host_workspace_settings.clone();
        let (active_agent, active_model, active_effort, active_id) = match self.state.active_thread.as_ref() {
            Some(t) => (Some(t.summary.agent), t.model.clone(), t.reasoning_effort.clone(), Some(t.summary.id.clone())),
            None => (None, None, None, None),
        };
        let agent = active_agent
            .or_else(|| self.state.selected_composer_agent())
            .or_else(|| self.state.enabled_agents.first().copied())
            .unwrap_or(AgentKind::Codex);
        if !self.state.agent_models.contains_key(&agent) {
            let _ = self.state.refresh_agent_models(agent);
        }
        self.schedule_ui.draft = automations::ScheduleEditorDraft {
            agent,
            model: active_model.or_else(|| self.state.selected_composer_model()),
            reasoning_effort: active_effort.or_else(|| self.state.selected_composer_thinking()),
            new_chat_each_run: active_id.is_none(),
            bound_thread_id: active_id,
            workspace_inspection_enabled: ws.schedule_default_workspace_mcp,
            unattended: ws.schedule_default_unattended,
            missed_run: ws.schedule_default_missed_run,
            ..Default::default()
        };
        let (def_title, def_prompt) = match lang {
            i18n::Language::ZhCn => ("每日会话总结", "请检索最近所有已启用 Agent 的会话进展，并结合本对话补充内容输出结构化总结。"),
            i18n::Language::English => (
                "Daily Thread Summary",
                "Review recent agent threads and combine with notes in this conversation to produce a structured summary.",
            ),
        };
        self.schedule_ui.title_input.update(cx, |i, cx| {
            i.set_value(def_title, window, cx);
            i.focus(window, cx);
        });
        self.schedule_ui.prompt_input.update(cx, |i, cx| i.set_value(def_prompt, window, cx));
        self.schedule_ui.cron_input.update(cx, |i, cx| i.set_value("0 18 * * 1-5", window, cx));
        self.active_overlay = ActiveOverlay::ThreadScheduleModal;
        cx.notify();
    }

    pub(in crate::ui) fn toggle_inspector_tab(&mut self, tab: InspectorTab)
    {
        if self.state.inspector_open && self.state.inspector_tab == tab {
            self.state.inspector_open = false;
            return;
        }
        let _ = self.state.open_right_tool(tab);
    }
}
