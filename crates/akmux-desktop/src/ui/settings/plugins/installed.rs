//! Settings → Plugins Hub: Installed plugins 2-column card grid with per-Agent installation badges (`#3`, `#7`, `#8`).

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::*;

use crate::i18n;
use crate::state::PluginsSourceTab;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_installed_plugins_list(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let query = self.skill_ui.search_input.read(cx).value().trim().to_ascii_lowercase();
        let filtered: Vec<&InstalledPluginDto> = self
            .state
            .installed_plugins
            .iter()
            .filter(|pl| query.is_empty() || pl.name.to_ascii_lowercase().contains(&query) || pl.description.to_ascii_lowercase().contains(&query))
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
                        .child(lucide(IconName::Plug, 20., p.text_secondary))
                        .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::pick(
                            lang,
                            "暂无已安装的插件，切换到「在线市场」一键安装或添加插件市场。",
                            "No plugins installed yet. Browse Online marketplaces or add a custom marketplace.",
                        )))
                        .child(self.secondary_btn(
                            "btn-browse-online-plugins",
                            i18n::pick(lang, "浏览在线市场", "Browse Online"),
                            p,
                            cx.listener(|t, _, _, cx| {
                                t.state.plugins_source_tab = PluginsSourceTab::Online;
                                let _ = t.state.refresh_marketplaces();
                                let _ = t.state.refresh_marketplace_catalog(MarketplaceKind::Plugin);
                                cx.notify();
                            }),
                        )),
                )
                .into_any_element();
        }

        let mut cards: Vec<AnyElement> = Vec::with_capacity(filtered.len());
        let no_desc = i18n::pick(lang, "暂无说明", "No description");
        for (idx, pl) in filtered.into_iter().enumerate() {
            let pid_open = pl.id.clone();
            let pid_toggle = pl.id.clone();
            let pid_del = pl.id.clone();
            let enabled = pl.enabled;

            let mut agent_badges = div().flex().items_center().gap_1().min_w_0();
            if pl.agents.is_empty() {
                agent_badges = agent_badges.child(
                    div()
                        .h(px(22.))
                        .px_2()
                        .rounded_md()
                        .flex_shrink_0()
                        .bg(rgb(p.sidebar_bg))
                        .border_1()
                        .border_color(rgb(p.border))
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_size(px(10.5))
                        .text_color(rgb(p.text_secondary))
                        .child(lucide(IconName::Globe, 10., p.text_secondary))
                        .child(i18n::pick(lang, "全部智能体", "All Agents")),
                );
            } else {
                for &ag in &pl.agents {
                    agent_badges = agent_badges.child(self.installed_agent_pill(ag, p));
                }
            }

            let toggle_ctrl = div()
                .id(SharedString::from(format!("plg-act-{idx}")))
                .flex()
                .items_center()
                .gap_1p5()
                .flex_shrink_0()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(self.toggle_btn(
                    SharedString::from(format!("plg-tg-{idx}")),
                    enabled,
                    p,
                    cx.listener(move |t, _, _, cx| {
                        let _ = t.state.toggle_installed_plugin(&pid_toggle, !enabled);
                        cx.notify();
                    }),
                ))
                .into_any_element();

            let delete_btn = div()
                .id(SharedString::from(format!("plg-del-{idx}")))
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
                    let _ = t.state.remove_installed_plugin(&pid_del);
                    cx.notify();
                }))
                .child(lucide(IconName::Trash, 13., p.status_error))
                .into_any_element();

            let subtitle = (!pl.version.trim().is_empty()).then(|| format!("v{}", pl.version));
            let card = Self::plugins_card_frame(SharedString::from(format!("plg-card-{idx}")), true, p)
                .on_click(cx.listener(move |t, _, _, cx| {
                    t.active_overlay = ActiveOverlay::PluginDetailModal { plugin_id: pid_open.clone() };
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(Self::plugins_card_header(IconName::Plug, pl.name.clone(), subtitle, Some(toggle_ctrl), p))
                        .child(Self::plugins_card_description(&pl.description, no_desc, p)),
                )
                .child(Self::plugins_card_footer(agent_badges, Some(delete_btn), p))
                .into_any_element();

            cards.push(card);
        }

        Self::plugins_card_grid(cards).into_any_element()
    }
}
