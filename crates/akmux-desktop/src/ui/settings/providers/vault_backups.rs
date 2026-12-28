//! Settings → Models & Providers: Preview & Apply, Encrypted Backups, and Native CLI Import tabs (`#19`).

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::state::ToastLevel;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_provider_preview_tab(&self, agent: AgentKind, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let force = self.provider_ui.apply_force_override;
        let Some(prev) = self.state.pending_apply_preview.clone().filter(|pr| pr.agent == agent) else {
            return self.settings_card(p).child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                        Language::ZhCn => "请先在「配置」页选择一个配置方案，或点击右侧按钮生成应用预览。",
                        Language::English => "Select a profile in Profiles or generate an apply preview.",
                    }))
                    .child(self.secondary_btn(
                        "btn-wb-gen-preview",
                        match lang {
                            Language::ZhCn => "生成预览",
                            Language::English => "Generate Preview",
                        },
                        p,
                        cx.listener(move |this, _, _, cx| {
                            if let Some(pid) = this.provider_ui.selected_profile_id.clone().or_else(|| {
                                this.state
                                    .provider_snapshots
                                    .iter()
                                    .find(|s| s.agent == agent)
                                    .and_then(|s| s.active_profile_id.clone().or_else(|| s.profiles.first().map(|pr| pr.id.clone())))
                            }) {
                                let raw_k = this.provider_ui.secret_input.read(cx).value().trim().to_owned();
                                let transient = if !raw_k.is_empty() && !raw_k.contains('•') {
                                    Some(TransientSecretPayload { value: raw_k })
                                } else {
                                    None
                                };
                                let _ = this.state.preview_provider_apply(agent, &pid, transient);
                            }
                            cx.notify();
                        }),
                    )),
            );
        };

        let conflict = matches!(prev.sync, ProviderSyncStateDto::ExternalManagedConflict { .. });
        let can_apply = !conflict || force;
        let pid = prev.profile_id.clone();

        let mut card = self
            .settings_card(p)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.text_primary)).child(format!(
                        "{} — {}",
                        i18n::text(lang, "modal.apply_preview"),
                        agent.display_name()
                    )))
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::provider_sync_label(lang, &prev.sync))),
            )
            .child(self.setting_divider(p));

        if !prev.files.is_empty() {
            let mut fcol = div().flex().flex_col().gap_1();
            for f in &prev.files {
                fcol = fcol.child(
                    div()
                        .px_2p5()
                        .py_1()
                        .rounded_md()
                        .bg(rgb(p.sidebar_bg))
                        .text_xs()
                        .text_color(rgb(p.text_primary))
                        .child(format!("[{}] {} ({})", f.action, f.native_path, f.logical_name)),
                );
            }
            card = card.child(fcol);
        }

        if !prev.managed_changes.is_empty() {
            let mut ccol = div().flex().flex_col().gap_1();
            for c in &prev.managed_changes {
                ccol = ccol.child(
                    div()
                        .px_2p5()
                        .py_1()
                        .rounded_md()
                        .bg(rgb(p.sidebar_bg))
                        .text_xs()
                        .text_color(rgb(p.text_secondary))
                        .child(format!("{}: {}  →  {}", c.field, c.current, c.desired)),
                );
            }
            card = card.child(ccol);
        }

        for s in &prev.secret_changes {
            card = card.child(div().text_xs().text_color(rgb(p.text_secondary)).child(format!(
                "Secret {}: {} → {}",
                s.field,
                if s.current_present { "present" } else { "missing" },
                if s.desired_present { "present" } else { "missing" }
            )));
        }

        for w in &prev.warnings {
            card = card.child(
                div()
                    .p_2()
                    .rounded_md()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.status_warn))
                    .text_xs()
                    .text_color(rgb(p.status_warn))
                    .child(w.clone()),
            );
        }

        if conflict {
            card = card.child(
                div()
                    .id("wb-force-override")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .text_color(rgb(p.status_warn))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.provider_ui.apply_force_override = !this.provider_ui.apply_force_override;
                        cx.notify();
                    }))
                    .child(lucide(if force { IconName::SquareCheck } else { IconName::Square }, 14., p.status_warn))
                    .child(match lang {
                        Language::ZhCn => "强制覆盖被外部修改的受管配置字段",
                        Language::English => "Force overwrite externally modified managed fields",
                    }),
            );
        }

        card.child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(self.secondary_btn(
                    "wb-preview-refresh",
                    i18n::text(lang, "set.skill.rescan"),
                    p,
                    cx.listener(move |this, _, _, cx| {
                        let raw_k = this.provider_ui.secret_input.read(cx).value().trim().to_owned();
                        let transient = if !raw_k.is_empty() && !raw_k.contains('•') {
                            Some(TransientSecretPayload { value: raw_k })
                        } else {
                            None
                        };
                        let _ = this.state.preview_provider_apply(agent, &pid, transient);
                        cx.notify();
                    }),
                ))
                .child({
                    let pid2 = prev.profile_id.clone();
                    div()
                        .id("wb-confirm-apply")
                        .h(px(30.))
                        .px_3p5()
                        .rounded_lg()
                        .cursor_pointer()
                        .bg(if can_apply { rgb(p.primary_btn_bg) } else { rgb(p.sidebar_bg) })
                        .border_1()
                        .border_color(if can_apply { rgb(p.border_strong) } else { rgb(p.border) })
                        .hover(move |s| if can_apply { s.bg(rgb(p.primary_btn_hover)) } else { s })
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(if can_apply { rgb(p.primary_btn_fg) } else { rgb(p.text_secondary) })
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !can_apply {
                                return;
                            }
                            let raw_k = this.provider_ui.secret_input.read(cx).value().trim().to_owned();
                            let transient = if !raw_k.is_empty() && !raw_k.contains('•') {
                                Some(TransientSecretPayload { value: raw_k })
                            } else {
                                None
                            };
                            if this.state.apply_provider_profile(agent, &pid2, force, transient).is_ok() {
                                this.provider_ui.apply_force_override = false;
                                let msg = i18n::text(this.state.language, "toast.provider_applied").to_owned();
                                this.state.push_toast(ToastLevel::Success, msg);
                            }
                            cx.notify();
                        }))
                        .child(i18n::text(lang, "action.apply"))
                }),
        )
    }

    pub(in crate::ui) fn render_provider_backups_tab(&self, agent: AgentKind, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let mut card = self.settings_card(p).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.text_primary)).child(format!(
                    "{} ({})",
                    i18n::text(lang, "set.prov.backups"),
                    self.state.provider_backups.len()
                )))
                .child(self.secondary_btn(
                    "wb-bak-refresh",
                    i18n::text(lang, "set.skill.rescan"),
                    p,
                    cx.listener(move |this, _, _, cx| {
                        let _ = this.state.refresh_provider_backups(agent);
                        cx.notify();
                    }),
                )),
        );

        if self.state.provider_backups.is_empty() {
            card = card.child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                Language::ZhCn => "暂无备份记录。每次应用配置前都会自动创建加密快照。",
                Language::English => "No backups yet. An encrypted snapshot is created automatically before each apply.",
            }));
        } else {
            for b in &self.state.provider_backups {
                let bid = b.id.clone();
                card = card.child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(rgb(p.sidebar_bg))
                        .border_1()
                        .border_color(rgb(p.border))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(p.text_primary))
                                        .child(format!("{} · {}", b.reason, b.created_at)),
                                )
                                .child(div().text_size(px(11.)).text_color(rgb(p.text_secondary)).child(format!(
                                    "{} · {} files{}",
                                    b.id,
                                    b.file_count,
                                    if b.contains_secrets { " · encrypted secrets" } else { "" }
                                ))),
                        )
                        .child(self.secondary_btn(
                            SharedString::from(format!("wb-restore-{bid}")),
                            i18n::text(lang, "set.prov.restore"),
                            p,
                            cx.listener(move |this, _, _, cx| {
                                this.active_overlay = ActiveOverlay::ConfirmRestoreProviderBackup { agent, backup_id: bid.clone() };
                                cx.notify();
                            }),
                        )),
                );
            }
        }
        card
    }

    pub(in crate::ui) fn render_provider_import_tab(&self, agent: AgentKind, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let mut card = self.settings_card(p).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.text_primary)).child(match lang {
                    Language::ZhCn => "从当前原生 CLI 配置文件导入",
                    Language::English => "Import from Native CLI Config Files",
                }))
                .child(self.secondary_btn(
                    "wb-import-scan",
                    match lang {
                        Language::ZhCn => "重新读取原生配置",
                        Language::English => "Scan Native Config",
                    },
                    p,
                    cx.listener(move |this, _, window, cx| {
                        if let Ok(prev) = this.state.import_native_provider_preview(agent) {
                            this.provider_ui.import_name_input.update(cx, |i, cx| i.set_value(prev.suggested_name, window, cx));
                        }
                        cx.notify();
                    }),
                )),
        );

        if let Some(prev) = self.state.pending_import_preview.clone().filter(|pr| pr.agent == agent) {
            card = card
                .child(div().text_xs().text_color(rgb(p.text_secondary)).child(prev.summary))
                .child(Input::new(&self.provider_ui.import_name_input));
            for (k, v) in &prev.fields {
                card = card.child(
                    div()
                        .px_2p5()
                        .py_1()
                        .rounded_md()
                        .bg(rgb(p.sidebar_bg))
                        .text_xs()
                        .text_color(rgb(p.text_secondary))
                        .child(format!("{k}: {v}")),
                );
            }
            card = card.child(div().flex().justify_end().child(self.primary_btn(
                "wb-import-confirm",
                i18n::text(lang, "action.import"),
                p,
                cx.listener(move |this, _, window, cx| {
                    let name = this.provider_ui.import_name_input.read(cx).value().trim().to_owned();
                    if !name.is_empty() && this.state.import_native_provider_confirm(agent, name, true).is_ok() {
                        this.provider_ui.workbench_tab = 0;
                        this.provider_ui.editor_loaded_key.clear();
                        this.sync_provider_workbench_editor(agent, window, cx);
                    }
                    cx.notify();
                }),
            )));
        } else {
            card = card.child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                Language::ZhCn => "点击上方「重新读取原生配置」扫描当前主机上的原生配置并导入为 SQLite 供应商方案。",
                Language::English => "Click \"Scan Native Config\" to inspect existing CLI files and import them into AkironMux.",
            }));
        }
        card
    }
}
