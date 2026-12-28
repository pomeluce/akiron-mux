//! Settings → Plugins Hub: Online marketplace 2-column card grid, toggleable source strip,
//! theme-consistent multi-agent install button, and target destination selector (`#2`, `#3`, `#4`, `#10`).

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
use crate::state::ToastLevel;
use crate::theme::NeutralPalette;
use crate::ui::icons::{agent_icon, lucide};
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_marketplace_online_tab(&self, kind: MarketplaceKind, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let query = self.skill_ui.search_input.read(cx).value().trim().to_ascii_lowercase();
        let enabled_agents = self.state.skills_host_enabled_agents();

        // Configured Marketplace sources strip
        let sources: Vec<&MarketplaceSourceDto> = self.state.marketplaces.iter().filter(|m| m.kind == kind).collect();
        let mut src_strip = div().flex().flex_wrap().items_center().gap_1p5();
        for (idx, src) in sources.iter().enumerate() {
            let sid_toggle = src.id.clone();
            let sid_del = src.id.clone();
            let enabled = src.enabled;
            let builtin = src.builtin;
            src_strip = src_strip.child(
                div()
                    .h(px(26.))
                    .px_2()
                    .rounded_full()
                    .bg(if enabled { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
                    .border_1()
                    .border_color(if enabled { rgb(p.border_strong) } else { rgb(p.border) })
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .id(SharedString::from(format!("mkt-src-{idx}")))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_size(px(11.))
                            .text_color(if enabled { rgb(p.text_primary) } else { rgb(p.text_secondary) })
                            .on_click(cx.listener(move |t, _, _, cx| {
                                let _ = t.state.toggle_marketplace(&sid_toggle, !enabled);
                                cx.notify();
                            }))
                            .child(div().w(px(5.)).h(px(5.)).rounded_full().bg(rgb(if enabled { p.accent_bg } else { p.border_strong })))
                            .child(src.name.clone()),
                    )
                    .when(!builtin, |el| {
                        el.child(
                            div()
                                .id(SharedString::from(format!("mkt-del-{idx}")))
                                .cursor_pointer()
                                .hover(|s| s.text_color(rgb(p.status_error)))
                                .on_click(cx.listener(move |t, _, _, cx| {
                                    let _ = t.state.remove_marketplace(&sid_del);
                                    cx.notify();
                                }))
                                .child(lucide(IconName::X, 11., p.text_secondary)),
                        )
                    }),
            );
        }

        let items: Vec<&MarketplaceCatalogItemDto> = self
            .state
            .marketplace_catalog_for(kind)
            .iter()
            .filter(|it| {
                it.kind == kind
                    && (query.is_empty()
                        || it.name.to_ascii_lowercase().contains(&query)
                        || it.description.to_ascii_lowercase().contains(&query)
                        || it.source_name.to_ascii_lowercase().contains(&query))
            })
            .collect();

        let body = if items.is_empty() {
            self.settings_card(p)
                .child(div().py_5().text_center().text_xs().text_color(rgb(p.text_secondary)).child(i18n::pick(
                    lang,
                    "当前市场暂无匹配条目，可点击右上角「添加」按钮添加新的市场源。",
                    "No matching items in enabled marketplaces. Use the \"Add\" menu to add another source.",
                )))
                .into_any_element()
        } else {
            let cards: Vec<AnyElement> = items
                .iter()
                .enumerate()
                .map(|(idx, item)| self.render_marketplace_card(item, kind, idx, &enabled_agents, p, cx))
                .collect();
            Self::plugins_card_grid(cards).into_any_element()
        };

        div().flex().flex_col().gap_3().when(!sources.is_empty(), |el| el.child(src_strip)).child(body)
    }

    fn render_marketplace_card(
        &self,
        item: &MarketplaceCatalogItemDto,
        kind: MarketplaceKind,
        idx: usize,
        enabled_agents: &[AgentKind],
        p: NeutralPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement
    {
        let lang = self.state.language;
        let kind_icon = match kind {
            MarketplaceKind::Plugin => IconName::Plug,
            MarketplaceKind::Skill => IconName::Sparkles,
            MarketplaceKind::Mcp => IconName::Server,
        };
        let installed_enabled_count = enabled_agents.iter().filter(|a| item.installed_agents.contains(a)).count();
        let total_enabled = enabled_agents.len();
        let fully_installed = item.installed_global || (total_enabled > 0 && installed_enabled_count >= total_enabled);
        let partially_installed = !fully_installed && (item.installed || installed_enabled_count > 0);

        let btn_label = if fully_installed {
            i18n::pick(lang, "已安装", "Installed").to_owned()
        } else if partially_installed && total_enabled > 1 {
            match lang {
                i18n::Language::ZhCn => format!("已装 {installed_enabled_count}/{total_enabled}"),
                i18n::Language::English => format!("Installed {installed_enabled_count}/{total_enabled}"),
            }
        } else if partially_installed {
            i18n::pick(lang, "已安装", "Installed").to_owned()
        } else {
            i18n::pick(lang, "安装", "Install").to_owned()
        };

        let item_install = item.clone();
        let anchor_key = format!("mkt-inst-anchor-{kind:?}-{idx}");
        let anchor_click = anchor_key.clone();

        // Neutral ChatGPT-aligned button styling: installed/partial uses quiet secondary surface
        // (zero jarring green), and ALWAYS stays interactive so users can install to more Agents (`#2`).
        let is_uninstalled = !fully_installed && !partially_installed;
        let action_btn = div()
            .id(SharedString::from(format!("mkt-inst-{idx}")))
            .relative()
            .h(px(30.))
            .px_2p5()
            .rounded_lg()
            .cursor_pointer()
            .flex_shrink_0()
            .bg(if is_uninstalled { rgb(p.primary_btn_bg) } else { rgb(p.secondary_btn_bg) })
            .border_1()
            .border_color(if is_uninstalled { rgb(p.border_strong) } else { rgb(p.secondary_btn_border) })
            .hover(move |s| s.bg(if is_uninstalled { rgb(p.primary_btn_hover) } else { rgb(p.secondary_btn_hover) }))
            .flex()
            .items_center()
            .justify_center()
            .gap_1()
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(if fully_installed { rgb(p.text_secondary) } else { rgb(p.text_primary) })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.active_overlay = ActiveOverlay::MarketplaceInstallMenu {
                    item: Box::new(item_install.clone()),
                    anchor_key: anchor_click.clone(),
                };
                cx.notify();
            }))
            .child(self.anchor_tracker(anchor_key))
            .when(fully_installed, |el| el.child(lucide(IconName::Check, 11., p.text_secondary)))
            .child(btn_label)
            .child(lucide(IconName::ChevronDown, 11., p.text_secondary))
            .into_any_element();

        // Installed targets badges row (shows brand icons of agents that already have it, or author/transport pill)
        let mut meta_left = div().flex().items_center().gap_1p5().min_w_0();
        if item.installed_global {
            meta_left = meta_left.child(
                div()
                    .px_1p5()
                    .py_0p5()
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
                    .child(i18n::pick(lang, "全局", "Global")),
            );
        } else if !item.installed_agents.is_empty() {
            for &ag in &item.installed_agents {
                meta_left = meta_left.child(
                    div()
                        .w(px(20.))
                        .h(px(20.))
                        .rounded_md()
                        .flex_shrink_0()
                        .bg(rgb(p.sidebar_bg))
                        .border_1()
                        .border_color(rgb(p.border))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(agent_icon(ag, 12., p)),
                );
            }
        } else {
            let badge_txt = if kind == MarketplaceKind::Mcp {
                if item.mcp_url.is_some() {
                    "HTTP"
                } else {
                    "Stdio"
                }
            } else if !item.author.trim().is_empty() {
                item.author.as_str()
            } else {
                item.source_name.as_str()
            };
            meta_left = meta_left.child(
                div()
                    .px_1p5()
                    .py_0p5()
                    .rounded_md()
                    .bg(rgb(p.sidebar_bg))
                    .text_size(px(10.5))
                    .text_color(rgb(p.text_secondary))
                    .truncate()
                    .child(badge_txt.to_owned()),
            );
        }

        let no_desc = i18n::pick(lang, "暂无说明", "No description");
        Self::plugins_card_frame(SharedString::from(format!("mkt-card-{kind:?}-{idx}")), false, p)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(Self::plugins_card_header(kind_icon, item.name.clone(), Some(item.source_name.clone()), None, p))
                    .child(Self::plugins_card_description(&item.description, no_desc, p)),
            )
            .child(Self::plugins_card_footer(meta_left, Some(action_btn), p))
            .into_any_element()
    }

    /// Anchored target destination selector when installing an Online Skill, MCP Server, or Plugin (`#2`, `#10`).
    /// Indicates which targets are already installed while allowing installation to any remaining Agent/Scope.
    pub(in crate::ui) fn overlay_marketplace_install_menu(&self, item: MarketplaceCatalogItemDto, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let enabled_agents = self.state.skills_host_enabled_agents();
        let has_project_cwd = self.state.skills_host_id == self.state.active_host_id && self.state.active_cwd().is_some();

        let heading = match item.kind {
            MarketplaceKind::Skill => i18n::pick(lang, "选择 Skill 安装位置", "Install Skill To"),
            MarketplaceKind::Mcp => i18n::pick(lang, "选择安装到的智能体", "Install MCP Server To"),
            MarketplaceKind::Plugin => i18n::pick(lang, "选择安装到的智能体", "Install Plugin To"),
        };

        let item_global = item.clone();
        let global_done = item.installed_global;
        let global_label = match item.kind {
            MarketplaceKind::Skill => i18n::pick(lang, "全局安装（所有智能体共享）", "Global (Shared by all Agents)"),
            MarketplaceKind::Mcp | MarketplaceKind::Plugin => i18n::pick(lang, "全部已启用智能体", "All enabled Agents"),
        };

        let mut card = self
            .popover_card(264., p)
            .child(
                div()
                    .px_2p5()
                    .py_1()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_secondary))
                    .child(heading),
            )
            .child(
                div()
                    .id("mkt-target-global")
                    .px_2p5()
                    .py_1p5()
                    .rounded_lg()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .text_sm()
                    .text_color(rgb(p.text_primary))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.state.install_marketplace_item_with_target(item_global.clone(), SkillScope::SharedGlobal, None).is_ok() {
                            let msg = i18n::pick(this.state.language, "安装成功", "Installed successfully");
                            this.state.push_toast(ToastLevel::Success, msg);
                        }
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(lucide(IconName::Globe, 14., p.text_secondary))
                            .child(div().truncate().child(global_label)),
                    )
                    .when(global_done, |el| el.child(lucide(IconName::Check, 12., p.accent_bg))),
            );

        if !enabled_agents.is_empty() {
            card = card.child(div().my_0p5().h(px(1.)).bg(rgb(p.border)));
            for agent in enabled_agents {
                let item_ag = item.clone();
                let already_has = item.installed_global || item.installed_agents.contains(&agent);
                let scope = if item.kind == MarketplaceKind::Skill {
                    SkillScope::AgentGlobal
                } else {
                    SkillScope::SharedGlobal
                };
                let label = match lang {
                    i18n::Language::ZhCn => format!("安装给 {}", agent.display_name()),
                    i18n::Language::English => format!("Install for {}", agent.display_name()),
                };
                card = card.child(
                    div()
                        .id(SharedString::from(format!("mkt-target-ag-{}", agent.key())))
                        .px_2p5()
                        .py_1p5()
                        .rounded_lg()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover_bg)))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_sm()
                        .text_color(rgb(p.text_primary))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.state.install_marketplace_item_with_target(item_ag.clone(), scope, Some(agent)).is_ok() {
                                let msg = i18n::pick(this.state.language, "安装成功", "Installed successfully");
                                this.state.push_toast(ToastLevel::Success, msg);
                            }
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(agent_icon(agent, 14., p))
                                .child(div().truncate().child(label)),
                        )
                        .when(already_has, |el| {
                            el.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_secondary))
                                    .child(lucide(IconName::Check, 11., p.accent_bg))
                                    .child(i18n::pick(lang, "已装", "Installed")),
                            )
                        }),
                );
            }
        }

        if item.kind == MarketplaceKind::Skill && has_project_cwd {
            let item_proj = item;
            card = card.child(div().my_0p5().h(px(1.)).bg(rgb(p.border))).child(self.menu_item_icon(
                "mkt-target-project",
                IconName::Folder,
                i18n::pick(lang, "仅当前项目", "Current Project only"),
                p,
                cx.listener(move |this, _, _, cx| {
                    if this.state.install_marketplace_item_with_target(item_proj.clone(), SkillScope::Project, None).is_ok() {
                        let msg = i18n::pick(this.state.language, "安装成功", "Installed successfully");
                        this.state.push_toast(ToastLevel::Success, msg);
                    }
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ));
        }

        card
    }
}
