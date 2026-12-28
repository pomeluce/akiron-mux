//! Settings → Plugins Hub (`#7`, `#8`, `9e`):
//! - Top bar left: `Plugins` / `Skills` / `MCP` tabs
//! - Top bar right: Search input, `+ Add ▾` menu (Add Plugin Marketplace / Add MCP Server / Add Skill Marketplace / New or Import Skill), Host dropdown
//! - Sub-bar: `Installed` vs `Online` marketplace split with toggleable marketplace source chips
//! - Submodules: `installed.rs`, `marketplace.rs`, `mcp.rs`.

mod installed;
mod marketplace;
mod mcp;

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
use crate::state::{PluginsSourceTab, PluginsTab};
use crate::theme::NeutralPalette;
use crate::ui::icons::{agent_icon, lucide};
use crate::ui::{ActiveOverlay, AkironMuxApp};

/// Uniform fixed height for all 2-column Plugins Hub cards (Installed Skills, Plugins, MCP, Online Marketplace)
/// so verbose descriptions never stretch sibling cards in the same row.
pub(in crate::ui) const PLUGINS_CARD_HEIGHT: f32 = 158.0;
const PLUGINS_CARD_DESC_HEIGHT: f32 = 34.0;
const PLUGINS_CARD_DESC_LINE_HEIGHT: f32 = 17.0;

