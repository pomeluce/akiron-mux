//! Global desktop keyboard shortcuts and Settings key-capture filter mode (`#26`).

use gpui_kit::*;

use super::{ActiveOverlay, AkironMuxApp};
use crate::state::{BrowserSettingsSubpage, InspectorTab, SettingsSection, ShellMode};

impl AkironMuxApp
{
    pub(in crate::ui) fn handle_global_keydown(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>)
    {
        let k = ev.keystroke.key.as_str();
        // Shortcut key-capture filter mode in Settings → Keyboard Shortcuts (`#26`)
        if self.shortcut_capturing && self.state.shell_mode == ShellMode::Settings {
            if k == "escape" {
                self.shortcut_capturing = false;
                cx.notify();
                return;
            }
            if !matches!(k, "control" | "shift" | "alt" | "platform" | "meta" | "super") {
                let mut parts: Vec<String> = Vec::new();
                if ev.keystroke.modifiers.platform {
                    parts.push(if cfg!(target_os = "macos") { "⌘".into() } else { "Super+".into() });
                }
                if ev.keystroke.modifiers.control {
                    parts.push("Ctrl+".into());
                }
                if ev.keystroke.modifiers.shift {
                    parts.push("Shift+".into());
                }
                if ev.keystroke.modifiers.alt {
                    parts.push("Alt+".into());
                }
                parts.push(k.to_ascii_uppercase());
                let combo = parts.join("");
                self.shortcut_search_input.update(cx, |i, cx| i.set_value(combo, window, cx));
                self.shortcut_capturing = false;
                cx.notify();
                return;
            }
            return;
        }

        let mod_primary = if cfg!(target_os = "macos") {
            ev.keystroke.modifiers.platform
        } else {
            ev.keystroke.modifiers.control
        };

        if k == "escape" {
            if self.editing_message_target.is_some() {
                self.cancel_editing_user_message(cx);
                return;
            }
            if self.inline_rename_target.is_some() {
                self.cancel_inline_rename(cx);
                return;
            }
            if self.active_overlay == ActiveOverlay::ThreadScheduleModal && self.schedule_ui.draft.open_picker.is_some() {
                self.schedule_ui.draft.open_picker = None;
                cx.notify();
                return;
            }
            if self.active_overlay != ActiveOverlay::None {
                self.active_overlay = ActiveOverlay::None;
                cx.notify();
                return;
            }
            if self.state.browser_pick_mode {
                self.state.browser_pick_mode = false;
                self.clear_browser_hover_async(cx);
                cx.notify();
                return;
            }
            if self.state.shell_mode != ShellMode::Workspace {
                if self.state.shell_mode == ShellMode::Settings
                    && self.state.settings_section == SettingsSection::Browser
                    && self.state.browser_settings_subpage != BrowserSettingsSubpage::Main
                {
                    self.state.set_browser_settings_subpage(BrowserSettingsSubpage::Main);
                    cx.notify();
                } else {
                    self.return_to_workspace_preserving_scroll(cx);
                }
                return;
            }
            return;
        }

        if !mod_primary {
            let no_mods = !ev.keystroke.modifiers.shift && !ev.keystroke.modifiers.alt && !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform;
            let alt_only = ev.keystroke.modifiers.alt && !ev.keystroke.modifiers.shift && !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform;
            let composer_focused = self.composer_input.focus_handle(cx).is_focused(window);
            let other_input_focused = self.browser_focus_handle.is_focused(window)
                || self.terminal_focus_handle.is_focused(window)
                || self.message_edit_input.focus_handle(cx).is_focused(window)
                || self.question_other_input.focus_handle(cx).is_focused(window)
                || self.side_chat_input.focus_handle(cx).is_focused(window)
                || self.right_search_input.focus_handle(cx).is_focused(window)
                || self.browser_url_input.focus_handle(cx).is_focused(window)
                || self.browser_find_input.focus_handle(cx).is_focused(window)
                || self.files_search_input.focus_handle(cx).is_focused(window)
                || self.commit_input.focus_handle(cx).is_focused(window)
                || self.review_input.focus_handle(cx).is_focused(window);
            if !composer_focused
                && !other_input_focused
                && self.state.shell_mode == ShellMode::Workspace
                && self.active_overlay == ActiveOverlay::None
                && self.inline_rename_target.is_none()
            {
                if alt_only && k == "up" && self.try_recall_queued_turn_on_up(true, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if alt_only && k.eq_ignore_ascii_case("m") && self.state.active_thread.as_ref().is_some_and(|t| !t.queued_turns.is_empty()) {
                    let _ = self.state.send_queued_turn_now(false, None);
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if no_mods {
                    match k {
                        "f2" => {
                            if let Some((tid, title)) = self.state.active_thread.as_ref().map(|t| (t.summary.id.clone(), t.summary.title.clone())) {
                                self.start_inline_rename(crate::ui::InlineRenameTarget::SidebarThread(tid), title, window, cx);
                                cx.stop_propagation();
                                return;
                            }
                        }
                        "f5" => {
                            self.refresh_active_context_shortcut(cx);
                            cx.stop_propagation();
                            return;
                        }
                        "up" if self.step_floating_interaction_card(-1, cx) || self.try_recall_queued_turn_on_up(false, window, cx) => {
                            cx.stop_propagation();
                            return;
                        }
                        "down" if self.step_floating_interaction_card(1, cx) => {
                            cx.stop_propagation();
                            return;
                        }
                        "enter" | "return" if self.try_confirm_floating_interaction_card(window, cx) => {
                            cx.stop_propagation();
                            return;
                        }
                        _ => {}
                    }
                }
            }
            // `F2` also triggers active thread rename when composer is empty or unfocused (`#17`).
            if no_mods
                && k == "f2"
                && !other_input_focused
                && self.state.shell_mode == ShellMode::Workspace
                && self.active_overlay == ActiveOverlay::None
                && self.inline_rename_target.is_none()
            {
                if let Some((tid, title)) = self.state.active_thread.as_ref().map(|t| (t.summary.id.clone(), t.summary.title.clone())) {
                    self.start_inline_rename(crate::ui::InlineRenameTarget::SidebarThread(tid), title, window, cx);
                    cx.stop_propagation();
                }
            }
            return;
        }

        if ev.keystroke.modifiers.shift {
            match k.to_ascii_lowercase().as_str() {
                "f" => {
                    self.toggle_inspector_tab(InspectorTab::Files);
                    cx.notify();
                }
                "d" => {
                    self.toggle_inspector_tab(InspectorTab::Diff);
                    cx.notify();
                }
                "b" => {
                    self.toggle_inspector_tab(InspectorTab::Browser);
                    cx.notify();
                }
                "t" => {
                    self.toggle_inspector_tab(InspectorTab::Terminal);
                    cx.notify();
                }
                "s" => {
                    self.toggle_inspector_tab(InspectorTab::SideChat);
                    cx.notify();
                }
                _ => {}
            }
            return;
        }

        match k.to_ascii_lowercase().as_str() {
            "n" => {
                let space = self.state.new_thread_draft.space;
                let gid = self.state.new_thread_draft.group_id.clone();
                let pid = self.state.new_thread_draft.project_id.clone();
                self.switch_to_new_draft(space, gid, pid, window, cx);
                self.active_overlay = ActiveOverlay::None;
                self.composer_input.update(cx, |i, cx| i.focus(window, cx));
                cx.notify();
            }
            "k" => {
                self.active_overlay = if self.active_overlay == ActiveOverlay::SearchPalette {
                    ActiveOverlay::None
                } else {
                    self.search_input.update(cx, |i, cx| {
                        i.set_value("", window, cx);
                        i.focus(window, cx);
                    });
                    ActiveOverlay::SearchPalette
                };
                cx.notify();
            }
            "b" => {
                self.state.sidebar_collapsed = !self.state.sidebar_collapsed;
                cx.notify();
            }
            "j" => {
                self.toggle_inspector_tab(InspectorTab::Terminal);
                cx.notify();
            }
            "r" => {
                if self.state.shell_mode == ShellMode::Workspace && self.active_overlay == ActiveOverlay::None {
                    self.refresh_active_context_shortcut(cx);
                    cx.stop_propagation();
                }
            }
            "w" => {
                if self.state.shell_mode == ShellMode::Workspace && self.active_overlay == ActiveOverlay::None && self.state.inspector_open {
                    if let Some(tid) = self.state.active_right_tab_id.clone() {
                        let _ = self.state.close_right_tab(&tid);
                    } else {
                        self.state.inspector_open = false;
                    }
                    cx.notify();
                    cx.stop_propagation();
                }
            }
            "." => {
                if self.state.shell_mode == ShellMode::Workspace
                    && self.state.active_thread.as_ref().is_some_and(|t| {
                        matches!(
                            t.summary.active_turn_status,
                            Some(akmux_protocol::TurnStatus::Running | akmux_protocol::TurnStatus::WaitingApproval)
                        )
                    })
                {
                    let _ = self.state.cancel_active_turn();
                    cx.notify();
                    cx.stop_propagation();
                }
            }
            "," => {
                self.active_overlay = ActiveOverlay::None;
                if self.state.shell_mode == ShellMode::Settings {
                    self.return_to_workspace_preserving_scroll(cx);
                } else {
                    self.ws_inputs_synced_host.clear();
                    self.open_settings_preserving_scroll(None, cx);
                }
            }
            _ => {}
        }
    }

    fn refresh_active_context_shortcut(&mut self, cx: &mut Context<Self>)
    {
        if self.state.inspector_open {
            match self.state.inspector_tab {
                InspectorTab::Files => self.state.refresh_open_workspace_files_preserving_state(),
                InspectorTab::Diff => {
                    let _ = self.state.refresh_active_diff();
                }
                InspectorTab::Browser => {
                    let _ = self.state.browser_reload();
                }
                _ => {
                    let _ = self.state.refresh_active_host();
                }
            }
        } else if let Some(tid) = self.state.active_thread.as_ref().map(|t| t.summary.id.clone()) {
            let _ = self.state.reload_thread(&tid);
        }
        cx.notify();
    }
}
