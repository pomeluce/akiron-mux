//! Antigravity wire protocol selector and Structured Pi Agent Models Workbench (`#19`).

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::*;

use crate::i18n::Language;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(in crate::ui) fn render_antigravity_wire_section(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Div
    {
        let lang = self.state.language;
        let wire = self.provider_ui.editor_wire;

        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                Language::ZhCn => "网关协议 (Wire Protocol)",
                Language::English => "Wire Protocol",
            }))
            .child(
                div()
                    .flex()
                    .gap_1p5()
                    .child(self.seg_btn(
                        "wb-wp-genai",
                        "GenAI (Google Native)",
                        wire == WireProtocol::Genai,
                        p,
                        cx.listener(|t, _, _, cx| {
                            t.provider_ui.editor_wire = WireProtocol::Genai;
                            cx.notify();
                        }),
                    ))
                    .child(self.seg_btn(
                        "wb-wp-openai",
                        "OpenAI Compatible",
                        wire == WireProtocol::Openai,
                        p,
                        cx.listener(|t, _, _, cx| {
                            t.provider_ui.editor_wire = WireProtocol::Openai;
                            cx.notify();
                        }),
                    )),
            )
    }

    pub(in crate::ui) fn render_pi_provider_section(&self, p: NeutralPalette) -> Div
    {
        div()
            .flex()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child("Provider ID"))
                    .child(Input::new(&self.provider_ui.pi_provider_id_input)),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child("API Protocol"))
                    .child(Input::new(&self.provider_ui.pi_api_input)),
            )
    }

    /// Structured Pi Agent Models Workbench with Visual list + JSON editor toggle (`#19`).
    pub(in crate::ui) fn render_pi_models_workbench(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let json_mode = self.provider_ui.codex_json_mode;

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_primary))
                    .child(format!("Pi Models ({})", self.provider_ui.pi_models.len())),
            )
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(self.seg_btn(
                        "wb-pi-vis",
                        match lang {
                            Language::ZhCn => "列表",
                            Language::English => "List",
                        },
                        !json_mode,
                        p,
                        cx.listener(|this, _, _, cx| {
                            if this.provider_ui.codex_json_mode {
                                let raw = this.provider_ui.models_json_input.read(cx).value().to_string();
                                if let Ok(parsed) = serde_json::from_str::<Vec<PiModelDto>>(raw.trim()) {
                                    this.provider_ui.pi_models = parsed;
                                }
                                this.provider_ui.codex_json_mode = false;
                                cx.notify();
                            }
                        }),
                    ))
                    .child(self.seg_btn(
                        "wb-pi-json",
                        "JSON",
                        json_mode,
                        p,
                        cx.listener(|this, _, window, cx| {
                            if !this.provider_ui.codex_json_mode {
                                let json = serde_json::to_string_pretty(&this.provider_ui.pi_models).unwrap_or_else(|_| "[]".into());
                                this.provider_ui.models_json_input.update(cx, |i, cx| i.set_value(json, window, cx));
                                this.provider_ui.codex_json_mode = true;
                                cx.notify();
                            }
                        }),
                    )),
            );

        if json_mode {
            return div().flex().flex_col().gap_2().child(header).child(Textarea::new(&self.provider_ui.models_json_input));
        }

        let mut list = div().flex().flex_col().gap_1p5();
        for (idx, m) in self.provider_ui.pi_models.iter().enumerate() {
            let reason = m.reasoning;
            list = list.child(
                div()
                    .px_2p5()
                    .py_1p5()
                    .rounded_lg()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .text_xs()
                    .child(div().flex_1().min_w_0().truncate().text_color(rgb(p.text_primary)).child(format!(
                        "{} · ctx {} · max {}",
                        m.id,
                        m.context_window.unwrap_or(200_000),
                        m.max_tokens.unwrap_or(16_384)
                    )))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(self.seg_btn(
                                SharedString::from(format!("wb-pi-rsn-{idx}")),
                                "Reasoning",
                                reason,
                                p,
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(item) = this.provider_ui.pi_models.get_mut(idx) {
                                        item.reasoning = !reason;
                                    }
                                    cx.notify();
                                }),
                            ))
                            .child(
                                div()
                                    .id(SharedString::from(format!("wb-pi-del-{idx}")))
                                    .p_1()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if idx < this.provider_ui.pi_models.len() {
                                            this.provider_ui.pi_models.remove(idx);
                                            cx.notify();
                                        }
                                    }))
                                    .child(lucide(IconName::Trash, 12., p.status_error)),
                            ),
                    ),
            );
        }

        div().flex().flex_col().gap_2().child(header).child(list).child(
            div().flex().child(
                div()
                    .id("wb-pi-add")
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
                    .on_click(cx.listener(|this, _, _, cx| {
                        let n = this.provider_ui.pi_models.len() + 1;
                        this.provider_ui.pi_models.push(PiModelDto {
                            id: format!("custom-model-{n}"),
                            name: Some(format!("Custom Model {n}")),
                            api: None,
                            reasoning: true,
                            context_window: Some(200_000),
                            max_tokens: Some(16_384),
                        });
                        cx.notify();
                    }))
                    .child(lucide(IconName::Plus, 13., p.secondary_btn_fg))
                    .child(match lang {
                        Language::ZhCn => "添加 Pi 模型",
                        Language::English => "Add Pi Model",
                    }),
            ),
        )
    }
}
