//! Settings → General & Editor Options (`9a`, `#21`, `#22`, `#30`).
//!
//! Uses compact ChatGPT-style dropdown triggers instead of cluttered button grids.

use akmux_protocol::ApprovalPermissionMode;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::preferences::{ActivityDisplayMode, FollowUpMode, SendShortcutMode, StartupScreenMode, WindowCloseAction};
use crate::state::SettingsSection;
#[cfg(target_os = "linux")]
use crate::theme::is_niri_compositor;
use crate::theme::NeutralPalette;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(super) fn render_settings_general(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let copied_msg = i18n::text(lang, "toast.copied");
        let prefs = &self.state.preferences;
        let ws = &self.state.host_workspace_settings;
        let host = self.state.active_host_info();
        #[cfg(target_os = "linux")]
        let diag_str = format!(
            "AkironMux Desktop v{} · Daemon v{} · OS {}/{} · Wayland/Niri: {}",
            env!("CARGO_PKG_VERSION"),
            host.map(|h| h.daemon_version.as_str()).unwrap_or("-"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            is_niri_compositor()
        );
        #[cfg(not(target_os = "linux"))]
        let diag_str = format!(
            "AkironMux Desktop v{} · Daemon v{} · OS {}/{}",
            env!("CARGO_PKG_VERSION"),
            host.map(|h| h.daemon_version.as_str()).unwrap_or("-"),
            std::env::consts::OS,
            std::env::consts::ARCH,
        );
        let diag_copy = diag_str.clone();
        let mod_enter_label = i18n::shortcut_label("Enter");

        let lang_val = match prefs.language {
            Language::ZhCn => "简体中文",
            Language::English => "English",
        };
        let startup_val = match prefs.startup_screen {
            StartupScreenMode::NewChat => i18n::text(lang, "set.gen.startup_new"),
            StartupScreenMode::LastOpened => i18n::text(lang, "set.gen.startup_last"),
        };
        let close_action_val = match (lang, prefs.window_close_action) {
            (Language::ZhCn, WindowCloseAction::MinimizeToTray) => "最小化到托盘",
            (Language::ZhCn, WindowCloseAction::QuitApp) => "退出程序",
            (Language::English, WindowCloseAction::MinimizeToTray) => "Minimize to Tray",
            (Language::English, WindowCloseAction::QuitApp) => "Quit Application",
        };
        let send_val = match prefs.send_shortcut {
            SendShortcutMode::EnterToSend => "Enter".to_owned(),
            SendShortcutMode::CtrlEnterNewline => i18n::text(lang, "set.gen.send_ctrl_nl").to_owned(),
            SendShortcutMode::ModEnterToSend => format!("{} {mod_enter_label}", i18n::text(lang, "set.gen.send_always")),
        };
        let followup_val = match prefs.follow_up_mode {
            FollowUpMode::Queue => i18n::text(lang, "set.gen.followup_queue"),
            FollowUpMode::Steer => i18n::text(lang, "set.gen.followup_steer"),
        };
        let activity_val = match prefs.activity_display_mode {
            ActivityDisplayMode::CompactCollapsed => i18n::text(lang, "set.gen.activity_collapsed"),
            ActivityDisplayMode::AlwaysExpanded => i18n::text(lang, "set.gen.activity_expanded"),
            ActivityDisplayMode::FinalResponseOnly => i18n::text(lang, "set.gen.activity_final"),
        };
        let default_perm_val = match (lang, ws.default_permission_mode) {
            (Language::ZhCn, ApprovalPermissionMode::Plan) => "规划 / 只读",
            (Language::ZhCn, ApprovalPermissionMode::Ask) => "按需审批",
            (Language::ZhCn, ApprovalPermissionMode::AutoEdit) => "自动",
            (Language::ZhCn, ApprovalPermissionMode::FullAccess) => "完全访问",
            (Language::English, ApprovalPermissionMode::Plan) => "Plan / Read-only",
            (Language::English, ApprovalPermissionMode::Ask) => "Ask on approval",
            (Language::English, ApprovalPermissionMode::AutoEdit) => "Auto",
            (Language::English, ApprovalPermissionMode::FullAccess) => "Full access",
        };

        let default_agent_control: AnyElement = if self.state.enabled_agents.is_empty() {
            self.secondary_btn(
                "gen-goto-agents",
                i18n::text(lang, "set.agents.goto_manage"),
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.open_settings(Some(SettingsSection::Agents));
                    cx.notify();
                }),
            )
            .into_any_element()
        } else {
            let def_label = ws
                .default_agent
                .filter(|a| self.state.enabled_agents.contains(a))
                .or_else(|| self.state.enabled_agents.first().copied())
                .map(|a| a.display_name().to_owned())
                .unwrap_or_default();
            self.dropdown_trigger("dd-default-agent", "default_agent", def_label, None, false, p, cx).into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_primary))
                    .child(i18n::text(lang, "settings.general")),
            )
            // ---- Group 1: General (`9a`, `#21`) ----
            .child(self.settings_section_heading(i18n::text(lang, "settings.general"), p))
            .child(
                self.settings_card(p)
                    .child(self.setting_row(
                        i18n::text(lang, "set.gen.language"),
                        i18n::text(lang, "set.gen.language_desc"),
                        self.dropdown_trigger("dd-language", "language", lang_val.to_owned(), None, false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.gen.startup_screen"),
                        i18n::text(lang, "set.gen.startup_screen_desc"),
                        self.dropdown_trigger("dd-startup", "startup_screen", startup_val.to_owned(), None, false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.ws.default_agent"),
                        i18n::text(lang, "set.ws.default_agent_desc"),
                        default_agent_control,
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        match lang {
                            Language::ZhCn => "默认审批权限",
                            Language::English => "Default Approval Permission",
                        },
                        match lang {
                            Language::ZhCn => "新建会话默认使用的执行与审批权限模式（默认为「自动」）",
                            Language::English => "Default execution and approval permission mode for new chats (defaults to Auto)",
                        },
                        self.dropdown_trigger("dd-default-perm", "default_permission_mode", default_perm_val.to_owned(), None, false, p, cx),
                        p,
                    ))
                    .when(cfg!(target_os = "windows") || self.tray_handle.is_active(), |el| {
                        el.child(self.setting_divider(p)).child(self.setting_row(
                            match lang {
                                Language::ZhCn => "关闭窗口时",
                                Language::English => "When Closing Window",
                            },
                            match lang {
                                Language::ZhCn => "默认最小化到托盘并保持后台运行；完全退出程序时将同步关闭本地 akmuxd",
                                Language::English => "Minimize to tray by default; quitting Desktop cleanly stops local akmuxd",
                            },
                            self.dropdown_trigger("dd-window-close", "window_close_action", close_action_val.to_owned(), None, false, p, cx),
                            p,
                        ))
                    }),
            )
            // ---- Group 2: Editor Options (`9a`) ----
            .child(self.settings_section_heading(i18n::text(lang, "set.gen.editor_heading"), p))
            .child(
                self.settings_card(p)
                    .child(self.setting_row(
                        i18n::text(lang, "set.gen.show_context"),
                        i18n::text(lang, "set.gen.show_context_desc"),
                        self.toggle_btn(
                            "tg-show-ctx",
                            prefs.show_context_usage,
                            p,
                            cx.listener(|t, _, _, cx| {
                                t.state.update_preferences(|pr| pr.show_context_usage = !pr.show_context_usage);
                                cx.notify();
                            }),
                        ),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.gen.send_shortcut"),
                        i18n::text(lang, "set.gen.send_shortcut_desc"),
                        self.dropdown_trigger("dd-send-shortcut", "send_shortcut", send_val, None, false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.gen.followup"),
                        i18n::text(lang, "set.gen.followup_desc"),
                        self.dropdown_trigger("dd-followup", "followup_mode", followup_val.to_owned(), None, false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.gen.activity_mode"),
                        i18n::text(lang, "set.gen.activity_mode_desc"),
                        self.dropdown_trigger("dd-activity-mode", "activity_mode", activity_val.to_owned(), None, false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.gen.code_wrap"),
                        i18n::text(lang, "set.gen.code_wrap_desc"),
                        self.toggle_btn(
                            "tg-code-wrap",
                            prefs.code_block_wrap,
                            p,
                            cx.listener(|t, _, _, cx| {
                                let next = !t.state.preferences.code_block_wrap;
                                t.state.set_code_block_wrap(next);
                                cx.notify();
                            }),
                        ),
                        p,
                    )),
            )
            // ---- Group 3: Archived Chats, Native History & Diagnostics ----
            .child(
                self.settings_card(p)
                    .child(self.setting_row(
                        i18n::text(lang, "settings.archived_chats"),
                        i18n::text(lang, "set.gen.archived_chats_desc"),
                        self.secondary_btn(
                            "btn-gen-manage-archived",
                            &if self.state.archived_threads.is_empty() {
                                i18n::text(lang, "set.gen.manage_archived").to_owned()
                            } else {
                                format!("{} ({})", i18n::text(lang, "set.gen.manage_archived"), self.state.archived_threads.len())
                            },
                            p,
                            cx.listener(|this, _, _, cx| {
                                this.state.open_settings(Some(SettingsSection::ArchivedChats));
                                cx.notify();
                            }),
                        ),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.gen.rescan_history"),
                        self.state.last_scan_summary.as_deref().unwrap_or(i18n::text(lang, "set.gen.rescan_history_desc")),
                        self.secondary_btn(
                            "btn-gen-rescan",
                            i18n::text(lang, "set.gen.scan_now"),
                            p,
                            cx.listener(|this, _, _, cx| {
                                let _ = this.state.scan_native_history();
                                cx.notify();
                            }),
                        ),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.gen.restore_hidden"),
                        i18n::text(lang, "set.gen.restore_hidden_desc"),
                        self.secondary_btn(
                            "btn-gen-restore-hidden",
                            i18n::text(lang, "set.gen.restore_btn"),
                            p,
                            cx.listener(|this, _, _, cx| {
                                let _ = this.state.restore_hidden_native_sessions();
                                cx.notify();
                            }),
                        ),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.gen.about"),
                        &diag_str,
                        self.secondary_btn(
                            "btn-gen-copy-diag",
                            i18n::text(lang, "set.gen.copy_info"),
                            p,
                            cx.listener(move |this, _, _, cx| {
                                this.copy_to_clipboard(diag_copy.clone(), copied_msg, cx);
                            }),
                        ),
                        p,
                    )),
            )
    }
}
