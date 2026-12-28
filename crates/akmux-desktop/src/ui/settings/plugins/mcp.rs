//! Settings → Plugins Hub: Installed MCP Servers 2-column card grid with per-Agent badges & toggles (`#3`, `#7`, `#8`).

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::*;

use crate::i18n;
use crate::state::SettingsSection;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::{ActiveOverlay, AkironMuxApp};

struct GroupedMcpCard
{
    name: String,
    transport: McpTransportKind,
    summary: String,
    agents: Vec<(AgentKind, bool)>,
}

fn format_mcp_summary(srv: &McpServerDto) -> String
{
    match srv.transport {
        McpTransportKind::Http => srv.url.clone().unwrap_or_default(),
        McpTransportKind::Stdio => {
            let cmd = srv.command.as_deref().unwrap_or("");
            if srv.args.is_empty() {
                cmd.to_owned()
            } else {
                format!("{cmd} {}", srv.args.join(" "))
            }
        }
    }
}

impl AkironMuxApp
{
    pub(in crate::ui) fn render_settings_mcp(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let query = self.skill_ui.search_input.read(cx).value().trim().to_ascii_lowercase();
        let enabled_agents = self.state.skills_host_enabled_agents();
        if enabled_agents.is_empty() {
            return self
                .settings_card(p)
                .child(div().text_sm().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "nav.no_enabled_agents")))
                .child(div().flex().child(self.primary_btn(
                    "btn-mcp-goto-agents",
                    i18n::text(lang, "set.agents.goto_manage"),
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.state.open_settings(Some(SettingsSection::Agents));
                        cx.notify();
                    }),
                )))
                .into_any_element();
        }

        let filtered: Vec<&McpServerDto> = self
            .state
            .mcp_servers
            .iter()
            .filter(|s| {
                query.is_empty()
                    || s.name.to_ascii_lowercase().contains(&query)
                    || s.command.as_deref().unwrap_or("").to_ascii_lowercase().contains(&query)
                    || s.url.as_deref().unwrap_or("").to_ascii_lowercase().contains(&query)
                    || s.agent.display_name().to_ascii_lowercase().contains(&query)
            })
            .collect();

        if filtered.is_empty() {
            return self
                .settings_card(p)
                .child(
                    div()
                        .py_6()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .child(lucide(IconName::Server, 20., p.text_secondary))
                        .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "set.mcp.empty")))
                        .child(
                            div()
                                .id("btn-mcp-empty-add")
                                .h_8()
                                .px_3()
                                .rounded_lg()
                                .cursor_pointer()
                                .bg(rgb(p.secondary_btn_bg))
                                .border_1()
                                .border_color(rgb(p.secondary_btn_border))
                                .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.secondary_btn_fg))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_add_mcp_modal(window, cx);
                                }))
                                .child(lucide(IconName::Plus, 13., p.secondary_btn_fg))
                                .child(i18n::pick(lang, "添加 MCP 服务器", "Add MCP Server")),
                        ),
                )
                .into_any_element();
        }

        // Group identical `(name, transport, summary)` MCP entries across Agents so users see one clean
        // card listing every Agent it is installed on, while keeping distinct configs separate (`#3`).
        let mut grouped: Vec<GroupedMcpCard> = Vec::new();
        for srv in filtered {
            let summary = format_mcp_summary(srv);
            if let Some(existing) = grouped.iter_mut().find(|g| g.name == srv.name && g.transport == srv.transport && g.summary == summary) {
                if !existing.agents.iter().any(|(a, _)| *a == srv.agent) {
                    existing.agents.push((srv.agent, srv.enabled));
                }
            } else {
                grouped.push(GroupedMcpCard {
                    name: srv.name.clone(),
                    transport: srv.transport,
                    summary,
                    agents: vec![(srv.agent, srv.enabled)],
                });
            }
        }

        let mut cards: Vec<AnyElement> = Vec::with_capacity(grouped.len());
        let no_endpoint = i18n::pick(lang, "无连接参数", "No endpoint configured");
        for (idx, grp) in grouped.into_iter().enumerate() {
            let primary_agent = grp.agents.first().map(|(a, _)| *a).unwrap_or(AgentKind::Codex);
            let nm_open = grp.name.clone();
            let nm_toggle_all = grp.name.clone();
            let nm_del_all = grp.name.clone();
            let all_agents_for_toggle: Vec<AgentKind> = grp.agents.iter().map(|(a, _)| *a).collect();
            let all_agents_for_del = all_agents_for_toggle.clone();
            let any_enabled = grp.agents.iter().any(|(_, en)| *en);
            let transport_label = match grp.transport {
                McpTransportKind::Stdio => "Stdio",
                McpTransportKind::Http => "HTTP",
            };

            let mut agent_pills = div().flex().items_center().gap_1().min_w_0();
            for &(ag, en) in &grp.agents {
                let nm_ag = grp.name.clone();
                agent_pills = agent_pills.child(self.agent_toggle_pill(
                    SharedString::from(format!("mcp-ag-{idx}-{}", ag.key())),
                    ag,
                    en,
                    p,
                    cx.listener(move |t, _, _, cx| {
                        let _ = t.state.toggle_mcp_server(ag, &nm_ag, !en);
                        cx.notify();
                    }),
                ));
            }

            let toggle_ctrl = div()
                .id(SharedString::from(format!("mcp-act-{idx}")))
                .flex()
                .items_center()
                .flex_shrink_0()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(self.toggle_btn(
                    SharedString::from(format!("mcp-tg-{idx}")),
                    any_enabled,
                    p,
                    cx.listener(move |t, _, _, cx| {
                        let target_state = !any_enabled;
                        for &ag in &all_agents_for_toggle {
                            let _ = t.state.toggle_mcp_server(ag, &nm_toggle_all, target_state);
                        }
                        cx.notify();
                    }),
                ))
                .into_any_element();

            let delete_btn = div()
                .id(SharedString::from(format!("mcp-del-{idx}")))
                .w(px(26.))
                .h(px(26.))
                .rounded_md()
                .cursor_pointer()
                .flex_shrink_0()
                .hover(|s| s.bg(rgb(p.active_bg)))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |t, _, _, cx| {
                    cx.stop_propagation();
                    for &ag in &all_agents_for_del {
                        let _ = t.state.delete_mcp_server(ag, &nm_del_all);
                    }
                    cx.notify();
                }))
                .child(lucide(IconName::Trash, 13., p.status_error))
                .into_any_element();

            let card = Self::plugins_card_frame(SharedString::from(format!("mcp-card-{idx}")), true, p)
                .on_click(cx.listener(move |t, _, _, cx| {
                    t.active_overlay = ActiveOverlay::McpDetailModal {
                        agent: primary_agent,
                        name: nm_open.clone(),
                    };
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(Self::plugins_card_header(
                            IconName::Server,
                            grp.name.clone(),
                            Some(transport_label.to_owned()),
                            Some(toggle_ctrl),
                            p,
                        ))
                        .child(Self::plugins_card_description(&grp.summary, no_endpoint, p)),
                )
                .child(Self::plugins_card_footer(agent_pills, Some(delete_btn), p))
                .into_any_element();

            cards.push(card);
        }

        Self::plugins_card_grid(cards).into_any_element()
    }
}
