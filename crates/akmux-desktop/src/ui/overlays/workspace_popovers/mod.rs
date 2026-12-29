//! Workspace anchored popovers & dialogs (`D3`, `D7`, `D10`, `D14`, `D15`):
//! - 3-column cascading upward `Agent × Model × Tier` popover (`model_picker.rs` + tier column below)
//! - Downward `ThreadTitleMenu` & Group/Project/Thread menus (`menus.rs`)
//! - Upward `ComposerAttachMenu`, `ComposerProjectPicker`, `ComposerWorktreePicker`, `ComposerPermissionPicker` (`composer_pickers.rs`)
//! - `HostPicker`, `SearchPalette`, `EditProjectAliasModal`, `EditProjectHookModal` (`host_search.rs`)
//! - Built-in Browser Extensions & More menus (`browser_menus.rs`).

mod browser_menus;
mod composer_pickers;
mod host_search;
mod menus;
mod model_picker;
mod thread_menus;

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::theme::NeutralPalette;
use crate::ui::{icons, ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    /// Column 3 (`210px`) of the cascading `Agent × Model × Tier` picker:
    /// renders either Antigravity's Orchestrator Planner/Executor selector (`#2`) or model reasoning tiers (`#1`, `#4`).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui) fn render_model_picker_tiers_col(
        &self,
        for_side_chat: bool,
        focused_agent: Option<AgentKind>,
        active_agent: Option<AgentKind>,
        models: &[AgentModelInfo],
        focused_model_obj: Option<&AgentModelInfo>,
        focused_model_id: Option<String>,
        current_model: Option<&str>,
        current_thinking: Option<&str>,
        p: NeutralPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement
    {
        let lang = self.state.language;
        let focused_is_orchestrator = focused_model_obj.is_some_and(|m| m.is_orchestrator);

        let tier_label_of = |lvl: &str| -> String {
            match (lvl.to_ascii_lowercase().as_str(), lang) {
                ("off", Language::ZhCn) => "关闭 (Off)".into(),
                ("minimal", Language::ZhCn) => "极简 (Minimal)".into(),
                ("low", Language::ZhCn) => "低 (Low)".into(),
                ("medium", Language::ZhCn) => "中 (Medium)".into(),
                ("high", Language::ZhCn) => "高 (High)".into(),
                ("xhigh", Language::ZhCn) => "超高 (XHigh)".into(),
                ("max", Language::ZhCn) => "极限 (Max)".into(),
                ("ultra", Language::ZhCn) => "究极 (Ultra)".into(),
                ("persistent", Language::ZhCn) => "持久 (Persistent)".into(),
                ("persistent", Language::English) => "Persistent".into(),
                ("ultra", Language::English) => "Ultra".into(),
                ("max", Language::English) => "Max".into(),
                ("xhigh", Language::English) => "XHigh".into(),
                _ => lvl.to_owned(),
            }
        };

        if focused_is_orchestrator {
            let slot = self.picker_orchestrator_slot; // 0 = Planner, 1 = Executor
            let cur_orch = self.state.agy_model_config.orchestrator.as_ref();
            let cur_planner = cur_orch
                .map(|o| o.planner.as_str())
                .or_else(|| focused_model_obj.and_then(|m| m.orchestrator_planner.as_deref()))
                .unwrap_or("");
            let cur_executor = cur_orch
                .map(|o| o.executor.as_str())
                .or_else(|| focused_model_obj.and_then(|m| m.orchestrator_executor.as_deref()))
                .unwrap_or("");
            let active_native = if slot == 0 { cur_planner } else { cur_executor };

            let mut orch_models_col = div().id("amp-orch-scroll").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap_2();
            for (midx, cand) in models.iter().filter(|m| !m.is_orchestrator).enumerate() {
                let mut tier_chips = div().flex().flex_wrap().gap_1();
                if cand.supported_thinking_levels.is_empty() {
                    let nat = cand.id.clone();
                    let is_sel = active_native.eq_ignore_ascii_case(&nat);
                    tier_chips = tier_chips.child(
                        div()
                            .id(SharedString::from(format!("orch-m-{midx}-def")))
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(if is_sel { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
                            .border_1()
                            .border_color(if is_sel { rgb(p.accent_bg) } else { rgb(p.border) })
                            .text_size(px(11.))
                            .text_color(rgb(p.text_primary))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if for_side_chat {
                                    this.state.select_side_chat_agent(AgentKind::Antigravity);
                                } else if this.state.selected_composer_agent() != Some(AgentKind::Antigravity) {
                                    this.state.select_composer_agent(AgentKind::Antigravity);
                                }
                                let (pl, ex) = if slot == 0 { (Some(nat.clone()), None) } else { (None, Some(nat.clone())) };
                                let _ = this.state.set_antigravity_global_model("orchestrator".into(), None, pl, ex);
                                cx.notify();
                            }))
                            .child("Default"),
                    );
                } else {
                    for (tidx, lv) in cand.supported_thinking_levels.iter().enumerate() {
                        let nat = cand.thinking_model_ids.get(lv).cloned().unwrap_or_else(|| format!("{}-{lv}", cand.id));
                        let is_sel = active_native.eq_ignore_ascii_case(&nat);
                        let short_lv = match lv.as_str() {
                            "low" => "Low",
                            "medium" => "Med",
                            "high" => "High",
                            "xhigh" => "XHigh",
                            "max" => "Max",
                            "ultra" => "Ultra",
                            other => other,
                        };
                        tier_chips = tier_chips.child(
                            div()
                                .id(SharedString::from(format!("orch-m-{midx}-t-{tidx}")))
                                .px_1p5()
                                .py_0p5()
                                .rounded_md()
                                .cursor_pointer()
                                .bg(if is_sel { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
                                .border_1()
                                .border_color(if is_sel { rgb(p.accent_bg) } else { rgb(p.border) })
                                .hover(|s| s.bg(rgb(p.hover_bg)))
                                .text_size(px(10.5))
                                .font_weight(if is_sel { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                .text_color(rgb(p.text_primary))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if for_side_chat {
                                        this.state.select_side_chat_agent(AgentKind::Antigravity);
                                    } else if this.state.selected_composer_agent() != Some(AgentKind::Antigravity) {
                                        this.state.select_composer_agent(AgentKind::Antigravity);
                                    }
                                    let (pl, ex) = if slot == 0 { (Some(nat.clone()), None) } else { (None, Some(nat.clone())) };
                                    let _ = this.state.set_antigravity_global_model("orchestrator".into(), None, pl, ex);
                                    cx.notify();
                                }))
                                .child(short_lv.to_owned()),
                        );
                    }
                }
                orch_models_col = orch_models_col.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.text_primary))
                                .truncate()
                                .child(cand.display_name.clone()),
                        )
                        .child(tier_chips),
                );
            }

            div()
                .w(px(210.))
                .h_full()
                .pl_2p5()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .p_0p5()
                        .rounded_lg()
                        .bg(rgb(p.sidebar_bg))
                        .border_1()
                        .border_color(rgb(p.border))
                        .flex()
                        .gap_1()
                        .child(
                            div()
                                .id("orch-slot-planner")
                                .flex_1()
                                .h(px(24.))
                                .rounded_md()
                                .cursor_pointer()
                                .bg(if slot == 0 { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
                                .text_size(px(11.))
                                .font_weight(if slot == 0 { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                .text_color(rgb(p.text_primary))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.picker_orchestrator_slot = 0;
                                    cx.notify();
                                }))
                                .child(match lang {
                                    Language::ZhCn => "推理 (Planner)",
                                    Language::English => "Planner",
                                }),
                        )
                        .child(
                            div()
                                .id("orch-slot-executor")
                                .flex_1()
                                .h(px(24.))
                                .rounded_md()
                                .cursor_pointer()
                                .bg(if slot == 1 { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
                                .text_size(px(11.))
                                .font_weight(if slot == 1 { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                .text_color(rgb(p.text_primary))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.picker_orchestrator_slot = 1;
                                    cx.notify();
                                }))
                                .child(match lang {
                                    Language::ZhCn => "执行 (Executor)",
                                    Language::English => "Executor",
                                }),
                        ),
                )
                .child(div().px_1().text_size(px(10.5)).text_color(rgb(p.text_secondary)).truncate().child(format!(
                    "{}: {}",
                    if slot == 0 { "Planner" } else { "Executor" },
                    if active_native.is_empty() { "-" } else { active_native }
                )))
                .child(orch_models_col)
                .into_any_element()
        } else {
            let thinking_levels: Vec<String> = focused_model_obj.map(|m| m.supported_thinking_levels.clone()).unwrap_or_default();
            let default_tier = focused_model_obj.and_then(|m| m.default_thinking.clone());
            let mut tier_list = div().id("amp-tiers-scroll").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap_0p5();
            if thinking_levels.is_empty() {
                tier_list = tier_list.child(div().px_2().py_3().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                    Language::ZhCn => "标准推理档位",
                    Language::English => "Standard tier",
                }));
            } else {
                for (tidx, lvl) in thinking_levels.iter().enumerate() {
                    let l_clone = lvl.clone();
                    let fm_click = focused_model_id.clone();
                    let is_active_tier =
                        focused_agent == active_agent && current_model == focused_model_id.as_deref() && current_thinking.or(default_tier.as_deref()) == Some(lvl.as_str());
                    tier_list = tier_list.child(
                        div()
                            .id(SharedString::from(format!("amp-th-{tidx}")))
                            .px_2p5()
                            .py_1p5()
                            .rounded_lg()
                            .cursor_pointer()
                            .bg(if is_active_tier { rgb(p.active_bg) } else { rgb(p.popover_bg) })
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1p5()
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
                                if let Some(mid) = &fm_click {
                                    if for_side_chat {
                                        this.state.select_side_chat_model_and_thinking(mid.clone(), Some(l_clone.clone()));
                                    } else {
                                        this.state.select_composer_model_and_thinking(mid.clone(), Some(l_clone.clone()));
                                    }
                                } else if !for_side_chat {
                                    this.state.select_composer_thinking(Some(l_clone.clone()));
                                }
                                this.active_overlay = ActiveOverlay::None;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(if is_active_tier { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                    .text_color(rgb(p.text_primary))
                                    .truncate()
                                    .child(tier_label_of(lvl)),
                            )
                            .when(is_active_tier, |el| el.child(icons::lucide(IconName::Check, 12., p.accent_bg))),
                    );
                }
            }
            div()
                .w(px(210.))
                .h_full()
                .pl_2p5()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text_secondary))
                        .child(i18n::text(lang, "composer.thinking_label")),
                )
                .child(tier_list)
                .into_any_element()
        }
    }
}
