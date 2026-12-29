//! Floating toasts, preference persistence, and shell/settings navigation controllers.

use akmux_protocol::{GitDiffScope, RpcError};

use super::{
    format_concise_rpc_error, BrowserSettingsSubpage, PluginsSourceTab, SettingsSection, ShellMode, ToastItem, ToastLevel, WorkspaceState, INSPECTOR_MAX_WIDTH, INSPECTOR_MIN_WIDTH,
};
use crate::i18n::Language;
use crate::preferences::{ActivityDisplayMode, DesktopPreferences, ReadingDensity, SendShortcutMode};
use crate::theme::ThemeMode;

impl WorkspaceState
{
    // ---- Floating Toast Notifications (`D12`) ----

    pub fn push_toast(&mut self, level: ToastLevel, message: impl Into<String>)
    {
        let msg = message.into();
        if msg.trim().is_empty() {
            return;
        }
        self.status_banner = Some(msg.clone());
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        let now_ms = chrono::Utc::now().timestamp_millis();
        // Deduplicate identical consecutive toast messages
        self.toasts.retain(|t| t.message != msg);
        self.toasts.push(ToastItem {
            id,
            level,
            message: msg,
            created_at_ms: now_ms,
        });
        if self.toasts.len() > 4 {
            let excess = self.toasts.len() - 4;
            self.toasts.drain(0..excess);
        }
    }

    pub fn dismiss_toast(&mut self, id: u64)
    {
        self.toasts.retain(|t| t.id != id);
        self.status_banner = self.toasts.last().map(|t| t.message.clone());
    }

    pub fn prune_expired_toasts(&mut self) -> bool
    {
        if self.toasts.is_empty() {
            return false;
        }
        let now_ms = chrono::Utc::now().timestamp_millis();
        let before = self.toasts.len();
        self.toasts.retain(|t| {
            let ttl_ms = match t.level {
                ToastLevel::Info | ToastLevel::Success => 4_000,
                ToastLevel::Warning | ToastLevel::Error => 7_500,
            };
            now_ms.saturating_sub(t.created_at_ms) < ttl_ms
        });
        if self.toasts.len() != before {
            self.status_banner = self.toasts.last().map(|t| t.message.clone());
            true
        } else {
            false
        }
    }

    pub fn clear_status_banner(&mut self)
    {
        self.status_banner = None;
        self.toasts.clear();
    }

    pub(in crate::state) fn record_error<T>(&mut self, result: Result<T, RpcError>) -> Result<T, RpcError>
    {
        if let Err(ref err) = result {
            let msg = format_concise_rpc_error(err, self.language);
            self.push_toast(ToastLevel::Error, msg);
        }
        result
    }

    // ---- Preferences persistence (`ST-GEN-01`~`ST-GEN-08`, `ST-AUTO-04`) ----

    fn persist_preferences(&mut self)
    {
        self.language = self.preferences.language;
        self.theme_mode = self.preferences.theme_mode;
        self.reduce_motion = self.preferences.effective_reduce_motion();
        self.stop_daemon_on_quit = !self.preferences.keep_daemon_running_on_quit;
        if let Some(path) = &self.prefs_path {
            if let Err(err) = self.preferences.save_to(path) {
                let msg = crate::i18n::format_error_message(&err.to_string(), self.language);
                self.push_toast(ToastLevel::Warning, msg);
            }
        }
    }

    pub fn update_preferences(&mut self, mutate: impl FnOnce(&mut DesktopPreferences))
    {
        mutate(&mut self.preferences);
        self.persist_preferences();
    }

    pub fn set_inspector_width(&mut self, width_px: f32)
    {
        self.inspector_width_px = width_px.clamp(INSPECTOR_MIN_WIDTH, INSPECTOR_MAX_WIDTH);
    }

    pub fn commit_inspector_width(&mut self)
    {
        let rounded = self.inspector_width_px.round() as u32;
        if self.preferences.inspector_width_px != rounded {
            self.preferences.inspector_width_px = rounded;
            self.persist_preferences();
        }
    }

    pub fn set_files_tree_width(&mut self, width_px: f32)
    {
        self.files_tree_width_px = width_px.clamp(160.0, 460.0);
    }

    pub fn commit_files_tree_width(&mut self)
    {
        let rounded = self.files_tree_width_px.round() as u32;
        if self.preferences.files_tree_width_px != rounded {
            self.preferences.files_tree_width_px = rounded;
            self.persist_preferences();
        }
    }

    pub fn set_theme_mode(&mut self, mode: ThemeMode)
    {
        self.preferences.theme_mode = mode;
        self.persist_preferences();
    }

    pub fn cycle_theme_mode(&mut self)
    {
        let next = match self.preferences.theme_mode {
            ThemeMode::System => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
            ThemeMode::Dark => ThemeMode::System,
        };
        self.set_theme_mode(next);
    }

    pub fn set_language(&mut self, lang: Language)
    {
        self.preferences.language = lang;
        self.persist_preferences();
    }

    pub fn set_reading_density(&mut self, density: ReadingDensity)
    {
        self.preferences.reading_density = density;
        self.persist_preferences();
    }

    pub fn set_reduce_motion(&mut self, enabled: bool)
    {
        self.preferences.reduce_motion = enabled;
        self.persist_preferences();
    }

    pub fn set_activity_display_mode(&mut self, mode: ActivityDisplayMode)
    {
        self.preferences.activity_display_mode = mode;
        self.persist_preferences();
    }

    pub fn set_send_shortcut(&mut self, mode: SendShortcutMode)
    {
        self.preferences.send_shortcut = mode;
        self.persist_preferences();
    }

