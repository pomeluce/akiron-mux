//! Marketplace, MCP Server, and Plugin detail/add modals (`#7`, `#8`).

use akmux_protocol::*;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
use crate::state::ToastLevel;
use crate::theme::NeutralPalette;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    /// Add Plugin or Skill Marketplace modal (`#7`).
    pub(in crate::ui) fn overlay_add_marketplace_modal(&self, kind: MarketplaceKind, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let title = match kind {
            MarketplaceKind::Plugin => i18n::pick(lang, "添加插件市场", "Add Plugin Marketplace"),
            MarketplaceKind::Mcp => i18n::pick(lang, "添加 MCP 市场", "Add MCP Marketplace"),
            MarketplaceKind::Skill => i18n::pick(lang, "添加 Skill 市场", "Add Skill Marketplace"),
        };
        let hint = i18n::pick(
            lang,
            "支持 GitHub 仓库（如 owner/repo 或 https://github.com/owner/repo）或 HTTPS JSON 清单地址。",
            "Supports GitHub repos (owner/repo or https://github.com/owner/repo) or an HTTPS JSON manifest URL.",
        );
        self.modal_box(500., title, p, cx)
            .child(div().text_xs().text_color(rgb(p.text_secondary)).child(hint))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::pick(lang, "市场名称", "Marketplace Name")))
                    .child(Input::new(&self.marketplace_name_input)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(p.text_secondary))
                            .child(i18n::pick(lang, "市场地址 / 仓库", "URL or GitHub Repo")),
                    )
                    .child(Input::new(&self.marketplace_url_input)),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(self.secondary_btn(
                        "btn-mkt-add-cancel",
                        i18n::text(lang, "action.cancel"),
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                    ))
                    .child(self.primary_btn(
                        "btn-mkt-add-ok",
                        i18n::pick(lang, "添加", "Add"),
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let url = this.marketplace_url_input.read(cx).value().trim().to_owned();
                            if url.is_empty() {
                                return;
                            }
                            let name_raw = this.marketplace_name_input.read(cx).value().trim().to_owned();
                            let name = if name_raw.is_empty() { url.clone() } else { name_raw };
                            if this.state.add_marketplace(name, kind, url).is_ok() {
                                this.state.plugins_tab = match kind {
                                    MarketplaceKind::Plugin => crate::state::PluginsTab::Plugins,
                                    MarketplaceKind::Mcp => crate::state::PluginsTab::Mcp,
                                    MarketplaceKind::Skill => crate::state::PluginsTab::Skills,
                                };
                                this.state.plugins_source_tab = crate::state::PluginsSourceTab::Online;
                                let msg = i18n::pick(this.state.language, "市场源已添加", "Marketplace added");
                                this.state.push_toast(ToastLevel::Success, msg);
                                this.active_overlay = ActiveOverlay::None;
                            }
                            cx.notify();
                        }),
                    )),
            )
    }

    /// Add MCP Server modal launched from `+ Add ▾` (`#7`).
    pub(in crate::ui) fn overlay_add_mcp_modal(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let enabled_agents = self.state.skills_host_enabled_agents();
        let target_agent = if enabled_agents.contains(&self.mcp_form_agent) {
            self.mcp_form_agent
        } else {
            enabled_agents.first().copied().unwrap_or(self.mcp_form_agent)
        };
        let target_transport = self.mcp_form_transport;
        let mut agent_bar = div().flex().flex_wrap().gap_1();
        for &a in &enabled_agents {
            agent_bar = agent_bar.child(self.seg_btn(
                SharedString::from(format!("mcp-m-ag-{}", a.key())),
                a.display_name(),
                target_agent == a,
                p,
                cx.listener(move |t, _, _, cx| {
                    t.mcp_form_agent = a;
                    cx.notify();
                }),
            ));
        }

        self.modal_box(520., i18n::text(lang, "set.mcp.add_title"), p, cx)
            .child(
                div().flex().flex_wrap().items_center().justify_between().gap_2().child(agent_bar).child(
                    div()
                        .flex()
                        .gap_1()
                        .child(self.seg_btn(
                            "mcp-m-stdio",
                            "Stdio",
                            target_transport == McpTransportKind::Stdio,
                            p,
                            cx.listener(|t, _, _, cx| {
                                t.mcp_form_transport = McpTransportKind::Stdio;
                                cx.notify();
                            }),
                        ))
                        .child(self.seg_btn(
                            "mcp-m-http",
                            "HTTP / SSE",
                            target_transport == McpTransportKind::Http,
                            p,
                            cx.listener(|t, _, _, cx| {
                                t.mcp_form_transport = McpTransportKind::Http;
                                cx.notify();
                            }),
                        )),
                ),
            )
            .child(Input::new(&self.mcp_name_input))
            .when(target_transport == McpTransportKind::Stdio, |el| {
                el.child(Input::new(&self.mcp_command_input)).child(Input::new(&self.mcp_args_input))
            })
            .when(target_transport == McpTransportKind::Http, |el| el.child(Input::new(&self.mcp_url_input)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(self.secondary_btn(
                        "btn-mcp-m-cancel",
                        i18n::text(lang, "action.cancel"),
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                    ))
                    .child(self.primary_btn(
                        "btn-mcp-m-save",
                        i18n::text(lang, "set.mcp.save_btn"),
                        p,
                        cx.listener(move |this, _, window, cx| {
                            let name = this.mcp_name_input.read(cx).value().trim().to_owned();
                            if name.is_empty() {
                                return;
                            }
                            let (cmd, args, url) = match this.mcp_form_transport {
                                McpTransportKind::Stdio => {
                                    let c = this.mcp_command_input.read(cx).value().trim().to_owned();
                                    let a: Vec<String> = this.mcp_args_input.read(cx).value().split_whitespace().map(ToOwned::to_owned).collect();
                                    (Some(c), a, None)
                                }
                                McpTransportKind::Http => {
                                    let u = this.mcp_url_input.read(cx).value().trim().to_owned();
                                    (None, Vec::new(), Some(u))
                                }
                            };
                            if this.state.save_mcp_server(target_agent, name, this.mcp_form_transport, cmd, args, url, true).is_ok() {
                                this.mcp_name_input.update(cx, |i, cx| i.set_value("", window, cx));
                                this.mcp_command_input.update(cx, |i, cx| i.set_value("", window, cx));
                                this.mcp_args_input.update(cx, |i, cx| i.set_value("", window, cx));
                                this.mcp_url_input.update(cx, |i, cx| i.set_value("", window, cx));
                                let msg = i18n::pick(this.state.language, "MCP 服务配置已保存", "MCP server saved");
                                this.state.push_toast(ToastLevel::Success, msg);
                                this.active_overlay = ActiveOverlay::None;
                            }
                            cx.notify();
                        }),
                    )),
            )
    }

    /// Concise Plugin detail view (`#8`): Feature intro & Config summary.
    pub(in crate::ui) fn overlay_plugin_detail_modal(&self, plugin_id: String, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let Some(pl) = self.state.installed_plugins.iter().find(|x| x.id == plugin_id).cloned() else {
            return self.modal_box(480., i18n::pick(lang, "插件详情", "Plugin Details"), p, cx);
        };
        let pid_toggle = pl.id.clone();
        let pid_del = pl.id.clone();
        let enabled = pl.enabled;

        let mut agents_row = div().flex().flex_wrap().items_center().gap_1p5();
        for &ag in &pl.agents {
            agents_row = agents_row.child(self.installed_agent_pill(ag, p));
        }

        self.modal_box(520., &pl.name, p, cx)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(format!("v{}", pl.version)))
                    .child(self.toggle_btn(
                        "plg-det-tg",
                        enabled,
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.state.toggle_installed_plugin(&pid_toggle, !enabled);
                            cx.notify();
                        }),
                    )),
            )
            .when(!pl.agents.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(p.text_secondary))
                                .child(i18n::pick(lang, "已安装智能体", "Installed Agents")),
                        )
                        .child(agents_row),
                )
            })
            .when(!pl.description.trim().is_empty(), |el| {
                el.child(div().text_sm().text_color(rgb(p.text_primary)).child(pl.description.clone()))
            })
            .child(
                div()
                    .p_3()
                    .rounded_xl()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text_secondary))
                            .child(i18n::pick(lang, "配置", "Configuration")),
                    )
                    .when(!pl.source_url.trim().is_empty(), |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(rgb(p.text_secondary))
                                .truncate()
                                .child(format!("{}: {}", i18n::pick(lang, "来源", "Source"), pl.source_url)),
                        )
                    })
                    .child(div().text_xs().text_color(rgb(p.text_primary)).child(if pl.config_summary.is_empty() {
                        i18n::pick(lang, "默认托管配置", "Default managed configuration").to_owned()
                    } else {
                        pl.config_summary.clone()
                    })),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(self.secondary_btn(
                        "plg-det-rm",
                        i18n::text(lang, "action.delete"),
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.state.remove_installed_plugin(&pid_del);
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                    ))
                    .child(self.primary_btn(
                        "plg-det-close",
                        i18n::pick(lang, "关闭", "Close"),
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                    )),
            )
    }

    /// Concise MCP Server detail view (`#8`): Feature intro & Config summary.
    pub(in crate::ui) fn overlay_mcp_detail_modal(&self, agent: AgentKind, name: String, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let Some(srv) = self.state.mcp_servers.iter().find(|s| s.agent == agent && s.name == name).cloned() else {
            return self.modal_box(480., &name, p, cx);
        };
        let nm_toggle = srv.name.clone();
        let nm_del = srv.name.clone();
        let enabled = srv.enabled;
        let transport_lbl = match srv.transport {
            McpTransportKind::Stdio => "Stdio",
            McpTransportKind::Http => "HTTP / SSE",
        };
        let endpoint = match srv.transport {
            McpTransportKind::Http => srv.url.clone().unwrap_or_default(),
            McpTransportKind::Stdio => {
                let cmd = srv.command.as_deref().unwrap_or("");
                if srv.args.is_empty() {
                    cmd.to_owned()
                } else {
                    format!("{cmd} {}", srv.args.join(" "))
                }
            }
        };

        let siblings: Vec<McpServerDto> = self.state.mcp_servers.iter().filter(|s| s.name == srv.name).cloned().collect();
        let mut agent_rows = div().flex().flex_col().gap_1p5();
        for (i, sib) in siblings.iter().enumerate() {
            let sib_ag = sib.agent;
            let sib_nm_tg = sib.name.clone();
            let sib_nm_del = sib.name.clone();
            let sib_en = sib.enabled;
            let last_one = siblings.len() <= 1;
            agent_rows = agent_rows.child(
                div()
                    .px_2p5()
                    .py_1p5()
                    .rounded_lg()
                    .bg(rgb(p.card_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(self.installed_agent_pill(sib_ag, p))
                            .child(div().text_size(px(11.)).text_color(rgb(p.text_secondary)).truncate().child(sib.source_path.clone())),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
                            .child(self.toggle_btn(
                                SharedString::from(format!("mcp-det-ag-tg-{i}")),
                                sib_en,
                                p,
                                cx.listener(move |this, _, _, cx| {
                                    let _ = this.state.toggle_mcp_server(sib_ag, &sib_nm_tg, !sib_en);
                                    cx.notify();
                                }),
                            ))
                            .child(self.secondary_btn(
                                SharedString::from(format!("mcp-det-ag-rm-{i}")),
                                i18n::text(lang, "action.delete"),
                                p,
                                cx.listener(move |this, _, _, cx| {
                                    let _ = this.state.delete_mcp_server(sib_ag, &sib_nm_del);
                                    if last_one {
                                        this.active_overlay = ActiveOverlay::None;
                                    }
                                    cx.notify();
                                }),
                            )),
                    ),
            );
        }

        self.modal_box(540., &srv.name, p, cx)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(p.text_secondary))
                            .child(format!("{}: {transport_lbl}", i18n::pick(lang, "传输方式", "Transport"))),
                    )
                    .child(self.toggle_btn(
                        "mcp-det-tg",
                        enabled,
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.state.toggle_mcp_server(agent, &nm_toggle, !enabled);
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .p_3()
                    .rounded_xl()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text_secondary))
                            .child(i18n::pick(lang, "已安装的智能体", "Installed Agents")),
                    )
                    .child(agent_rows),
            )
            .child(
                div()
                    .p_3()
                    .rounded_xl()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text_secondary))
                            .child(i18n::pick(lang, "连接配置", "Configuration")),
                    )
                    .child(div().text_xs().text_color(rgb(p.text_primary)).child(endpoint))
                    .when(!srv.env_keys.is_empty(), |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(rgb(p.text_secondary))
                                .child(format!("{}: {}", i18n::pick(lang, "环境变量", "Env keys"), srv.env_keys.join(", "))),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(self.secondary_btn(
                        "mcp-det-rm",
                        i18n::text(lang, "action.delete"),
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.state.delete_mcp_server(agent, &nm_del);
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                    ))
                    .child(self.primary_btn(
                        "mcp-det-close",
                        i18n::pick(lang, "关闭", "Close"),
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                    )),
            )
    }
}
