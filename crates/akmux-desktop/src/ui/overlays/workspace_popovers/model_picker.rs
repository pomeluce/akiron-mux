//! 3-Level Cascading Upward `Agent → Model → Tier` Popover (`#1`, `#2`, `#4`, `#7`).

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::state::SettingsSection;
use crate::theme::NeutralPalette;
use crate::ui::{icons, ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    /// 3-Level Cascading Upward `Agent → Model → Tier` Popover (`#1`, `#2`, `#4`, `#7`),
    /// supporting Codex's 6+1 tiers (`low`..`ultra` + `persistent`), Antigravity's dynamic
    /// Orchestrator Planner/Executor mode, and both Main Composer & Side Chat.
    pub(in crate::ui) fn overlay_composer_agent_model_picker(&self, for_side_chat: bool, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let active_agent = if for_side_chat {
            self.state.selected_side_chat_agent()
        } else {
            self.state.selected_composer_agent()
        };
        let focused_agent = self.picker_focused_agent.or(active_agent).or_else(|| self.state.enabled_agents.first().copied());
        let current_model = if for_side_chat {
            self.state.selected_side_chat_model()
        } else {
            self.state.selected_composer_model()
        };
        let current_thinking = if for_side_chat {
            self.state.selected_side_chat_thinking()
        } else {
            self.state.selected_composer_thinking()
        };
        let filter_q = self.model_search_input.read(cx).value().trim().to_ascii_lowercase();

        // Column 1: Enabled Agents (`144px`)
        let mut col_agents = div()
            .w(px(144.))
            .h_full()
            .pr_2()
            .border_r_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_col()
            .justify_between()
            .gap_2();

        let mut agent_list = div().flex().flex_col().gap_0p5().child(
            div()
                .px_2()
                .py_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.text_secondary))
                .child(i18n::text(lang, "composer.agent_col")),
        );

        for &a in &self.state.enabled_agents {
            let is_focused = Some(a) == focused_agent;
            let is_active = Some(a) == active_agent;
            agent_list = agent_list.child(
                div()
                    .id(SharedString::from(format!("amp-ag-{}", a.key())))
                    .px_2()
                    .py_2()
                    .rounded_lg()
                    .cursor_pointer()
                    .bg(if is_focused { rgb(p.active_bg) } else { rgb(p.popover_bg) })
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1p5()
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered && this.picker_focused_agent != Some(a) {
                            this.picker_focused_agent = Some(a);
                            if !this.state.agent_models.contains_key(&a) {
                                let _ = this.state.refresh_agent_models(a);
                            }
                            this.picker_focused_model = this
                                .state
                                .agent_models
                                .get(&a)
                                .and_then(|list| list.iter().find(|m| m.is_default).or_else(|| list.first()))
                                .map(|m| m.id.clone());
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.picker_focused_agent = Some(a);
                        if for_side_chat {
                            if this.state.selected_side_chat_agent() != Some(a) {
                                this.state.select_side_chat_agent(a);
                            }
                            this.picker_focused_model = this.state.selected_side_chat_model();
                        } else {
                            if this.state.selected_composer_agent() != Some(a) {
                                this.state.select_composer_agent(a);
                            }
                            this.picker_focused_model = this.state.selected_composer_model();
                        }
                        cx.notify();
                    }))
                    .child(
                        div().flex().items_center().gap_1p5().min_w_0().child(icons::agent_icon(a, 14., p)).child(
                            div()
                                .text_xs()
                                .font_weight(if is_focused || is_active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                .text_color(rgb(p.text_primary))
                                .truncate()
                                .child(a.display_name()),
                        ),
                    )
                    .child(if is_active {
                        icons::lucide(IconName::Check, 12., p.accent_bg)
                    } else {
                        icons::lucide(IconName::ChevronRight, 12., p.text_secondary)
                    }),
            );
        }

        col_agents = col_agents.child(agent_list).child(
            div()
                .id("btn-amp-manage-agents")
                .px_2()
                .py_1p5()
                .rounded_md()
                .cursor_pointer()
                .border_t_1()
                .border_color(rgb(p.border))
                .hover(|s| s.bg(rgb(p.hover_bg)))
                .text_xs()
                .text_color(rgb(p.text_secondary))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.active_overlay = ActiveOverlay::None;
                    this.state.open_settings(Some(SettingsSection::Agents));
                    cx.notify();
                }))
                .child(i18n::text(lang, "composer.manage_agents")),
        );

        // Column 2: Models linked to `focused_agent`
        let models = focused_agent.and_then(|a| self.state.agent_models.get(&a)).cloned().unwrap_or_default();
        let active_provider_tag = models.first().and_then(|m| m.provider.clone());
        let focused_model_obj: Option<&AgentModelInfo> = self
            .picker_focused_model
            .as_deref()
            .and_then(|mid| models.iter().find(|m| m.id == mid))
            .or_else(|| {
                if focused_agent == active_agent {
                    current_model.as_deref().and_then(|mid| models.iter().find(|m| m.id == mid))
                } else {
                    None
                }
            })
            .or_else(|| models.iter().find(|m| m.is_default))
            .or_else(|| models.first());
        let focused_model_id = focused_model_obj.map(|m| m.id.clone());

        let mut model_list = div().id("amp-models-scroll").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap_0p5();
        for (idx, m) in models
            .iter()
            .filter(|m| filter_q.is_empty() || m.id.to_ascii_lowercase().contains(&filter_q) || m.display_name.to_ascii_lowercase().contains(&filter_q))
            .enumerate()
        {
            let mid = m.id.clone();
            let mid_hover = m.id.clone();
            let is_orch = m.is_orchestrator;
            let def_t = m.default_thinking.clone();
            let is_focused_m = focused_model_id.as_deref() == Some(m.id.as_str());
            let is_selected = focused_agent == active_agent && current_model.as_deref() == Some(m.id.as_str());
            let ctx_tag = if is_orch {
                match lang {
                    Language::ZhCn => "推理模式".into(),
                    Language::English => "Mode".into(),
                }
            } else {
                m.context_window
                    .map(|w| if w >= 1_000_000 { format!("{}M", w / 1_000_000) } else { format!("{}k", w / 1000) })
                    .unwrap_or_default()
            };
            let has_tiers = is_orch || !m.supported_thinking_levels.is_empty();
            model_list = model_list.child(
                div()
                    .id(SharedString::from(format!("amp-m-{idx}")))
                    .px_2p5()
                    .py_1p5()
                    .rounded_lg()
                    .cursor_pointer()
                    .bg(if is_focused_m || is_selected { rgb(p.active_bg) } else { rgb(p.popover_bg) })
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered && this.picker_focused_model.as_deref() != Some(mid_hover.as_str()) {
                            this.picker_focused_model = Some(mid_hover.clone());
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(a) = focused_agent {
                            if for_side_chat {
                                if this.state.selected_side_chat_agent() != Some(a) {
                                    this.state.select_side_chat_agent(a);
                                }
                            } else if this.state.selected_composer_agent() != Some(a) {
                                this.state.select_composer_agent(a);
                            }
                        }
                        if is_orch {
                            this.picker_focused_model = Some(mid.clone());
                            let _ = this.state.set_antigravity_global_model("orchestrator".into(), None, None, None);
                            cx.notify();
                        } else {
                            if for_side_chat {
                                this.state.select_side_chat_model_and_thinking(mid.clone(), def_t.clone());
                            } else {
                                this.state.select_composer_model_and_thinking(mid.clone(), def_t.clone());
                            }
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(if is_selected || is_focused_m { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                    .text_color(rgb(p.text_primary))
                                    .truncate()
                                    .child(m.display_name.clone()),
                            )
                            .child(div().text_size(px(11.)).text_color(rgb(p.text_secondary)).truncate().child(if is_orch {
                                match lang {
                                    Language::ZhCn => "规划 + 执行双模型编排".into(),
                                    Language::English => "Planner + Executor dual-model".into(),
                                }
                            } else {
                                m.id.clone()
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .flex_shrink_0()
                            .when(!ctx_tag.is_empty(), |el| {
                                el.child(div().text_size(px(11.)).text_color(rgb(p.text_secondary)).child(ctx_tag))
                            })
                            .child(if is_selected {
                                icons::lucide(IconName::Check, 12., p.accent_bg)
                            } else if has_tiers {
                                icons::lucide(IconName::ChevronRight, 12., p.text_secondary)
                            } else {
                                icons::lucide(IconName::Sparkles, 11., p.text_secondary)
                            }),
                    ),
            );
        }

        let model_header = match (focused_agent, active_provider_tag) {
            (Some(a), Some(prov)) if !prov.eq_ignore_ascii_case(a.display_name()) => format!("{} · {prov}", a.display_name()),
            (Some(a), _) => format!("{} · {}", a.display_name(), i18n::text(lang, "composer.model_col")),
            (None, _) => i18n::text(lang, "composer.model_col").to_owned(),
        };

        let col_models = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .px_2p5()
            .border_r_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.text_secondary)).child(model_header))
            .child(Input::new(&self.model_search_input))
            .child(model_list);

        let col_tiers = self.render_model_picker_tiers_col(
            for_side_chat,
            focused_agent,
            active_agent,
            &models,
            focused_model_obj,
            focused_model_id,
            current_model.as_deref(),
            current_thinking.as_deref(),
            p,
            cx,
        );

        div()
            .w(px(636.))
            .h(px(372.))
            .max_h_full()
            .p_3()
            .rounded_2xl()
            .bg(rgb(p.popover_bg))
            .border_1()
            .border_color(rgb(p.border_strong))
            .shadow_lg()
            .flex()
            .child(col_agents)
            .child(col_models)
            .child(col_tiers)
    }
}