    pub fn set_code_block_wrap(&mut self, wrap: bool)
    {
        self.preferences.code_block_wrap = wrap;
        self.persist_preferences();
    }

    pub fn set_keep_daemon_running_on_quit(&mut self, keep: bool)
    {
        self.preferences.keep_daemon_running_on_quit = keep;
        self.persist_preferences();
    }

    pub fn set_notification_preferences(&mut self, on_completion: bool, on_approval: bool, mute_when_focused: bool)
    {
        self.preferences.notify_on_completion = on_completion;
        self.preferences.notify_on_approval = on_approval;
        self.preferences.mute_notify_when_focused = mute_when_focused;
        self.persist_preferences();
    }

    // ---- ShellMode navigation (`SH-02`, `SB-01`, `SB-03`, `SB-05`, `SB-14`) ----

    pub fn open_settings(&mut self, section: Option<SettingsSection>)
    {
        if let Some(sec) = section {
            if self.settings_section != sec {
                self.revealed_browser_passwords.clear();
                if sec == SettingsSection::Browser {
                    self.browser_settings_subpage = BrowserSettingsSubpage::Main;
                }
            }
            self.settings_section = sec;
        }
        self.shell_mode = ShellMode::Settings;
        match self.settings_section {
            SettingsSection::General => {
                let _ = self.refresh_host_workspace_settings();
                let _ = self.refresh_archived_threads();
            }
            SettingsSection::ArchivedChats => {
                let _ = self.refresh_archived_threads();
            }
            SettingsSection::CodeReview => {
                let _ = self.refresh_host_workspace_settings();
            }
            SettingsSection::Appearance | SettingsSection::KeyboardShortcuts => {}
            SettingsSection::Agents => {
                let _ = self.refresh_provider_snapshots(false);
            }
            SettingsSection::Notifications => {
                let _ = self.refresh_host_workspace_settings();
            }
            SettingsSection::Plugins => {
                let _ = self.refresh_installed_plugins();
                let _ = self.refresh_marketplaces();
                let _ = self.refresh_mcp_servers();
                let _ = self.refresh_skills();
                if self.plugins_source_tab == PluginsSourceTab::Online {
                    let kind = self.active_marketplace_kind();
                    let _ = self.refresh_marketplace_catalog(kind);
                }
            }
            SettingsSection::Browser => {
                let _ = self.refresh_host_workspace_settings();
                let _ = self.refresh_browser_runtime_status();
                let _ = self.refresh_browser_profiles();
                let _ = self.refresh_browser_extensions();
                let _ = self.refresh_browser_passwords();
                let _ = self.refresh_browser_contacts();
                let _ = self.refresh_browser_history();
                let _ = self.refresh_browser_downloads();
            }
            SettingsSection::ModelsAndProviders => {
                let _ = self.refresh_provider_snapshots(false);
                if !self.enabled_agents.contains(&self.settings_provider_agent) {
                    if let Some(&first) = self.enabled_agents.first() {
                        self.settings_provider_agent = first;
                    }
                }
                if self.enabled_agents.contains(&self.settings_provider_agent) {
                    let agent = self.settings_provider_agent;
                    let _ = self.refresh_provider_backups(agent);
                }
            }
            SettingsSection::Connections => {
                let _ = self.refresh_authorized_devices();
            }
            SettingsSection::Worktrees => {
                let _ = self.refresh_host_workspace_settings();
                let _ = self.refresh_all_worktrees();
            }
        }
    }

    pub fn open_browser_settings_subpage(&mut self, subpage: BrowserSettingsSubpage)
    {
        self.open_settings(Some(SettingsSection::Browser));
        self.set_browser_settings_subpage(subpage);
    }

    pub fn set_browser_settings_subpage(&mut self, subpage: BrowserSettingsSubpage)
    {
        if self.browser_settings_subpage != subpage {
            self.revealed_browser_passwords.clear();
            self.browser_settings_subpage = subpage;
        }
        match subpage {
            BrowserSettingsSubpage::Extensions => {
                let _ = self.refresh_browser_extensions();
            }
            BrowserSettingsSubpage::Passwords => {
                let _ = self.refresh_browser_passwords();
                let _ = self.refresh_browser_contacts();
            }
            BrowserSettingsSubpage::Main | BrowserSettingsSubpage::SitePermissions => {}
        }
    }

    pub fn exit_settings(&mut self)
    {
        self.revealed_browser_passwords.clear();
        self.browser_settings_subpage = BrowserSettingsSubpage::Main;
        if self.shell_mode == ShellMode::Settings {
            self.shell_mode = ShellMode::Workspace;
        }
    }

    pub fn toggle_automations_mode(&mut self)
    {
        if self.shell_mode == ShellMode::Automations {
            self.shell_mode = ShellMode::Workspace;
        } else {
            self.shell_mode = ShellMode::Automations;
            let _ = self.refresh_automations();
        }
    }

    pub(in crate::state) fn reset_thread_inspector_state(&mut self)
    {
        self.diff_patch.clear();
        self.diff_files.clear();
        self.diff_additions = 0;
        self.diff_deletions = 0;
        self.diff_selected_file = None;
        self.browser_session = None;
        self.browser_console_entries.clear();
        self.browser_network_errors.clear();
        self.browser_latest_frame_base64 = None;
        self.browser_proxy_url = None;
        self.browser_pick_mode = false;
        self.workspace_current_rel.clear();
        self.workspace_dir_entries.clear();
        self.workspace_expanded_dirs.clear();
        self.workspace_dir_cache.clear();
        self.workspace_file_preview = None;
        self.workspace_search_hits.clear();
        self.diff_scope = GitDiffScope::Uncommitted;
        self.diff_target_turn_id = None;
    }
}
