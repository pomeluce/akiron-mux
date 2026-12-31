//! Settings dropdown option builders for General, Appearance, Fonts, Notifications, and Automations (`#21`, `#24`).

use akmux_protocol::*;

use crate::i18n::{self, Language};
use crate::preferences::{
    AccentColor, ActivityDisplayMode, CodeBlockTheme, DiffMarkerStyle, FollowUpMode, NotificationSound, ReadingDensity, ReduceMotionMode, SendShortcutMode, StartupScreenMode,
    ThemePreset, UiFontWeight, WindowCloseAction, WindowTitlebarStyle, WindowsBackdropMaterial,
};
use crate::state::SkillScopeFilter;
use crate::theme::{NeutralPalette, ThemeMode};
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(in crate::ui) fn settings_dropdown_options(&self, key: &str, filter_q: &str, p: NeutralPalette) -> Vec<(String, String, Option<u32>, bool)>
    {
        let lang = self.state.language;
        match key {
            "language" => vec![
                ("zh_cn".into(), "简体中文".into(), None, lang == Language::ZhCn),
                ("en".into(), "English".into(), None, lang == Language::English),
            ],
            "theme_mode" => {
                let cur = self.state.preferences.theme_mode;
                vec![
                    ("system".into(), i18n::text(lang, "set.gen.theme_system").into(), None, cur == ThemeMode::System),
                    ("light".into(), i18n::text(lang, "set.gen.theme_light").into(), None, cur == ThemeMode::Light),
                    ("dark".into(), i18n::text(lang, "set.gen.theme_dark").into(), None, cur == ThemeMode::Dark),
                ]
            }
            "startup_screen" => {
                let cur = self.state.preferences.startup_screen;
                vec![
                    ("new_chat".into(), i18n::text(lang, "set.gen.startup_new").into(), None, cur == StartupScreenMode::NewChat),
                    (
                        "last_opened".into(),
                        i18n::text(lang, "set.gen.startup_last").into(),
                        None,
                        cur == StartupScreenMode::LastOpened,
                    ),
                ]
            }
            "window_titlebar_style" => {
                let cur = self.state.preferences.window_titlebar_style;
                vec![
                    (
                        "native".into(),
                        i18n::pick(lang, "系统原生（默认）", "System Native (Default)").into(),
                        None,
                        cur == WindowTitlebarStyle::Native,
                    ),
                    (
                        "custom".into(),
                        i18n::pick(lang, "集成标题栏（内嵌右上角）", "Integrated (Client-Side)").into(),
                        None,
                        cur == WindowTitlebarStyle::Custom,
                    ),
                ]
            }
            "windows_backdrop_material" => {
                let cur = self.state.preferences.windows_backdrop_material;
                WindowsBackdropMaterial::ALL
                    .into_iter()
                    .map(|m| (m.key().to_owned(), m.display_name(lang).to_owned(), None, cur == m))
                    .collect()
            }
            "window_close_action" => {
                let cur = self.state.preferences.window_close_action;
                vec![
                    (
                        "minimize_to_tray".into(),
                        match lang {
                            Language::ZhCn => "最小化到托盘",
                            Language::English => "Minimize to Tray",
                        }
                        .into(),
                        None,
                        cur == WindowCloseAction::MinimizeToTray,
                    ),
                    (
                        "quit_app".into(),
                        match lang {
                            Language::ZhCn => "退出程序",
                            Language::English => "Quit Application",
                        }
                        .into(),
                        None,
                        cur == WindowCloseAction::QuitApp,
                    ),
                ]
            }
            "plugins_host" => self
                .state
                .hosts
                .iter()
                .map(|h| (h.host_id.clone(), i18n::host_display_name(lang, Some(h)), None, h.host_id == self.state.skills_host_id))
                .collect(),
            "skill_scope_filter" => {
                let cur = self.state.skills_scope_filter;
                vec![
                    ("all".into(), i18n::text(lang, "set.skill.all_scopes").into(), None, cur == SkillScopeFilter::All),
                    (
                        "shared".into(),
                        i18n::text(lang, "set.skill.scope_shared").into(),
                        None,
                        cur == SkillScopeFilter::SharedGlobal,
                    ),
                    ("agent".into(), i18n::text(lang, "set.skill.scope_agent").into(), None, cur == SkillScopeFilter::AgentGlobal),
                    ("project".into(), i18n::text(lang, "set.skill.scope_project").into(), None, cur == SkillScopeFilter::Project),
                ]
            }
            "skill_agent_filter" => {
                let cur = self.state.skills_agent_filter;
                let mut opts = vec![("all".into(), i18n::text(lang, "set.skill.all_agents").into(), None, cur.is_none())];
                for a in self.state.skills_host_enabled_agents() {
                    opts.push((a.key().into(), a.display_name().into(), None, cur == Some(a)));
                }
                opts
            }
            "reading_density" => {
                let cur = self.state.preferences.reading_density;
                vec![
                    ("compact".into(), i18n::text(lang, "set.gen.density_compact").into(), None, cur == ReadingDensity::Compact),
                    (
                        "comfortable".into(),
                        i18n::text(lang, "set.gen.density_comfortable").into(),
                        None,
                        cur == ReadingDensity::Comfortable,
                    ),
                    ("relaxed".into(), i18n::text(lang, "set.gen.density_relaxed").into(), None, cur == ReadingDensity::Relaxed),
                ]
            }
            "activity_mode" => {
                let cur = self.state.preferences.activity_display_mode;
                vec![
                    (
                        "collapsed".into(),
                        i18n::text(lang, "set.gen.activity_collapsed").into(),
                        None,
                        cur == ActivityDisplayMode::CompactCollapsed,
                    ),
                    (
                        "expanded".into(),
                        i18n::text(lang, "set.gen.activity_expanded").into(),
                        None,
                        cur == ActivityDisplayMode::AlwaysExpanded,
                    ),
                    (
                        "final".into(),
                        i18n::text(lang, "set.gen.activity_final").into(),
                        None,
                        cur == ActivityDisplayMode::FinalResponseOnly,
                    ),
                ]
            }
            "send_shortcut" => {
                let cur = self.state.preferences.send_shortcut;
                let mod_k = i18n::mod_key_prefix();
                vec![
                    ("enter".into(), "Enter".into(), None, cur == SendShortcutMode::EnterToSend),
                    (
                        "ctrl_nl".into(),
                        i18n::text(lang, "set.gen.send_ctrl_nl").into(),
                        None,
                        cur == SendShortcutMode::CtrlEnterNewline,
                    ),
                    (
                        "mod_enter".into(),
                        format!("{} {mod_k}Enter", i18n::text(lang, "set.gen.send_always")),
                        None,
                        cur == SendShortcutMode::ModEnterToSend,
                    ),
                ]
            }
            "followup_mode" => {
                let cur = self.state.preferences.follow_up_mode;
                vec![
                    ("queue".into(), i18n::text(lang, "set.gen.followup_queue").into(), None, cur == FollowUpMode::Queue),
                    ("steer".into(), i18n::text(lang, "set.gen.followup_steer").into(), None, cur == FollowUpMode::Steer),
                ]
            }
            "default_agent" => {
                let cur = self.state.host_workspace_settings.default_agent;
                self.state
                    .enabled_agents
                    .iter()
                    .map(|&a| (a.key().into(), a.display_name().into(), None, cur == Some(a)))
                    .collect()
            }
            "default_permission_mode" => {
                let cur = self.state.host_workspace_settings.default_permission_mode;
                vec![
                    (
                        "auto_edit".into(),
                        i18n::pick(lang, "自动（自动接受编辑）", "Auto (Auto-accept edits)").into(),
                        None,
                        cur == ApprovalPermissionMode::AutoEdit,
                    ),
                    (
                        "ask".into(),
                        i18n::pick(lang, "按需审批", "Ask on approval").into(),
                        None,
                        cur == ApprovalPermissionMode::Ask,
                    ),
                    (
                        "plan".into(),
                        i18n::pick(lang, "规划 / 只读", "Plan / Read-only").into(),
                        None,
                        cur == ApprovalPermissionMode::Plan,
                    ),
                    (
                        "full_access".into(),
                        i18n::pick(lang, "完全访问", "Full access").into(),
                        None,
                        cur == ApprovalPermissionMode::FullAccess,
                    ),
                ]
            }
            "theme_preset" => {
                let cur = self.state.preferences.theme_preset;
                vec![
                    ("neutral".into(), i18n::text(lang, "set.app.preset_neutral").into(), None, cur == ThemePreset::Neutral),
                    ("slate".into(), i18n::text(lang, "set.app.preset_slate").into(), None, cur == ThemePreset::Slate),
                    ("warm".into(), i18n::text(lang, "set.app.preset_warm").into(), None, cur == ThemePreset::Warm),
                    ("midnight".into(), i18n::text(lang, "set.app.preset_midnight").into(), None, cur == ThemePreset::Midnight),
                    ("high_contrast".into(), i18n::text(lang, "set.app.preset_hc").into(), None, cur == ThemePreset::HighContrast),
                ]
            }
            "accent_color" => {
                let cur = self.state.preferences.accent_color;
                [
                    ("default", "set.app.accent_default", AccentColor::Default),
                    ("blue", "set.app.accent_blue", AccentColor::Blue),
                    ("emerald", "set.app.accent_emerald", AccentColor::Emerald),
                    ("violet", "set.app.accent_violet", AccentColor::Violet),
                    ("amber", "set.app.accent_amber", AccentColor::Amber),
                    ("rose", "set.app.accent_rose", AccentColor::Rose),
                ]
                .into_iter()
                .map(|(id, tk, ac)| (id.into(), i18n::text(lang, tk).into(), Some(ac.rgb_hex(p.is_dark).0), cur == ac))
                .collect()
            }
            "reduce_motion" => {
                let cur = self.state.preferences.reduce_motion_mode;
                vec![
                    ("system".into(), i18n::text(lang, "set.gen.theme_system").into(), None, cur == ReduceMotionMode::System),
                    ("on".into(), i18n::text(lang, "state.on").into(), None, cur == ReduceMotionMode::On),
                    ("off".into(), i18n::text(lang, "state.off").into(), None, cur == ReduceMotionMode::Off),
                ]
            }
            "ui_font_weight" => {
                let cur = self.state.preferences.ui_font_weight;
                vec![
                    ("regular".into(), i18n::text(lang, "set.app.weight_reg").into(), None, cur == UiFontWeight::Regular),
                    ("medium".into(), i18n::text(lang, "set.app.weight_med").into(), None, cur == UiFontWeight::Medium),
                    ("semibold".into(), i18n::text(lang, "set.app.weight_semi").into(), None, cur == UiFontWeight::Semibold),
                ]
            }
            "diff_markers" => {
                let cur = self.state.preferences.diff_marker_style;
                vec![
                    ("bar".into(), i18n::text(lang, "set.app.diff_bar").into(), None, cur == DiffMarkerStyle::ColorBar),
                    ("minimal".into(), i18n::text(lang, "set.app.diff_min").into(), None, cur == DiffMarkerStyle::Minimal),
                ]
            }
            "code_block_theme" => {
                let cur = self.state.preferences.code_block_theme;
                CodeBlockTheme::ALL
                    .into_iter()
                    .map(|t| (t.key().to_owned(), t.display_name(lang).to_owned(), Some(t.preview_swatch_hex(p.is_dark)), cur == t))
                    .collect()
            }
            "ui_font" | "content_font" | "code_font" | "terminal_font" => {
                let current_val = match key {
                    "ui_font" => self.state.preferences.ui_font_family.trim(),
                    "content_font" => {
                        if self.state.preferences.content_font_same_as_ui {
                            ""
                        } else {
                            self.state.preferences.content_font_family.trim()
                        }
                    }
                    "terminal_font" => self.state.preferences.terminal_font_family.trim(),
                    _ => self.state.preferences.code_font_family.trim(),
                };
                let default_label = match key {
                    "content_font" => i18n::text(lang, "set.app.same_as_ui").to_owned(),
                    "terminal_font" => i18n::text(lang, "set.app.same_as_code").to_owned(),
                    "code_font" => format!("{} ({})", i18n::text(lang, "set.app.system_default"), self.resolved_mono_font),
                    _ => i18n::text(lang, "set.app.system_default").to_owned(),
                };
                let mut opts = vec![(String::new(), default_label, None, current_val.is_empty())];
                for fname in &self.installed_fonts {
                    if !filter_q.is_empty() && !fname.to_ascii_lowercase().contains(filter_q) {
                        continue;
                    }
                    let sel = !current_val.is_empty() && current_val.eq_ignore_ascii_case(fname);
                    opts.push((fname.clone(), fname.clone(), None, sel));
                }
                opts
            }
            "notif_sound" => {
                let cur = self.state.preferences.notification_sound;
                vec![
                    ("none".into(), i18n::text(lang, "set.notif.sound_none").into(), None, cur == NotificationSound::None),
                    ("subtle".into(), i18n::text(lang, "set.notif.sound_subtle").into(), None, cur == NotificationSound::Subtle),
                    ("chime".into(), i18n::text(lang, "set.notif.sound_chime").into(), None, cur == NotificationSound::Chime),
                ]
            }
            "unattended_policy" => {
                let cur = self.state.host_workspace_settings.schedule_default_unattended;
                vec![
                    (
                        "readonly".into(),
                        i18n::text(lang, "set.auto.unattended_ro").into(),
                        None,
                        cur == UnattendedPolicy::ReadOnly,
                    ),
                    (
                        "worktree".into(),
                        i18n::text(lang, "set.auto.unattended_wt").into(),
                        None,
                        cur == UnattendedPolicy::WorktreeSandbox,
                    ),
                    (
                        "approval".into(),
                        i18n::text(lang, "set.auto.unattended_ap").into(),
                        None,
                        cur == UnattendedPolicy::PauseOnApproval,
                    ),
                ]
            }
            "missed_run" => {
                let cur = self.state.host_workspace_settings.schedule_default_missed_run;
                vec![
                    ("skip".into(), i18n::text(lang, "set.auto.missed_skip").into(), None, cur == MissedRunPolicy::Skip),
                    ("wake".into(), i18n::text(lang, "set.auto.missed_wake").into(), None, cur == MissedRunPolicy::RunOnceOnWake),
                ]
            }
            _ => self.settings_dropdown_browser_options(key),
        }
    }
}
