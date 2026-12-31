//! Settings dropdown selection handlers (`apply_settings_dropdown_value`).

use akmux_protocol::*;

use crate::i18n::Language;
use crate::preferences::{
    AccentColor, ActivityDisplayMode, CodeBlockTheme, DiffMarkerStyle, FollowUpMode, NotificationSound, ReadingDensity, ReduceMotionMode, SendShortcutMode, StartupScreenMode,
    ThemePreset, UiFontWeight, WindowCloseAction, WindowTitlebarStyle, WindowsBackdropMaterial,
};
use crate::state::SkillScopeFilter;
use crate::theme::ThemeMode;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(in crate::ui) fn apply_settings_dropdown_value(&mut self, key: &str, val: &str)
    {
        match key {
            "language" => {
                let lang = if val == "en" { Language::English } else { Language::ZhCn };
                self.state.set_language(lang);
            }
            "theme_mode" => {
                let m = match val {
                    "light" => ThemeMode::Light,
                    "dark" => ThemeMode::Dark,
                    _ => ThemeMode::System,
                };
                self.state.set_theme_mode(m);
            }
            "startup_screen" => {
                let m = if val == "last_opened" {
                    StartupScreenMode::LastOpened
                } else {
                    StartupScreenMode::NewChat
                };
                self.state.update_preferences(|pr| pr.startup_screen = m);
            }
            "window_titlebar_style" => {
                let style = if val == "custom" { WindowTitlebarStyle::Custom } else { WindowTitlebarStyle::Native };
                self.state.update_preferences(|pr| pr.window_titlebar_style = style);
            }
            "windows_backdrop_material" => {
                let mat = WindowsBackdropMaterial::from_key(val);
                self.state.update_preferences(|pr| pr.windows_backdrop_material = mat);
            }
            "window_close_action" => {
                let act = if val == "quit_app" {
                    WindowCloseAction::QuitApp
                } else {
                    WindowCloseAction::MinimizeToTray
                };
                self.state.update_preferences(|pr| {
                    pr.window_close_action = act;
                    pr.keep_daemon_running_on_quit = act == WindowCloseAction::MinimizeToTray;
                });
            }
            "plugins_host" => {
                let _ = self.state.select_skills_host(val);
            }
            "skill_scope_filter" => {
                self.state.skills_scope_filter = match val {
                    "shared" => SkillScopeFilter::SharedGlobal,
                    "agent" => SkillScopeFilter::AgentGlobal,
                    "project" => SkillScopeFilter::Project,
                    _ => SkillScopeFilter::All,
                };
            }
            "skill_agent_filter" => {
                self.state.skills_agent_filter = AgentKind::parse_key(val);
            }
            "reading_density" => {
                let d = match val {
                    "compact" => ReadingDensity::Compact,
                    "relaxed" => ReadingDensity::Relaxed,
                    _ => ReadingDensity::Comfortable,
                };
                self.state.set_reading_density(d);
            }
            "activity_mode" => {
                let m = match val {
                    "expanded" => ActivityDisplayMode::AlwaysExpanded,
                    "final" => ActivityDisplayMode::FinalResponseOnly,
                    _ => ActivityDisplayMode::CompactCollapsed,
                };
                self.state.set_activity_display_mode(m);
            }
            "send_shortcut" => {
                let m = match val {
                    "ctrl_nl" => SendShortcutMode::CtrlEnterNewline,
                    "mod_enter" => SendShortcutMode::ModEnterToSend,
                    _ => SendShortcutMode::EnterToSend,
                };
                self.state.set_send_shortcut(m);
            }
            "followup_mode" => {
                let m = if val == "steer" { FollowUpMode::Steer } else { FollowUpMode::Queue };
                self.state.update_preferences(|pr| pr.follow_up_mode = m);
            }
            "default_agent" => {
                let agent = AgentKind::parse_key(val);
                let mut next = self.state.host_workspace_settings.clone();
                next.default_agent = agent;
                let _ = self.state.save_host_workspace_settings(next);
            }
            "default_permission_mode" => {
                let mode = match val {
                    "plan" => ApprovalPermissionMode::Plan,
                    "ask" => ApprovalPermissionMode::Ask,
                    "full_access" => ApprovalPermissionMode::FullAccess,
                    _ => ApprovalPermissionMode::AutoEdit,
                };
                let mut next = self.state.host_workspace_settings.clone();
                next.default_permission_mode = mode;
                let _ = self.state.save_host_workspace_settings(next);
            }
            "theme_preset" => {
                let tp = match val {
                    "slate" => ThemePreset::Slate,
                    "warm" => ThemePreset::Warm,
                    "midnight" => ThemePreset::Midnight,
                    "high_contrast" => ThemePreset::HighContrast,
                    _ => ThemePreset::Neutral,
                };
                self.state.update_preferences(|pr| pr.theme_preset = tp);
            }
            "code_block_theme" => {
                let ct = CodeBlockTheme::from_key(val);
                self.state.update_preferences(|pr| pr.code_block_theme = ct);
            }
            "accent_color" => {
                let ac = match val {
                    "blue" => AccentColor::Blue,
                    "emerald" => AccentColor::Emerald,
                    "violet" => AccentColor::Violet,
                    "amber" => AccentColor::Amber,
                    "rose" => AccentColor::Rose,
                    _ => AccentColor::Default,
                };
                self.state.update_preferences(|pr| pr.accent_color = ac);
            }
            "reduce_motion" => {
                let rm = match val {
                    "on" => ReduceMotionMode::On,
                    "off" => ReduceMotionMode::Off,
                    _ => ReduceMotionMode::System,
                };
                self.state.update_preferences(|pr| {
                    pr.reduce_motion_mode = rm;
                    pr.reduce_motion = rm == ReduceMotionMode::On;
                });
            }
            "ui_font_weight" => {
                let w = match val {
                    "medium" => UiFontWeight::Medium,
                    "semibold" => UiFontWeight::Semibold,
                    _ => UiFontWeight::Regular,
                };
                self.state.update_preferences(|pr| pr.ui_font_weight = w);
            }
            "diff_markers" => {
                let m = if val == "minimal" { DiffMarkerStyle::Minimal } else { DiffMarkerStyle::ColorBar };
                self.state.update_preferences(|pr| pr.diff_marker_style = m);
            }
            "ui_font" => {
                let owned = val.to_owned();
                self.state.update_preferences(|pr| pr.ui_font_family = owned);
            }
            "content_font" => {
                let owned = val.to_owned();
                self.state.update_preferences(|pr| {
                    pr.content_font_same_as_ui = owned.is_empty();
                    pr.content_font_family = owned;
                });
            }
            "code_font" => {
                let owned = val.to_owned();
                self.state.update_preferences(|pr| pr.code_font_family = owned);
            }
            "terminal_font" => {
                let owned = val.to_owned();
                self.state.update_preferences(|pr| pr.terminal_font_family = owned);
            }
            "notif_sound" => {
                let s = match val {
                    "none" => NotificationSound::None,
                    "chime" => NotificationSound::Chime,
                    _ => NotificationSound::Subtle,
                };
                self.state.update_preferences(|pr| pr.notification_sound = s);
            }
            "unattended_policy" => {
                let pol = match val {
                    "worktree" => UnattendedPolicy::WorktreeSandbox,
                    "approval" => UnattendedPolicy::PauseOnApproval,
                    _ => UnattendedPolicy::ReadOnly,
                };
                let mut next = self.state.host_workspace_settings.clone();
                next.schedule_default_unattended = pol;
                let _ = self.state.save_host_workspace_settings(next);
            }
            "missed_run" => {
                let pol = if val == "wake" { MissedRunPolicy::RunOnceOnWake } else { MissedRunPolicy::Skip };
                let mut next = self.state.host_workspace_settings.clone();
                next.schedule_default_missed_run = pol;
                let _ = self.state.save_host_workspace_settings(next);
            }
            "browser_search_engine" => {
                let tpl = match val {
                    "google" => "https://www.google.com/search?q={query}",
                    "duckduckgo" => "https://duckduckgo.com/?q={query}",
                    "baidu" => "https://www.baidu.com/s?wd={query}",
                    _ => "https://www.bing.com/search?q={query}",
                };
                let mut next = self.state.host_workspace_settings.clone();
                next.browser_search_engine = tpl.to_owned();
                let _ = self.state.save_host_workspace_settings(next);
            }
            "browser_viewport" => {
                let vp = match val {
                    "desktop" => BrowserViewportPreset::Desktop,
                    "tablet" => BrowserViewportPreset::Tablet,
                    "mobile" => BrowserViewportPreset::Mobile,
                    _ => BrowserViewportPreset::Auto,
                };
                let mut next = self.state.host_workspace_settings.clone();
                next.browser_default_viewport = vp;
                let _ = self.state.save_host_workspace_settings(next);
            }
            "browser_permission" => {
                let pm = match val {
                    "ask" => BrowserAgentPermissionMode::AskEveryTime,
                    "allowlist" => BrowserAgentPermissionMode::Allowlist,
                    _ => BrowserAgentPermissionMode::LocalhostOnly,
                };
                let mut next = self.state.host_workspace_settings.clone();
                next.browser_permission_mode = pm;
                let _ = self.state.save_host_workspace_settings(next);
            }
            "browser_max_instances" => {
                if let Ok(n) = val.parse::<u32>() {
                    let mut next = self.state.host_workspace_settings.clone();
                    next.browser_max_instances = n.clamp(1, 6);
                    let _ = self.state.save_host_workspace_settings(next);
                }
            }
            "browser_idle_ttl" => {
                if let Ok(m) = val.parse::<u32>() {
                    let mut next = self.state.host_workspace_settings.clone();
                    next.browser_idle_ttl_mins = m.clamp(5, 120);
                    let _ = self.state.save_host_workspace_settings(next);
                }
            }
            "browser_web_url_target" => {
                let mut next = self.state.host_workspace_settings.clone();
                next.browser_web_url_target = if val == "system" { UrlOpenTarget::System } else { UrlOpenTarget::BuiltIn };
                let _ = self.state.save_host_workspace_settings(next);
            }
            "browser_local_url_target" => {
                let mut next = self.state.host_workspace_settings.clone();
                next.browser_local_url_target = if val == "system" { UrlOpenTarget::System } else { UrlOpenTarget::BuiltIn };
                let _ = self.state.save_host_workspace_settings(next);
            }
            "browser_site_camera" | "browser_site_mic" | "browser_site_location" | "browser_site_notifications" | "browser_site_clipboard" => {
                let pval = match val {
                    "allow" => BrowserSitePermission::Allow,
                    "block" => BrowserSitePermission::Block,
                    _ => BrowserSitePermission::Ask,
                };
                let mut next = self.state.host_workspace_settings.clone();
                match key {
                    "browser_site_camera" => next.browser_site_permissions.camera = pval,
                    "browser_site_mic" => next.browser_site_permissions.microphone = pval,
                    "browser_site_location" => next.browser_site_permissions.location = pval,
                    "browser_site_notifications" => next.browser_site_permissions.notifications = pval,
                    _ => next.browser_site_permissions.clipboard = pval,
                }
                let _ = self.state.save_host_workspace_settings(next);
            }
            "code_review_lang" => {
                let mut next = self.state.host_workspace_settings.clone();
                next.code_review_language = val.to_owned();
                let _ = self.state.save_host_workspace_settings(next);
            }
            _ => {}
        }
    }
}
