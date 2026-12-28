//! Full v2 Visual Codex Model Catalog Editor (all 15 `CodexModelDto` fields + JSON toggle, `#19`).

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::sync::{default_codex_model, CODEX_EFFORT_OPTIONS};
use crate::i18n::{self, Language};
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    /// Full v2 Visual Codex Model Catalog Editor (all 15 `CodexModelDto` fields + JSON toggle, `#19`).
    pub(in crate::ui) fn render_codex_catalog_workbench(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let json_mode = self.provider_ui.codex_json_mode;
        let header = self.render_codex_catalog_header(p, cx);

        if json_mode {
            return div().flex().flex_col().gap_2().child(header).child(Textarea::new(&self.provider_ui.models_json_input));
        }

        // Visual Model Selector Pills + Add Model (`#13`: clean Default badge, no star symbols)
        let sel_idx = self.provider_ui.codex_selected_model;
        let mut model_pills = div().flex().flex_wrap().items_center().gap_1p5();
        for (idx, m) in self.provider_ui.codex_models.iter().enumerate() {
            let active = idx == sel_idx;
            model_pills = model_pills.child(
                div()
                    .id(SharedString::from(format!("wb-cm-sel-{idx}")))
                    .h(px(28.))
                    .px_2p5()
                    .rounded_lg()
                    .cursor_pointer()
                    .bg(if active { rgb(p.active_bg) } else { rgb(p.secondary_btn_bg) })
                    .border_1()
                    .border_color(if active { rgb(p.border_strong) } else { rgb(p.border) })
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .font_weight(if active { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                    .text_color(rgb(p.text_primary))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.flush_selected_codex_model_inputs(cx);
                        this.provider_ui.codex_selected_model = idx;
                        this.load_selected_codex_model_inputs(window, cx);
                        cx.notify();
                    }))
                    .child(m.slug.clone())
                    .when(m.is_default, |el| {
                        el.child(
                            div()
                                .px_1p5()
                                .py_0p5()
                                .rounded_md()
                                .bg(rgb(p.sidebar_bg))
                                .border_1()
                                .border_color(rgb(p.border))
                                .text_size(px(10.))
                                .text_color(rgb(p.accent_bg))
                                .child(match lang {
                                    Language::ZhCn => "默认",
                                    Language::English => "Default",
                                }),
                        )
                    }),
            );
        }
        model_pills = model_pills.child(
            div()
                .id("wb-cm-add")
                .h(px(28.))
                .px_2p5()
                .rounded_lg()
                .cursor_pointer()
                .bg(rgb(p.secondary_btn_bg))
                .border_1()
                .border_color(rgb(p.secondary_btn_border))
                .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                .flex()
                .items_center()
                .gap_1()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(p.secondary_btn_fg))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.flush_selected_codex_model_inputs(cx);
                    let idx = this.provider_ui.codex_models.len();
                    let slug = format!("custom-model-{}", idx + 1);
                    this.provider_ui.codex_models.push(default_codex_model(&slug, idx == 0));
                    this.provider_ui.codex_selected_model = idx;
                    this.load_selected_codex_model_inputs(window, cx);
                    cx.notify();
                }))
                .child(lucide(IconName::Plus, 12., p.secondary_btn_fg))
                .child(match lang {
                    Language::ZhCn => "添加模型",
                    Language::English => "Add Model",
                }),
        );

        let mut container = div().flex().flex_col().gap_2p5().child(header).child(model_pills);

        if let Some(m) = self.provider_ui.codex_models.get(sel_idx).cloned() {
            let has_text = m.input_modalities.iter().any(|x| x == "text");
            let has_image = m.input_modalities.iter().any(|x| x == "image");
            let par_tools = m.supports_parallel_tool_calls.unwrap_or(true);
            let sup_verb = m.support_verbosity.unwrap_or(false);
            let sup_search = m.supports_search_tool.unwrap_or(false);
            let is_def = m.is_default;

            let field = |label: &str, input: &Entity<gpui_kit::component::input::InputState>| {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().text_size(px(11.)).text_color(rgb(p.text_secondary)).child(label.to_owned()))
                    .child(Input::new(input))
            };

            container = container.child(
                div()
                    .p_3()
                    .rounded_xl()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(if is_def {
                                div()
                                    .h(px(28.))
                                    .px_2p5()
                                    .rounded_lg()
                                    .bg(rgb(p.card_bg))
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.accent_bg))
                                    .child(lucide(IconName::Check, 12., p.accent_bg))
                                    .child(match lang {
                                        Language::ZhCn => "默认模型",
                                        Language::English => "Default Model",
                                    })
                                    .into_any_element()
                            } else {
                                self.secondary_btn(
                                    "wb-cm-set-default",
                                    match lang {
                                        Language::ZhCn => "设为默认",
                                        Language::English => "Set as Default",
                                    },
                                    p,
                                    cx.listener(move |this, _, _, cx| {
                                        for (i, item) in this.provider_ui.codex_models.iter_mut().enumerate() {
                                            item.is_default = i == sel_idx;
                                        }
                                        cx.notify();
                                    }),
                                )
                                .into_any_element()
                            })
                            .child(
                                div()
                                    .id("wb-cm-delete")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.hover_bg)))
                                    .text_xs()
                                    .text_color(rgb(p.status_error))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if sel_idx < this.provider_ui.codex_models.len() {
                                            let was_default = this.provider_ui.codex_models[sel_idx].is_default;
                                            this.provider_ui.codex_models.remove(sel_idx);
                                            if was_default && !this.provider_ui.codex_models.is_empty() && !this.provider_ui.codex_models.iter().any(|m| m.is_default) {
                                                this.provider_ui.codex_models[0].is_default = true;
                                            }
                                            this.provider_ui.codex_selected_model = sel_idx.saturating_sub(1);
                                            this.load_selected_codex_model_inputs(window, cx);
                                            cx.notify();
                                        }
                                    }))
                                    .child(i18n::text(lang, "action.delete")),
                            ),
                    )
                    // Row 1: slug + display_name
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(field("Model Slug", &self.provider_ui.cm_slug_input))
                            .child(field("Display Name", &self.provider_ui.cm_name_input)),
                    )
                    // Row 2: description
                    .child(field("Description", &self.provider_ui.cm_desc_input))
                    // Row 3: context_window + max_context_window + effective_context_window_percent
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(field("Context Window", &self.provider_ui.cm_ctx_input))
                            .child(field("Max Context", &self.provider_ui.cm_max_ctx_input))
                            .child(field("Effective %", &self.provider_ui.cm_eff_pct_input)),
                    )
                    // Row 4: Clickable Reasoning Effort Tier Buttons (`#1`, `#16`)
                    .child({
                        let def_lvl = m.default_reasoning_level.as_deref().unwrap_or("");
                        let mut def_row = div().flex().flex_wrap().gap_1();
                        for &tier in CODEX_EFFORT_OPTIONS {
                            let active = def_lvl.eq_ignore_ascii_case(tier);
                            def_row = def_row.child(self.seg_btn(
                                SharedString::from(format!("wb-cm-def-eff-{tier}")),
                                tier,
                                active,
                                p,
                                cx.listener(move |this, _, _, cx| {
                                    this.flush_selected_codex_model_inputs(cx);
                                    if let Some(cm) = this.provider_ui.codex_models.get_mut(sel_idx) {
                                        cm.default_reasoning_level = Some(tier.to_owned());
                                        if !cm.supported_reasoning_levels.iter().any(|l| l.effort.eq_ignore_ascii_case(tier)) {
                                            cm.supported_reasoning_levels.push(CodexReasoningEffortDto {
                                                effort: tier.to_owned(),
                                                description: tier.to_owned(),
                                            });
                                        }
                                    }
                                    cx.notify();
                                }),
                            ));
                        }

                        let mut sup_row = div().flex().flex_wrap().gap_1();
                        for &tier in CODEX_EFFORT_OPTIONS {
                            let enabled = m.supported_reasoning_levels.iter().any(|l| l.effort.eq_ignore_ascii_case(tier));
                            sup_row = sup_row.child(self.seg_btn(
                                SharedString::from(format!("wb-cm-sup-eff-{tier}")),
                                tier,
                                enabled,
                                p,
                                cx.listener(move |this, _, _, cx| {
                                    this.flush_selected_codex_model_inputs(cx);
                                    if let Some(cm) = this.provider_ui.codex_models.get_mut(sel_idx) {
                                        if let Some(pos) = cm.supported_reasoning_levels.iter().position(|l| l.effort.eq_ignore_ascii_case(tier)) {
                                            cm.supported_reasoning_levels.remove(pos);
                                            if cm.default_reasoning_level.as_deref().is_some_and(|d| d.eq_ignore_ascii_case(tier)) {
                                                cm.default_reasoning_level = cm.supported_reasoning_levels.first().map(|l| l.effort.clone());
                                            }
                                        } else {
                                            cm.supported_reasoning_levels.push(CodexReasoningEffortDto {
                                                effort: tier.to_owned(),
                                                description: tier.to_owned(),
                                            });
                                            if cm.default_reasoning_level.is_none() {
                                                cm.default_reasoning_level = Some(tier.to_owned());
                                            }
                                        }
                                    }
                                    cx.notify();
                                }),
                            ));
                        }

                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().text_size(px(11.)).text_color(rgb(p.text_secondary)).child(match lang {
                                        Language::ZhCn => "默认推理强度 (Default Effort)",
                                        Language::English => "Default Effort",
                                    }))
                                    .child(def_row),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().text_size(px(11.)).text_color(rgb(p.text_secondary)).child(match lang {
                                        Language::ZhCn => "支持的推理档位（点击多选）",
                                        Language::English => "Supported Reasoning Efforts (click to toggle)",
                                    }))
                                    .child(sup_row),
                            )
                    })
                    // Row 5: truncation_mode + truncation_limit + default_verbosity
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(field("Truncation Mode", &self.provider_ui.cm_trunc_mode_input))
                            .child(field("Truncation Limit", &self.provider_ui.cm_trunc_limit_input))
                            .child(field("Default Verbosity", &self.provider_ui.cm_def_verb_input)),
                    )
                    // Row 6: Modalities & Capability Flag Pills
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1p5()
                            .child(self.seg_btn(
                                "wb-cm-mod-text",
                                "Modality: text",
                                has_text,
                                p,
                                cx.listener(move |this, _, _, cx| {
                                    this.flush_selected_codex_model_inputs(cx);
                                    if let Some(cm) = this.provider_ui.codex_models.get_mut(sel_idx) {
                                        if let Some(pos) = cm.input_modalities.iter().position(|x| x == "text") {
                                            cm.input_modalities.remove(pos);
                                        } else {
                                            cm.input_modalities.push("text".into());
                                        }
                                    }
                                    cx.notify();
                                }),
                            ))
                            .child(self.seg_btn(
                                "wb-cm-mod-img",
                                "Modality: image",
                                has_image,
                                p,
                                cx.listener(move |this, _, _, cx| {
                                    this.flush_selected_codex_model_inputs(cx);
                                    if let Some(cm) = this.provider_ui.codex_models.get_mut(sel_idx) {
                                        if let Some(pos) = cm.input_modalities.iter().position(|x| x == "image") {
                                            cm.input_modalities.remove(pos);
                                        } else {
                                            cm.input_modalities.push("image".into());
                                        }
                                    }
                                    cx.notify();
                                }),
                            ))
                            .child(self.seg_btn(
                                "wb-cm-par-tools",
                                "Parallel Tool Calls",
                                par_tools,
                                p,
                                cx.listener(move |this, _, _, cx| {
                                    this.flush_selected_codex_model_inputs(cx);
                                    if let Some(cm) = this.provider_ui.codex_models.get_mut(sel_idx) {
                                        cm.supports_parallel_tool_calls = Some(!par_tools);
                                    }
                                    cx.notify();
                                }),
                            ))
                            .child(self.seg_btn(
                                "wb-cm-verbosity",
                                "Support Verbosity",
                                sup_verb,
                                p,
                                cx.listener(move |this, _, _, cx| {
                                    this.flush_selected_codex_model_inputs(cx);
                                    if let Some(cm) = this.provider_ui.codex_models.get_mut(sel_idx) {
                                        cm.support_verbosity = Some(!sup_verb);
                                    }
                                    cx.notify();
                                }),
                            ))
                            .child(self.seg_btn(
                                "wb-cm-search",
                                "Web Search Tool",
                                sup_search,
                                p,
                                cx.listener(move |this, _, _, cx| {
                                    this.flush_selected_codex_model_inputs(cx);
                                    if let Some(cm) = this.provider_ui.codex_models.get_mut(sel_idx) {
                                        cm.supports_search_tool = Some(!sup_search);
                                    }
                                    cx.notify();
                                }),
                            )),
                    ),
            );
        }

        container
    }
}
