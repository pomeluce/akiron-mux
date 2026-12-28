//! Settings → Agents (`#30`, Orca/Paseo on-demand Agent CLI onboarding).
//!
//! Master gate per Host: only Agents toggled ON here participate in sidebar threads,
//! discovered history, composer model/agent pickers, MCP servers, Skills, and Models & Providers.

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::state::WorkspaceState;
use crate::theme::NeutralPalette;
use crate::ui::{icons, AkironMuxApp};

impl AkironMuxApp
{
    pub(super) fn render_settings_agents(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let copied_msg = i18n::text(lang, "toast.copied");

        // Host switcher pills
        let mut host_row = div().flex().flex_wrap().gap_1p5();
        for host in &self.state.hosts {
            let hid = host.host_id.clone();
            let active = hid == self.state.settings_provider_host_id;
            let hname = i18n::host_display_name(lang, Some(host));
            host_row = host_row.child(self.seg_btn(
                SharedString::from(format!("ag-host-{hid}")),
                &hname,
                active,
                p,
                cx.listener(move |this, _, _, cx| {
                    let _ = this.state.select_settings_provider_host(&hid, false);
                    cx.notify();
                }),
            ));
        }

        let host_info = self
            .state
            .hosts
            .iter()
            .find(|h| h.host_id == self.state.settings_provider_host_id)
            .or_else(|| self.state.active_host_info())
            .cloned();

        let mut cards = div().flex().flex_col().gap_3();
        let descriptors = host_info
            .as_ref()
            .filter(|h| !h.registered_agents.is_empty())
            .map(|h| h.registered_agents.clone())
            .unwrap_or_else(|| self.state.registered_agent_descriptors());
        for descriptor in descriptors {
            let agent = descriptor.id;
            let snap = self.state.provider_snapshots.iter().find(|s| s.agent == agent);
            let is_enabled = snap.map(|s| s.enabled).unwrap_or_else(|| self.state.is_agent_enabled(agent));
            let cli_version = snap.and_then(|s| s.detection.version.as_deref()).unwrap_or(i18n::text(lang, "set.prov.not_detected"));
            let installed = snap.map(|s| s.detection.installed).unwrap_or(false);
            let warnings = snap.map(|s| s.detection.warning_codes.clone()).unwrap_or_default();
            let login_cmd = host_info.as_ref().map(|h| WorkspaceState::official_cli_login_command(h, agent));

            let desc = match (lang, descriptor.key.as_str()) {
                (Language::ZhCn, "codex") => "OpenAI Codex CLI — 支持会话恢复、自定义模型供应商与实时上下文统计",
                (Language::English, "codex") => "OpenAI Codex CLI — native history resume, custom model providers, and live context tracking",
                (Language::ZhCn, "antigravity") => "Google Antigravity CLI — 支持 ACP 对话、多项目历史分组与 Skill 扩展",
                (Language::English, "antigravity") => "Google Antigravity CLI — ACP chat, grouped native history, and skills",
                (Language::ZhCn, "pi") => "Pi Coding Agent — 轻量多供应商编程 Agent 与扩展插件",
                (Language::English, "pi") => "Pi Coding Agent — lightweight multi-provider coding agent with extensions",
                (Language::ZhCn, _) => "已注册的外部编码智能体适配器",
                (Language::English, _) => "Registered coding agent adapter",
            };

            let mut card = self.settings_card(p).child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .w(px(36.))
                                    .h(px(36.))
                                    .rounded_xl()
                                    .bg(rgb(p.sidebar_bg))
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icons::agent_icon_by_key(&descriptor.icon_key, 20., p)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(p.text_primary))
                                                    .child(descriptor.display_name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(rgb(p.sidebar_bg))
                                                    .border_1()
                                                    .border_color(if is_enabled { rgb(p.accent_bg) } else { rgb(p.border) })
                                                    .text_size(px(11.))
                                                    .text_color(if is_enabled { rgb(p.accent_bg) } else { rgb(p.text_secondary) })
                                                    .child(if is_enabled {
                                                        i18n::text(lang, "set.agents.connected")
                                                    } else {
                                                        i18n::text(lang, "set.agents.disconnected")
                                                    }),
                                            ),
                                    )
                                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(desc)),
                            ),
                    )
                    .child(self.toggle_btn(
                        SharedString::from(format!("tg-onboard-{}", agent.key())),
                        is_enabled,
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.state.toggle_agent_enabled(agent, !is_enabled);
                            cx.notify();
                        }),
                    )),
            );

            // CLI version + login command row
            card = card.child(self.setting_divider(p)).child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().w(px(7.)).h(px(7.)).rounded_full().bg(if installed { rgb(p.status_ok) } else { rgb(p.border_strong) }))
                            .child(div().text_xs().text_color(rgb(p.text_secondary)).child(format!("CLI: {cli_version}"))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .when_some(login_cmd, |el, cmd| {
                                el.child(self.secondary_btn(
                                    SharedString::from(format!("ag-login-{}", agent.key())),
                                    i18n::text(lang, "set.prov.copy_login"),
                                    p,
                                    cx.listener(move |this, _, _, cx| {
                                        this.copy_to_clipboard(cmd.clone(), copied_msg, cx);
                                    }),
                                ))
                            })
                            .child(self.secondary_btn(
                                SharedString::from(format!("ag-redetect-{}", agent.key())),
                                i18n::text(lang, "set.prov.redetect"),
                                p,
                                cx.listener(|this, _, _, cx| {
                                    let _ = this.state.refresh_provider_snapshots(true);
                                    cx.notify();
                                }),
                            )),
                    ),
            );

            for code in warnings {
                card = card.child(
                    div()
                        .p_2()
                        .rounded_lg()
                        .bg(rgb(p.sidebar_bg))
                        .border_1()
                        .border_color(rgb(p.status_warn))
                        .text_xs()
                        .text_color(rgb(p.status_warn))
                        .child(i18n::diagnostic_message(lang, code)),
                );
            }

            cards = cards.child(card);
        }

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text_primary))
                            .child(i18n::text(lang, "settings.agents")),
                    )
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "set.agents.subtitle"))),
            )
            .child(host_row)
            .child(cards)
    }
}
