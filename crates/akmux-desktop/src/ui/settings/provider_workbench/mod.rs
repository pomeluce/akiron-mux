//! Full v2-style Inline Provider Workbench (`#19`):
//! - Split two-column layout: Profile List (`profile_list.rs`) + Full Inline Profile Editor (below)
//! - State sync, input flush/load & persistence (`sync.rs`)
//! - Full 15-field Visual Codex Model Catalog Editor (`codex_editor.rs`)
//! - Antigravity wire protocol & Structured Pi Model Editor (`pi_agy_editor.rs`).

mod codex_editor;
mod pi_agy_editor;
mod profile_list;
mod sync;

use akmux_protocol::*;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::theme::NeutralPalette;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_provider_profiles_workbench(&self, agent: AgentKind, snap: &AgentProviderSnapshot, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let list_col = self.render_provider_profile_list_col(agent, snap, p, cx);

        // ---- Bottom Full-Width Card: Complete Inline v2 Profile Editor (`#9`, `#19`) ----
        let mode = self.provider_ui.editor_mode;
        let has_saved_key = self.provider_ui.editor_has_saved_secret;
        let editing_id = self.provider_ui.selected_profile_id.clone();

        let mut editor = div()
            .w_full()
            .min_w_0()
            .p_4()
            .rounded_2xl()
            .bg(rgb(p.card_bg))
            .border_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_col()
            .gap_3p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text_primary))
                            .child(match (lang, editing_id.is_some()) {
                                (Language::ZhCn, true) => "编辑供应商配置",
                                (Language::ZhCn, false) => "新建供应商配置",
                                (Language::English, true) => "Edit Provider Profile",
                                (Language::English, false) => "New Provider Profile",
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_1()
                            .child(self.seg_btn(
                                "wb-mode-off",
                                i18n::text(lang, "set.prov.official_mode"),
                                mode == ProviderMode::Official,
                                p,
                                cx.listener(|t, _, _, cx| {
                                    t.provider_ui.editor_mode = ProviderMode::Official;
                                    cx.notify();
                                }),
                            ))
                            .child(self.seg_btn(
                                "wb-mode-3p",
                                i18n::text(lang, "set.prov.third_party"),
                                mode == ProviderMode::ThirdParty,
                                p,
                                cx.listener(|t, _, _, cx| {
                                    t.provider_ui.editor_mode = ProviderMode::ThirdParty;
                                    cx.notify();
                                }),
                            )),
                    ),
            );
        if mode == ProviderMode::ThirdParty {
            // Balanced 2-column row: Profile Name + Base URL, followed by API Key
            editor = editor
                .child(
                    div()
                        .flex()
                        .gap_3()
                        .child(
                            div()
                                .w(px(260.))
                                .flex_shrink_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                                    Language::ZhCn => "方案名称",
                                    Language::English => "Profile Name",
                                }))
                                .child(Input::new(&self.provider_ui.name_input)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().text_xs().text_color(rgb(p.text_secondary)).child("Base URL"))
                                .child(Input::new(&self.provider_ui.url_input)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(div().text_xs().text_color(rgb(p.text_secondary)).child("API Key"))
                                .when(has_saved_key, |el| {
                                    el.child(div().text_size(px(11.)).text_color(rgb(p.status_ok)).child(i18n::text(lang, "set.prov.secret_saved")))
                                }),
                        )
                        .child(div().flex().gap_2().child(div().flex_1().child(Input::new(&self.provider_ui.secret_input))).when_some(
                            editing_id.clone().filter(|_| has_saved_key),
                            |el, pid_clr| {
                                el.child(self.secondary_btn(
                                    "wb-clear-secret",
                                    match lang {
                                        Language::ZhCn => "清除密钥",
                                        Language::English => "Clear Key",
                                    },
                                    p,
                                    cx.listener(move |this, _, window, cx| {
                                        if this.state.clear_provider_secret(agent, &pid_clr).is_ok() {
                                            this.provider_ui.editor_has_saved_secret = false;
                                            this.provider_ui.secret_input.update(cx, |i, cx| i.set_value("", window, cx));
                                        }
                                        cx.notify();
                                    }),
                                ))
                            },
                        )),
                );

            // Agent-specific configuration blocks
            match agent {
                AgentKind::Antigravity => {
                    editor = editor.child(self.render_antigravity_wire_section(p, cx));
                }
                AgentKind::Codex => {
                    editor = editor.child(self.setting_divider(p)).child(self.render_codex_catalog_workbench(p, cx));
                }
                AgentKind::Pi => {
                    editor = editor
                        .child(self.render_pi_provider_section(p))
                        .child(self.setting_divider(p))
                        .child(self.render_pi_models_workbench(p, cx));
                }
            }
        } else {
            editor = editor
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                            Language::ZhCn => "方案名称",
                            Language::English => "Profile Name",
                        }))
                        .child(Input::new(&self.provider_ui.name_input)),
                )
                .child(
                    div()
                        .p_3()
                        .rounded_xl()
                        .bg(rgb(p.sidebar_bg))
                        .border_1()
                        .border_color(rgb(p.border))
                        .text_xs()
                        .text_color(rgb(p.text_secondary))
                        .child(match lang {
                            Language::ZhCn => "官方直连模式将移除第三方中转配置，恢复使用官方 CLI 登录态与官方默认模型目录。",
                            Language::English => "Official mode removes third-party relay overrides and uses native CLI login and official model catalogs.",
                        }),
                );
        }

        // Action footer (`Save`, `Save & Preview Apply`, `Delete`)
        let del_name = self.provider_ui.name_input.read(cx).value().to_string();
        editor = editor.child(self.setting_divider(p)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(div().when_some(editing_id, |el, pid_del| {
                    el.child(
                        div()
                            .id("wb-btn-delete-prof")
                            .h(px(30.))
                            .px_3()
                            .rounded_lg()
                            .cursor_pointer()
                            .bg(rgb(p.secondary_btn_bg))
                            .border_1()
                            .border_color(rgb(p.secondary_btn_border))
                            .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .text_color(rgb(p.status_error))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.active_overlay = ActiveOverlay::ConfirmDeleteProviderProfile {
                                    agent,
                                    profile_id: pid_del.clone(),
                                    name: del_name.clone(),
                                };
                                cx.notify();
                            }))
                            .child(i18n::text(lang, "action.delete")),
                    )
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(self.secondary_btn(
                            "wb-btn-save-prof",
                            i18n::text(lang, "action.save"),
                            p,
                            cx.listener(move |this, _, window, cx| {
                                this.save_workbench_profile(agent, false, false, window, cx);
                                cx.notify();
                            }),
                        ))
                        .child(self.primary_btn(
                            "wb-btn-save-apply-prof",
                            match lang {
                                Language::ZhCn => "保存并预览应用",
                                Language::English => "Save & Preview Apply",
                            },
                            p,
                            cx.listener(move |this, _, window, cx| {
                                this.save_workbench_profile(agent, true, true, window, cx);
                                cx.notify();
                            }),
                        )),
                ),
        );

        div().flex().flex_col().gap_4().child(list_col).child(editor)
    }

    pub(in crate::ui) fn render_codex_catalog_header(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Div
    {
        let lang = self.state.language;
        let json_mode = self.provider_ui.codex_json_mode;

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.text_primary)).child(match lang {
                Language::ZhCn => format!("Codex 自定义模型目录 ({})", self.provider_ui.codex_models.len()),
                Language::English => format!("Codex Model Catalog ({})", self.provider_ui.codex_models.len()),
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(self.seg_btn(
                        "wb-cm-visual",
                        match lang {
                            Language::ZhCn => "可视化编辑",
                            Language::English => "Visual",
                        },
                        !json_mode,
                        p,
                        cx.listener(|this, _, window, cx| {
                            if this.provider_ui.codex_json_mode {
                                let raw = this.provider_ui.models_json_input.read(cx).value().to_string();
                                if let Ok(parsed) = serde_json::from_str::<Vec<CodexModelDto>>(raw.trim()) {
                                    this.provider_ui.codex_models = parsed;
                                    this.provider_ui.codex_selected_model = 0;
                                }
                                this.provider_ui.codex_json_mode = false;
                                this.load_selected_codex_model_inputs(window, cx);
                                cx.notify();
                            }
                        }),
                    ))
                    .child(self.seg_btn(
                        "wb-cm-json",
                        "JSON",
                        json_mode,
                        p,
                        cx.listener(|this, _, window, cx| {
                            if !this.provider_ui.codex_json_mode {
                                this.flush_selected_codex_model_inputs(cx);
                                let json = serde_json::to_string_pretty(&this.provider_ui.codex_models).unwrap_or_else(|_| "[]".into());
                                this.provider_ui.models_json_input.update(cx, |i, cx| i.set_value(json, window, cx));
                                this.provider_ui.codex_json_mode = true;
                                cx.notify();
                            }
                        }),
                    )),
            )
    }
}