/// Collapses embedded newlines, tabs, and repeated spaces so multi-line descriptions flow cleanly
/// across the 2-line card preview before truncating with an ellipsis (`…`).
pub(crate) fn normalize_card_description(raw: &str) -> String
{
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl AkironMuxApp
{
    pub(in crate::ui) fn render_settings_plugins(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let active_tab = self.state.plugins_tab;
        let source_tab = self.state.plugins_source_tab;
        let host_label = i18n::host_display_name(lang, self.state.hosts.iter().find(|h| h.host_id == self.state.skills_host_id));
        let add_menu_open = matches!(self.active_overlay, ActiveOverlay::PluginsAddMenu { .. });

        // Left: Plugins / Skills / MCP tabs
        let left_tabs = div()
            .flex()
            .items_center()
            .gap_1()
            .child(self.seg_btn(
                "plug-tab-plugins",
                i18n::pick(lang, "插件", "Plugins"),
                active_tab == PluginsTab::Plugins,
                p,
                cx.listener(|t, _, _, cx| {
                    t.state.plugins_tab = PluginsTab::Plugins;
                    let _ = t.state.refresh_installed_plugins();
                    if t.state.plugins_source_tab == PluginsSourceTab::Online {
                        let _ = t.state.refresh_marketplace_catalog(MarketplaceKind::Plugin);
                    }
                    cx.notify();
                }),
            ))
            .child(self.seg_btn(
                "plug-tab-skills",
                i18n::text(lang, "settings.skills"),
                active_tab == PluginsTab::Skills,
                p,
                cx.listener(|t, _, _, cx| {
                    t.state.plugins_tab = PluginsTab::Skills;
                    let _ = t.state.refresh_skills();
                    if t.state.plugins_source_tab == PluginsSourceTab::Online {
                        let _ = t.state.refresh_marketplace_catalog(MarketplaceKind::Skill);
                    }
                    cx.notify();
                }),
            ))
            .child(self.seg_btn(
                "plug-tab-mcp",
                "MCP",
                active_tab == PluginsTab::Mcp,
                p,
                cx.listener(|t, _, _, cx| {
                    t.state.plugins_tab = PluginsTab::Mcp;
                    let _ = t.state.refresh_mcp_servers();
                    if t.state.plugins_source_tab == PluginsSourceTab::Online {
                        let _ = t.state.refresh_marketplace_catalog(MarketplaceKind::Mcp);
                    }
                    cx.notify();
                }),
            ));

        // Right: Search + [+ Add ▾] + Host selector dropdown
        let right_toolbar = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().w(px(184.)).child(Input::new(&self.skill_ui.search_input)))
            .child(
                div()
                    .id("btn-plugins-add-menu")
                    .relative()
                    .h_8()
                    .px_2p5()
                    .rounded_lg()
                    .cursor_pointer()
                    .flex_shrink_0()
                    .bg(if add_menu_open { rgb(p.active_bg) } else { rgb(p.primary_btn_bg) })
                    .border_1()
                    .border_color(if add_menu_open { rgb(p.accent_bg) } else { rgb(p.border_strong) })
                    .hover(|s| s.bg(rgb(p.primary_btn_hover)))
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(p.primary_btn_fg))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.active_overlay = if matches!(this.active_overlay, ActiveOverlay::PluginsAddMenu { .. }) {
                            ActiveOverlay::None
                        } else {
                            ActiveOverlay::PluginsAddMenu {
                                anchor_key: "plugins-add-btn".into(),
                            }
                        };
                        cx.notify();
                    }))
                    .child(self.anchor_tracker("plugins-add-btn"))
                    .child(lucide(IconName::Plus, 13., p.primary_btn_fg))
                    .child(i18n::pick(lang, "添加", "Add"))
                    .child(lucide(IconName::ChevronDown, 12., p.text_secondary)),
            )
            .child(self.dropdown_trigger("dd-plugins-host", "plugins_host", host_label, None, false, p, cx));

        // Sub-bar: Installed vs Online marketplace split (with independent catalogs for Plugins / Skills / MCP)
        let source_bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(self.seg_btn(
                        "plug-src-installed",
                        i18n::pick(lang, "已安装", "Installed"),
                        source_tab == PluginsSourceTab::Installed,
                        p,
                        cx.listener(|t, _, _, cx| {
                            t.state.plugins_source_tab = PluginsSourceTab::Installed;
                            cx.notify();
                        }),
                    ))
                    .child(self.seg_btn(
                        "plug-src-online",
                        i18n::pick(lang, "在线市场", "Online"),
                        source_tab == PluginsSourceTab::Online,
                        p,
                        cx.listener(|t, _, _, cx| {
                            t.state.plugins_source_tab = PluginsSourceTab::Online;
                            let _ = t.state.refresh_marketplaces();
                            let kind = t.state.active_marketplace_kind();
                            let _ = t.state.refresh_marketplace_catalog(kind);
                            cx.notify();
                        }),
                    )),
            )
            .child(div().flex().items_center().gap_1p5().child(self.secondary_btn(
                "btn-plugins-refresh",
                i18n::text(lang, "inspector.refresh"),
                p,
                cx.listener(|t, _, _, cx| {
                    let _ = t.state.refresh_installed_plugins();
                    let _ = t.state.refresh_skills();
                    let _ = t.state.refresh_mcp_servers();
                    let _ = t.state.refresh_marketplaces();
                    if t.state.plugins_source_tab == PluginsSourceTab::Online {
                        let kind = t.state.active_marketplace_kind();
                        let _ = t.state.refresh_marketplace_catalog(kind);
                    }
                    cx.notify();
                }),
            )));

        let body: AnyElement = if source_tab == PluginsSourceTab::Online {
            let filter_kind = self.state.active_marketplace_kind();
            self.render_marketplace_online_tab(filter_kind, p, cx).into_any_element()
        } else {
            match active_tab {
                PluginsTab::Plugins => self.render_installed_plugins_list(p, cx).into_any_element(),
                PluginsTab::Skills => self.render_settings_skills(p, cx).into_any_element(),
                PluginsTab::Mcp => self.render_settings_mcp(p, cx).into_any_element(),
            }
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
                    .child(i18n::text(lang, "settings.plugins")),
            )
            .child(div().flex().flex_wrap().items_center().justify_between().gap_2p5().child(left_tabs).child(right_toolbar))
            .child(source_bar)
            .child(body)
    }

    /// Balanced 2-column uniform-height card grid shared across Installed Skills / Plugins / MCP and Online Marketplace.
    pub(in crate::ui) fn plugins_card_grid(cards: Vec<AnyElement>) -> Div
    {
        let mut grid = div().flex().flex_col().gap_3();
        let mut iter = cards.into_iter();
        while let Some(first) = iter.next() {
            let mut row = div().flex().items_stretch().gap_3().child(first);
            if let Some(second) = iter.next() {
                row = row.child(second);
            } else {
                row = row.child(div().flex_1().min_w_0());
            }
            grid = grid.child(row);
        }
        grid
    }

    /// Fixed-height card shell shared by every Plugins Hub 2-column card.
    pub(in crate::ui) fn plugins_card_frame(id: impl Into<ElementId>, clickable: bool, p: NeutralPalette) -> Stateful<Div>
    {
        div()
            .id(id)
            .flex_1()
            .min_w_0()
            .h(px(PLUGINS_CARD_HEIGHT))
            .overflow_hidden()
            .p_3p5()
            .rounded_2xl()
            .bg(rgb(p.card_bg))
            .border_1()
            .border_color(rgb(p.border))
            .hover(|s| s.border_color(rgb(p.border_strong)))
            .when(clickable, |el| el.cursor_pointer())
            .flex()
            .flex_col()
            .justify_between()
            .gap_2p5()
    }

    /// Fixed-height top header row (32×32 icon tile + truncated title/subtitle + optional trailing control).
    pub(in crate::ui) fn plugins_card_header(icon: IconName, title: String, subtitle: Option<String>, trailing: Option<AnyElement>, p: NeutralPalette) -> Div
    {
        div()
            .h(px(36.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .w(px(32.))
                            .h(px(32.))
                            .rounded_xl()
                            .flex_shrink_0()
                            .bg(rgb(p.sidebar_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(lucide(icon, 15., p.text_primary)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .gap_0p5()
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.text_primary)).truncate().child(title))
                            .when_some(subtitle.filter(|s| !s.trim().is_empty()), |el, sub| {
                                el.child(div().text_size(px(10.5)).text_color(rgb(p.text_secondary)).truncate().child(sub))
                            }),
                    ),
            )
            .when_some(trailing, |el, t| el.child(t))
    }

    /// Fixed 2-line description preview clamped with `…` so overflowing descriptions never grow the card.
    pub(in crate::ui) fn plugins_card_description(raw: &str, empty_fallback: &'static str, p: NeutralPalette) -> Div
    {
        let normalized = normalize_card_description(raw);
        let text = if normalized.is_empty() { empty_fallback.to_owned() } else { normalized };
        div()
            .w_full()
            .min_w_0()
            .h(px(PLUGINS_CARD_DESC_HEIGHT))
            .flex_shrink_0()
            .text_xs()
            .line_height(px(PLUGINS_CARD_DESC_LINE_HEIGHT))
            .text_color(rgb(p.text_secondary))
            .line_clamp(2)
            .text_ellipsis()
            .child(text)
    }

    /// Fixed single-row card footer with horizontal overflow clipping so badges never wrap onto a second row.
    pub(in crate::ui) fn plugins_card_footer(left: impl IntoElement, right: Option<AnyElement>, p: NeutralPalette) -> Div
    {
        div()
            .h(px(38.))
            .flex_shrink_0()
            .pt_2()
            .border_t_1()
            .border_color(rgb(p.border))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().flex_1().min_w_0().overflow_hidden().flex().items_center().gap_1().child(left))
            .when_some(right, |el, r| el.child(r))
    }

    /// Theme-consistent installed Agent badge (`[brand icon] AgentName`) shared by Plugin & MCP cards (`#3`).
    pub(in crate::ui) fn installed_agent_pill(&self, agent: AgentKind, p: NeutralPalette) -> Div
    {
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
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(p.text_primary))
            .child(agent_icon(agent, 11., p))
            .child(agent.display_name())
    }

    /// Interactive per-Agent toggle pill (`[brand icon] AgentName [status dot]`) shared by Installed Skills & MCP cards.
    pub(in crate::ui) fn agent_toggle_pill(
        &self,
        id: impl Into<ElementId>,
        agent: AgentKind,
        enabled: bool,
        p: NeutralPalette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div>
    {
        div()
            .id(id)
            .h(px(22.))
            .px_2()
            .rounded_md()
            .cursor_pointer()
            .flex_shrink_0()
            .border_1()
            .border_color(if enabled { rgb(p.border_strong) } else { rgb(p.border) })
            .bg(if enabled { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
            .opacity(if enabled { 1.0 } else { 0.52 })
            .hover(|s| s.bg(rgb(p.hover_bg)))
            .flex()
            .items_center()
            .gap_1()
            .text_size(px(10.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(p.text_primary))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |ev, window, cx| {
                cx.stop_propagation();
                on_click(ev, window, cx);
            })
            .child(agent_icon(agent, 11., p))
            .child(agent.display_name())
            .child(div().w(px(5.)).h(px(5.)).rounded_full().bg(rgb(if enabled { p.status_ok } else { p.border_strong })))
    }
}

#[cfg(test)]
mod tests
{
    use super::normalize_card_description;

    #[test]
    fn normalizes_multiline_and_sparse_card_descriptions()
    {
        assert_eq!(normalize_card_description("  First line.\n\n  Second\tline.  "), "First line. Second line.");
        assert_eq!(normalize_card_description("   \n\t  "), "");
        assert_eq!(normalize_card_description("支持多行\n描述自动折叠省略"), "支持多行 描述自动折叠省略");
    }
}
