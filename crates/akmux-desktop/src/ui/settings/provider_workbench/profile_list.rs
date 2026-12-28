//! Provider Workbench top full-width Profiles selector card with draft entry and inline `Use` button (`#9`, `#16`).

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::state::ToastLevel;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(in crate::ui) fn render_provider_profile_list_col(&self, agent: AgentKind, snap: &AgentProviderSnapshot, p: NeutralPalette, cx: &mut Context<Self>) -> Div
    {
        let lang = self.state.language;
        let selected_id = self.provider_ui.selected_profile_id.as_deref();

        let new_btn = div()
            .id("wb-new-profile")
            .h_8()
            .px_3()
            .rounded_lg()
            .cursor_pointer()
            .flex_shrink_0()
            .bg(rgb(p.secondary_btn_bg))
            .border_1()
            .border_color(rgb(p.secondary_btn_border))
            .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
            .flex()
            .items_center()
            .justify_center()
            .gap_1p5()
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(p.secondary_btn_fg))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.start_new_profile_in_workbench(agent, window, cx);
                cx.notify();
            }))
            .child(lucide(IconName::Plus, 13., p.secondary_btn_fg))
            .child(i18n::text(lang, "action.create"));

        let mut cards_row = div().flex().flex_wrap().gap_2();

        // Visible draft card immediately when "新建" is clicked (`#16`)
        if self.provider_ui.creating_new {
            let draft_name = self.provider_ui.name_input.read(cx).value().trim().to_owned();
            let draft_label = if draft_name.is_empty() {
                match lang {
                    Language::ZhCn => "新建配置（未保存）",
                    Language::English => "New Profile (Draft)",
                }
                .to_owned()
            } else {
                draft_name
            };
            cards_row = cards_row.child(
                div()
                    .w(px(276.))
                    .px_3()
                    .py_2p5()
                    .rounded_xl()
                    .bg(rgb(p.active_bg))
                    .border_1()
                    .border_color(rgb(p.accent_bg))
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text_primary))
                            .truncate()
                            .child(draft_label),
                    )
                    .child(div().text_size(px(11.)).text_color(rgb(p.accent_bg)).child(match lang {
                        Language::ZhCn => "草稿 · 请在下方编辑区填写并保存",
                        Language::English => "Draft · Complete details in editor below",
                    })),
            );
        }

        for (idx, prof) in snap.profiles.iter().enumerate() {
            let is_active = snap.active_profile_id.as_deref() == Some(prof.id.as_str());
            let is_selected = !self.provider_ui.creating_new && selected_id == Some(prof.id.as_str());
            let prof_click = prof.clone();
            let prof_use_id = prof.id.clone();
            let mode_str = match prof.mode {
                ProviderMode::Official => i18n::text(lang, "set.prov.official_mode"),
                ProviderMode::ThirdParty => i18n::text(lang, "set.prov.third_party"),
            };
            cards_row = cards_row.child(
                div()
                    .id(SharedString::from(format!("wb-prof-item-{idx}")))
                    .w(px(276.))
                    .px_3()
                    .py_2p5()
                    .rounded_xl()
                    .cursor_pointer()
                    .bg(if is_selected { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
                    .border_1()
                    .border_color(if is_selected { rgb(p.accent_bg) } else { rgb(p.border) })
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.provider_ui.creating_new = false;
                        this.provider_ui.editor_loaded_key = format!("{}:{}:{}", this.state.settings_provider_host_id, agent.key(), prof_click.id);
                        this.load_profile_into_workbench_inputs(&prof_click, window, cx);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.text_primary))
                                    .truncate()
                                    .child(prof.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_secondary))
                                    .truncate()
                                    .child(format!("{mode_str}{}", if prof.has_saved_secret { " · key" } else { "" })),
                            ),
                    )
                    .child(if is_active {
                        div()
                            .h(px(24.))
                            .px_2()
                            .rounded_md()
                            .flex_shrink_0()
                            .bg(rgb(p.card_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap_1()
                            .text_size(px(11.))
                            .text_color(rgb(p.status_ok))
                            .child(div().w(px(5.)).h(px(5.)).rounded_full().bg(rgb(p.status_ok)))
                            .child(match lang {
                                Language::ZhCn => "使用中",
                                Language::English => "Active",
                            })
                            .into_any_element()
                    } else {
                        div()
                            .id(SharedString::from(format!("wb-prof-use-{idx}")))
                            .h(px(24.))
                            .px_2()
                            .rounded_md()
                            .flex_shrink_0()
                            .cursor_pointer()
                            .bg(rgb(p.secondary_btn_bg))
                            .border_1()
                            .border_color(rgb(p.secondary_btn_border))
                            .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.secondary_btn_fg))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                match this.state.preview_provider_apply(agent, &prof_use_id, None) {
                                    Ok(prev) if matches!(prev.sync, ProviderSyncStateDto::ExternalManagedConflict { .. }) => {
                                        this.provider_ui.selected_profile_id = Some(prof_use_id.clone());
                                        this.provider_ui.workbench_tab = 1;
                                        this.state.push_toast(
                                            ToastLevel::Warning,
                                            match this.state.language {
                                                Language::ZhCn => "检测到外部配置冲突，请在「预览与应用」确认覆盖",
                                                Language::English => "External config conflict detected — confirm in Preview & Apply",
                                            },
                                        );
                                    }
                                    Ok(_) => {
                                        if this.state.apply_provider_profile(agent, &prof_use_id, false, None).is_ok() {
                                            let msg = i18n::text(this.state.language, "toast.provider_applied").to_owned();
                                            this.state.push_toast(ToastLevel::Success, msg);
                                        }
                                    }
                                    Err(_) => {}
                                }
                                cx.notify();
                            }))
                            .child(match lang {
                                Language::ZhCn => "使用",
                                Language::English => "Use",
                            })
                            .into_any_element()
                    }),
            );
        }

        div()
            .w_full()
            .p_4()
            .rounded_2xl()
            .bg(rgb(p.card_bg))
            .border_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.text_primary)).child(format!(
                        "{} ({})",
                        i18n::text(lang, "set.prov.profiles"),
                        snap.profiles.len()
                    )))
                    .child(new_btn),
            )
            .child(cards_row)
    }
}
