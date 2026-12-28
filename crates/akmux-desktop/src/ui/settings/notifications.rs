//! Settings → Notifications (`9c`, `#21`, `#22`): Desktop Notifications, Sound, Automations Defaults & Mobile E2EE Push.

use akmux_protocol::*;
use gpui_kit::component::input::Input;
use gpui_kit::*;

use crate::i18n;
use crate::preferences::NotificationSound;
use crate::state::ToastLevel;
use crate::theme::NeutralPalette;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(super) fn render_settings_notifications(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let ws = &self.state.host_workspace_settings;
        let prefs = &self.state.preferences;

        let sound_label = match prefs.notification_sound {
            NotificationSound::None => i18n::text(lang, "set.notif.sound_none"),
            NotificationSound::Subtle => i18n::text(lang, "set.notif.sound_subtle"),
            NotificationSound::Chime => i18n::text(lang, "set.notif.sound_chime"),
        };
        let unattended_label = match ws.schedule_default_unattended {
            UnattendedPolicy::ReadOnly => i18n::text(lang, "set.auto.unattended_ro"),
            UnattendedPolicy::WorktreeSandbox => i18n::text(lang, "set.auto.unattended_wt"),
            UnattendedPolicy::PauseOnApproval => i18n::text(lang, "set.auto.unattended_ap"),
        };
        let missed_label = match ws.schedule_default_missed_run {
            MissedRunPolicy::Skip => i18n::text(lang, "set.auto.missed_skip"),
            MissedRunPolicy::RunOnceOnWake => i18n::text(lang, "set.auto.missed_wake"),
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
                    .child(i18n::text(lang, "settings.notifications")),
            )
            // ---- Desktop Notifications (`9c`) ----
            .child(self.settings_section_heading(i18n::text(lang, "set.notif.desktop_heading"), p))
            .child(
                self.settings_card(p)
                    .child(self.setting_row(
                        i18n::text(lang, "set.notif.turn_done"),
                        i18n::text(lang, "set.auto.notif_comp_desc"),
                        self.toggle_btn(
                            "tg-notif-comp",
                            prefs.notify_on_completion,
                            p,
                            cx.listener(|t, _, _, cx| {
                                t.state.update_preferences(|pr| pr.notify_on_completion = !pr.notify_on_completion);
                                cx.notify();
                            }),
                        ),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.notif.permissions"),
                        i18n::text(lang, "set.auto.notif_apr_desc"),
                        self.toggle_btn(
                            "tg-notif-apr",
                            prefs.notify_on_approval,
                            p,
                            cx.listener(|t, _, _, cx| {
                                t.state.update_preferences(|pr| pr.notify_on_approval = !pr.notify_on_approval);
                                cx.notify();
                            }),
                        ),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.notif.questions"),
                        i18n::text(lang, "set.notif.questions_desc"),
                        self.toggle_btn(
                            "tg-notif-q",
                            prefs.notify_on_question,
                            p,
                            cx.listener(|t, _, _, cx| {
                                t.state.update_preferences(|pr| pr.notify_on_question = !pr.notify_on_question);
                                cx.notify();
                            }),
                        ),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.notif.dot"),
                        i18n::text(lang, "set.notif.dot_desc"),
                        self.toggle_btn(
                            "tg-notif-dot",
                            prefs.notify_on_dot,
                            p,
                            cx.listener(|t, _, _, cx| {
                                t.state.update_preferences(|pr| pr.notify_on_dot = !pr.notify_on_dot);
                                cx.notify();
                            }),
                        ),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.notif.sound"),
                        i18n::text(lang, "set.notif.sound_desc"),
                        self.dropdown_trigger("dd-notif-sound", "notif_sound", sound_label.to_owned(), None, false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.auto.notif_mute"),
                        i18n::text(lang, "set.auto.notif_mute_desc"),
                        self.toggle_btn(
                            "tg-notif-mute",
                            prefs.mute_notify_when_focused,
                            p,
                            cx.listener(|t, _, _, cx| {
                                t.state.update_preferences(|pr| pr.mute_notify_when_focused = !pr.mute_notify_when_focused);
                                cx.notify();
                            }),
                        ),
                        p,
                    )),
            )
            // ---- Scheduled Task Defaults & Mobile E2EE Push ----
            .child(self.settings_section_heading(i18n::text(lang, "nav.automations_inbox"), p))
            .child(
                self.settings_card(p)
                    .child(self.setting_row(
                        i18n::text(lang, "set.auto.unattended"),
                        i18n::text(lang, "set.auto.unattended_desc"),
                        self.dropdown_trigger("dd-unattended", "unattended_policy", unattended_label.to_owned(), None, false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.auto.missed_run"),
                        i18n::text(lang, "set.auto.missed_run_desc"),
                        self.dropdown_trigger("dd-missed-run", "missed_run", missed_label.to_owned(), None, false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.auto.default_mcp"),
                        i18n::text(lang, "set.auto.default_mcp_desc"),
                        self.toggle_btn(
                            "tg-def-mcp",
                            ws.schedule_default_workspace_mcp,
                            p,
                            cx.listener(|t, _, _, cx| {
                                let mut next = t.state.host_workspace_settings.clone();
                                next.schedule_default_workspace_mcp = !next.schedule_default_workspace_mcp;
                                let _ = t.state.save_host_workspace_settings(next);
                                cx.notify();
                            }),
                        ),
                        p,
                    )),
            )
            .child(
                self.settings_card(p)
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text_primary))
                            .child(i18n::text(lang, "set.auto.push_bridge")),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(div().flex_1().child(Input::new(&self.ws_push_bridge_input)))
                            .child(self.primary_btn(
                                "btn-save-push-bridge",
                                i18n::text(lang, "action.save"),
                                p,
                                cx.listener(|this, _, _, cx| {
                                    let mut next = this.state.host_workspace_settings.clone();
                                    let u = this.ws_push_bridge_input.read(cx).value().trim().to_owned();
                                    next.push_bridge_url = if u.is_empty() { None } else { Some(u) };
                                    if this.state.save_host_workspace_settings(next).is_ok() {
                                        let msg = i18n::text(this.state.language, "toast.push_saved").to_owned();
                                        this.state.push_toast(ToastLevel::Success, msg);
                                    }
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.auto.test_push"),
                        self.state.last_push_test_result.as_deref().unwrap_or(i18n::text(lang, "set.auto.test_push_desc")),
                        self.secondary_btn(
                            "btn-send-test-push",
                            i18n::text(lang, "set.auto.test_push_btn"),
                            p,
                            cx.listener(|this, _, _, cx| {
                                let _ = this.state.send_test_push();
                                cx.notify();
                            }),
                        ),
                        p,
                    )),
            )
    }
}
