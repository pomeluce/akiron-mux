//! GPUI input event subscriptions and deferred/live background polling loops.

use std::time::Duration;

use gpui_kit::component::color_picker::ColorPickerEvent;
use gpui_kit::component::input::InputEvent;
use gpui_kit::component::slider::SliderEvent;
use gpui_kit::*;

use super::{ActiveOverlay, AkironMuxApp};
use crate::browser_viewport::peek_cef_shm_seq;
use crate::composer_triggers::ActiveTrigger;
use crate::i18n;
use crate::preferences::{SendShortcutMode, StartupScreenMode};
use crate::state::{InspectorTab, SettingsSection, ShellMode, ToastLevel};

impl AkironMuxApp
{
    pub(in crate::ui) fn install_input_subscriptions(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let mut subs = Vec::new();
        subs.push(cx.subscribe_in(&self.composer_input, window, |this, state, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                let (updated_text, updated_cursor) = {
                    let s = state.read(cx);
                    let t = s.value().to_string();
                    let c = s.cursor().min(t.len());
                    (t, c)
                };
                this.composer_history.on_text_changed(&updated_text);
                this.sync_trigger_selection_for_text(&updated_text, updated_cursor);
                if let Some((ActiveTrigger::Mention { query, .. }, _)) = crate::composer_triggers::detect_active_trigger_at(&updated_text, updated_cursor) {
                    let _ = this.state.search_workspace_files(&query);
                }
                cx.notify();
            }
            InputEvent::PressEnter { secondary, shift } => {
                if !*shift && !*secondary && this.try_accept_active_trigger_item(window, cx) {
                    return;
                }
                // Approval / Question interaction cards always take priority over composer send (`#9`).
                if !*shift && !*secondary && this.try_confirm_floating_interaction_card(window, cx) {
                    return;
                }
                let should_send = match this.state.preferences.send_shortcut {
                    SendShortcutMode::EnterToSend | SendShortcutMode::CtrlEnterNewline => !*shift && !*secondary,
                    SendShortcutMode::ModEnterToSend => *secondary,
                };
                if should_send {
                    this.submit_composer_from_ui(window, cx);
                }
            }
            _ => {}
        }));
        subs.push(cx.subscribe_in(&self.question_other_input, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                this.sync_active_question_custom_text(cx);
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                this.advance_or_submit_question_card(window, cx);
            }
            _ => {}
        }));
        subs.push(cx.subscribe_in(&self.right_search_input, window, |this, state, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                let q = state.read(cx).value().trim().to_owned();
                if !q.is_empty() {
                    let _ = this.state.open_browser_from_query(q);
                    this.sync_browser_url_input_from_state(window, cx);
                    state.update(cx, |i, cx| i.set_value("", window, cx));
                    cx.notify();
                }
            }
        }));
        subs.push(cx.subscribe_in(&self.side_chat_input, window, |this, _, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { secondary, shift } = event {
                let should_send = match this.state.preferences.send_shortcut {
                    SendShortcutMode::EnterToSend | SendShortcutMode::CtrlEnterNewline => !*shift && !*secondary,
                    SendShortcutMode::ModEnterToSend => *secondary,
                };
                if should_send {
                    this.submit_side_chat_from_ui(window, cx);
                }
            }
        }));
        subs.push(cx.subscribe_in(&self.browser_url_input, window, |this, state, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                let url = state.read(cx).value().to_string();
                let target = if url.trim().is_empty() { "http://127.0.0.1:5173".into() } else { url };
                let _ = this.state.navigate_browser(target);
                this.sync_browser_url_input_from_state(window, cx);
                cx.notify();
            }
        }));
        subs.push(cx.subscribe_in(&self.browser_find_input, window, |this, state, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
                let q = state.read(cx).value().to_string();
                let _ = this.state.browser_find_in_page(q, true);
                cx.notify();
            }
        }));
        subs.push(cx.subscribe_in(&self.commit_input, window, |this, state, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                let msg = state.read(cx).value().to_string();
                if !msg.trim().is_empty() {
                    state.update(cx, |inp, cx| inp.set_value("", window, cx));
                    let _ = this.state.commit_active_diff(msg);
                    cx.notify();
                }
            }
        }));
        subs.push(cx.subscribe_in(&self.files_search_input, window, |this, state, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                let q = state.read(cx).value().to_string();
                let _ = this.state.search_workspace_files(&q);
                cx.notify();
            }
        }));
        subs.push(cx.subscribe_in(&self.skill_ui.new_file_input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.confirm_skill_editor_add(window, cx);
                cx.notify();
            }
        }));
        subs.push(cx.subscribe_in(&self.inline_name_input, window, |this, state, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                if this.inline_rename_target.is_some() {
                    this.commit_inline_rename(window, cx);
                    return;
                }
                let name = state.read(cx).value().trim().to_owned();
                if !name.is_empty() && matches!(this.active_overlay, ActiveOverlay::NewGroupPopover { .. }) {
                    let _ = this.state.create_session_group(&name);
                    this.active_overlay = ActiveOverlay::None;
                    state.update(cx, |inp, cx| inp.set_value("", window, cx));
                    cx.notify();
                }
            }
        }));
        subs.push(cx.subscribe_in(&self.contrast_slider, window, |this, _, event: &SliderEvent, _, cx| {
            let val = match event {
                SliderEvent::Change(v) | SliderEvent::Release(v) => v.end().round().clamp(0.0, 100.0) as u8,
            };
            if this.state.preferences.contrast_level != val {
                this.state.update_preferences(|pr| {
                    pr.contrast_level = val;
                    pr.high_contrast = val >= 75;
                });
                cx.notify();
            }
        }));
        subs.push(cx.subscribe_in(&self.bg_color_picker, window, |this, _, event: &ColorPickerEvent, _, cx| {
            let ColorPickerEvent::Change(color) = event;
            let rgb_opt = color.map(hsla_to_rgb_u32);
            let is_dark = this.palette().is_dark;
            this.state.update_preferences(|pr| {
                if pr.separate_light_dark {
                    if is_dark {
                        pr.dark_bg_override = rgb_opt;
                    } else {
                        pr.light_bg_override = rgb_opt;
                    }
                } else {
                    pr.light_bg_override = rgb_opt;
                    pr.dark_bg_override = rgb_opt;
                }
            });
            cx.notify();
        }));
        subs.push(cx.subscribe_in(&self.fg_color_picker, window, |this, _, event: &ColorPickerEvent, _, cx| {
            let ColorPickerEvent::Change(color) = event;
            let rgb_opt = color.map(hsla_to_rgb_u32);
            let is_dark = this.palette().is_dark;
            this.state.update_preferences(|pr| {
                if pr.separate_light_dark {
                    if is_dark {
                        pr.dark_fg_override = rgb_opt;
                    } else {
                        pr.light_fg_override = rgb_opt;
                    }
                } else {
                    pr.light_fg_override = rgb_opt;
                    pr.dark_fg_override = rgb_opt;
                }
            });
            cx.notify();
        }));
        subs.push(cx.subscribe_in(&self.folder_filter_input, window, |_, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        }));
        subs.push(cx.subscribe_in(&self.dropdown_filter_input, window, |this, _, event: &InputEvent, _, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. }
                if this.active_overlay == ActiveOverlay::ThreadScheduleModal
                    && this.schedule_ui.draft.open_picker.as_deref() == Some("bound_thread")
                    && this.select_first_matching_bound_thread(cx) =>
            {
                cx.notify();
            }
            _ => {}
        }));
        for entity in [
            &self.browser_ui.ext_search_input,
            &self.browser_ui.pwd_search_input,
            &self.automations_search_input,
            &self.skill_ui.search_input,
            &self.settings_search_input,
        ] {
            subs.push(cx.subscribe_in(entity, window, |_, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }));
        }
        for entity in [
            &self.provider_ui.name_input,
            &self.provider_ui.url_input,
            &self.provider_ui.secret_input,
            &self.provider_ui.pi_provider_id_input,
            &self.provider_ui.pi_api_input,
        ] {
            subs.push(cx.subscribe_in(entity, window, |this, _, event: &InputEvent, _, _| {
                if matches!(event, InputEvent::Change) && this.state.shell_mode == ShellMode::Settings && this.state.settings_section == SettingsSection::ModelsAndProviders {
                    this.state.provider_draft_dirty = true;
                }
            }));
        }
        subs.push(cx.subscribe_in(&self.provider_ui.models_json_input, window, |this, _, event: &InputEvent, _, _| {
            if matches!(event, InputEvent::Change) && this.state.shell_mode == ShellMode::Settings && this.state.settings_section == SettingsSection::ModelsAndProviders {
                this.state.provider_draft_dirty = true;
            }
        }));
        self.install_modal_input_subscriptions(window, cx, &mut subs);
        self._subscriptions = subs;
    }

    /// Two-phase non-blocking host loader shared by startup, host switching, and startup WSL host restore.
    pub(in crate::ui) fn spawn_load_active_host_snapshots(&self, allow_auto_open_last_thread: bool, cx: &mut Context<Self>)
    {
        let Some(client) = self.state.active_client() else {
            return;
        };
        let expected_host = self.state.active_host_id.clone();
        cx.spawn(async move |this, cx| {
            let c1 = client.clone();
            let phase1 = cx
                .background_executor()
                .spawn(async move { crate::state::fetch_startup_sidebar_snapshot(c1.as_ref()) })
                .await;
            let phase2_ctx = this
                .update(cx, |app, cx| {
                    if app.state.active_host_id != expected_host {
                        return None;
                    }
                    match phase1 {
                        Err(err) => {
                            let msg = i18n::format_user_error(&err, app.state.language);
                            app.state.push_toast(ToastLevel::Warning, msg);
                            app.ws_inputs_synced_host.clear();
                            cx.notify();
                            None
                        }
                        Ok(snap) => {
                            let outdated = snap.daemon_outdated;
                            app.state.apply_startup_sidebar_snapshot(snap);
                            if let Some(info) = app.state.active_host_info() {
                                if info.protocol_version != akmux_protocol::PROTOCOL_VERSION {
                                    let msg = i18n::text(app.state.language, "toast.daemon_outdated");
                                    app.state.push_toast(ToastLevel::Warning, msg);
                                }
                            }
                            let auto_open_tid = if allow_auto_open_last_thread && app.state.preferences.startup_screen == StartupScreenMode::LastOpened {
                                app.state
                                    .preferences
                                    .last_opened_thread_id
                                    .clone()
                                    .filter(|tid| app.state.threads.iter().any(|t| t.id == *tid))
                            } else {
                                None
                            };
                            app.ws_inputs_synced_host.clear();
                            cx.notify();
                            Some((
                                app.state.enabled_agents.clone(),
                                app.state.selected_composer_agent(),
                                app.state.active_cwd(),
                                outdated,
                                auto_open_tid,
                            ))
                        }
                    }
                })
                .ok()
                .flatten();

            if let Some((enabled_agents, active_agent, cwd, outdated, auto_open_tid)) = phase2_ctx {
                if let Some(tid) = auto_open_tid {
                    let c_thr = client.clone();
                    let tid_req = tid.clone();
                    let fetched = cx
                        .background_executor()
                        .spawn(async move { c_thr.call(akmux_protocol::RpcRequest::GetThread { thread_id: tid_req }) })
                        .await;
                    if let Ok(akmux_protocol::RpcResponse::Thread(thread)) = fetched {
                        let _ = this.update(cx, |app, cx| {
                            if app.state.active_host_id == expected_host && app.state.active_thread.is_none() {
                                app.state.apply_fetched_thread(*thread, false);
                                cx.notify();
                            }
                        });
                    }
                }
                let c2 = client;
                let deferred = cx
                    .background_executor()
                    .spawn(async move { crate::state::fetch_startup_deferred_snapshot(c2.as_ref(), &enabled_agents, active_agent, cwd, outdated) })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if app.state.active_host_id == expected_host {
                        app.state.apply_startup_deferred_snapshot(deferred);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub(in crate::ui) fn switch_to_host_async(&mut self, host_id: &str, allow_auto_open_last_thread: bool, cx: &mut Context<Self>)
    {
        if self.state.switch_host_prepare(host_id).is_ok() {
            self.ws_inputs_synced_host.clear();
            self.cached_cef_shm_seq = 0;
            self.editing_message_target = None;
            self.streaming_reveal.reset();
            self.side_chat_streaming_reveal.reset();
            self.spawn_load_active_host_snapshots(allow_auto_open_last_thread, cx);
            cx.notify();
        }
    }

    pub(in crate::ui) fn spawn_background_poller(&mut self, bootstrap_hosts: bool, cx: &mut Context<Self>)
    {
        if bootstrap_hosts {
            // Kick off initial host Phase 1/2 snapshot AND Windows WSL / saved SSH auto-reconnect in parallel (`#32`).
            self.spawn_load_active_host_snapshots(true, cx);
            if cfg!(windows) {
                self.spawn_wsl_discovery(cx);
                for distro in self.state.startup_wsl_distros_to_connect() {
                    self.toggle_wsl_distro_connection(distro, true, true, cx);
                }
            }
            for saved in self.state.startup_ssh_hosts_to_connect() {
                self.connect_ssh_host_async(saved.target, saved.remote_bin, true, cx);
            }
        }
        cx.spawn(async move |this, cx| {
            let mut ticks: u32 = 0;
            let mut fast_cef_shm = false;
            let mut fast_minimap = false;
            let mut fast_streaming = false;
            loop {
                let interval_ms = if fast_cef_shm || fast_minimap || fast_streaming { 16 } else { 50 };
                cx.background_executor().timer(Duration::from_millis(interval_ms)).await;
                ticks = ticks.wrapping_add(1);
                let alive = this.update(cx, |app, cx| {
                    let shm_active_path = if app.state.inspector_open && app.state.inspector_tab == InspectorTab::Browser {
                        app.state.browser_session.as_ref().and_then(|s| s.shm_path.clone())
                    } else {
                        None
                    };
                    fast_cef_shm = shm_active_path.as_deref().is_some_and(|p| std::path::Path::new(p).is_file());
                    let shm_frame_ready = shm_active_path
                        .as_deref()
                        .and_then(|p| peek_cef_shm_seq(std::path::Path::new(p)))
                        .is_some_and(|seq| seq != app.cached_cef_shm_seq);

                    // Smooth 60 FPS audio-equalizer wave & preview glide for timeline minimap (`#5`)
                    let minimap_tick = app.step_minimap_animation();
                    fast_minimap = minimap_tick;

                    // Capture whether user is currently pinned to bottom BEFORE applying new deltas/reveal frames.
                    let main_max_y = f32::from(app.timeline_scroll_handle.max_offset().y);
                    let main_cur_y = f32::from(app.timeline_scroll_handle.offset().y);
                    let main_pinned = main_max_y <= 1.0 || (main_max_y + main_cur_y) <= 48.0 || app.state.pending_scroll_to_bottom || app.scroll_to_bottom_settle_frames > 0;

                    let side_max_y = f32::from(app.side_chat_scroll_handle.max_offset().y);
                    let side_cur_y = f32::from(app.side_chat_scroll_handle.offset().y);
                    let side_pinned = side_max_y <= 1.0 || (side_max_y + side_cur_y) <= 48.0 || app.state.side_chat_pending_scroll_to_bottom;

                    let active_running = app
                        .state
                        .active_thread
                        .as_ref()
                        .is_some_and(|t| t.summary.active_turn_status == Some(akmux_protocol::TurnStatus::Running))
                        || app
                            .state
                            .side_chat_thread
                            .as_ref()
                            .is_some_and(|t| t.summary.active_turn_status == Some(akmux_protocol::TurnStatus::Running));

                    let fast_mode = fast_cef_shm || fast_minimap || active_running || app.streaming_reveal.has_pending() || app.side_chat_streaming_reveal.has_pending();
                    let diag_period = if fast_mode { 36 } else { 12 };
                    let slow_period = if fast_mode { 60 } else { 20 };
                    let qr_tick = ticks.is_multiple_of(slow_period) && app.state.shell_mode == ShellMode::Settings && app.state.active_pairing_offer.is_some();
                    // Periodically poll live browser title/diagnostics off the UI thread with in-flight dedupe (`C3`, `L2`).
                    let brw_tick =
                        ticks.is_multiple_of(diag_period) && app.state.inspector_open && app.state.inspector_tab == InspectorTab::Browser && app.state.browser_session.is_some();
                    if brw_tick {
                        app.spawn_browser_diagnostics_poll(cx);
                    }
                    let dl_tick = ticks.is_multiple_of(slow_period) && app.state.browser_runtime_status.downloading;
                    if dl_tick {
                        app.spawn_browser_runtime_poll(cx);
                    }
                    // Never throttle event polling while streaming so CLI chunks paint with <=16ms latency.
                    let any_reveal_pending = app.streaming_reveal.has_pending() || app.side_chat_streaming_reveal.has_pending();
                    let poll_events = if fast_mode && !active_running && !any_reveal_pending {
                        ticks.is_multiple_of(3) && app.state.poll_events()
                    } else {
                        app.state.poll_events()
                    };
                    let reduce_motion = app.state.preferences.effective_reduce_motion();
                    let reveal_tick = match app.state.active_thread.as_ref() {
                        Some(t) => app.streaming_reveal.step_for_thread(&t.summary.id, &t.turns, reduce_motion),
                        None => {
                            let had = app.streaming_reveal.has_pending();
                            app.streaming_reveal.deactivate();
                            had
                        }
                    };
                    let side_reveal_tick = match app.state.side_chat_thread.as_ref() {
                        Some(t) => app.side_chat_streaming_reveal.step_for_thread(&t.summary.id, &t.turns, reduce_motion),
                        None => {
                            let had = app.side_chat_streaming_reveal.has_pending();
                            app.side_chat_streaming_reveal.deactivate();
                            had
                        }
                    };
                    if (app.state.active_timeline_grew || reveal_tick) && main_pinned {
                        app.state.pending_scroll_to_bottom = true;
                        app.pending_scroll_restore = None;
                    }
                    if (app.state.side_chat_timeline_grew || side_reveal_tick) && side_pinned {
                        app.state.side_chat_pending_scroll_to_bottom = true;
                    }
                    fast_streaming = active_running || reveal_tick || side_reveal_tick || app.streaming_reveal.has_pending() || app.side_chat_streaming_reveal.has_pending();

                    if app.state.active_thread_needs_refresh && !app.host_dispatch.thread_sync_in_flight {
                        if let Some(tid) = app.state.active_thread.as_ref().map(|t| t.summary.id.clone()) {
                            app.spawn_silent_thread_revalidation(&tid, cx);
                        } else {
                            app.state.active_thread_needs_refresh = false;
                        }
                    }
                    if ticks.is_multiple_of(slow_period) {
                        app.ensure_official_quotas_loaded(cx);
                    }
                    let mut files_auto_refreshed = false;
                    if app.state.workspace_files_dirty {
                        app.state.workspace_files_dirty = false;
                        if app.state.inspector_open && app.state.inspector_tab == InspectorTab::Files {
                            app.state.refresh_open_workspace_files_preserving_state();
                            files_auto_refreshed = true;
                        }
                    }
                    let pick_flash_tick = ticks.is_multiple_of(8)
                        && app
                            .state
                            .browser_last_picked_element
                            .as_ref()
                            .is_some_and(|(_, at)| at.elapsed() < Duration::from_millis(2400));
                    if shm_frame_ready || minimap_tick || poll_events || reveal_tick || side_reveal_tick || qr_tick || pick_flash_tick || files_auto_refreshed {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }
}

fn hsla_to_rgb_u32(color: Hsla) -> u32
{
    let rgba = Rgba::from(color);
    let ch = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    (ch(rgba.r) << 16) | (ch(rgba.g) << 8) | ch(rgba.b)
}
