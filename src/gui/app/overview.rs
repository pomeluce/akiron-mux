use akmux_core::adapters::AuthKind;
use akmux_core::core::model::{Language, SyncState, Target, TargetKind, ToolId};
use gpui_kit::component::IconName;
use gpui_kit::prelude::*;
use gpui_kit::{div, hsla, px, AnyElement, Context, FontWeight};

use super::{sync_color, AkmuxApp, WorkbenchTab};
use crate::gui::i18n;
use crate::gui::icons;
use crate::gui::theme::{glass_card, glass_inset_panel, glass_pill_button, glass_toolbar_capsule, PillVariant};

impl AkmuxApp
{
    pub(super) fn render_overview(&mut self, cx: &mut Context<Self>) -> AnyElement
    {
        let p = self.palette();
        let language = self.language();
        let Some(target) = self.current_target().cloned() else {
            return self.empty_state(self.tr("overview.title"), self.tr("tool.no_profile"));
        };

        let targets_list = self.visible_targets();
        let multi_env = targets_list.len() > 1;
        let selected_id = self.selected_target.clone();

        let mut toolbar = glass_toolbar_capsule(div().flex().items_center().gap_1p5().px_1p5().py_1().flex_wrap().flex_shrink_0(), p);
        if multi_env {
            for env_target in targets_list {
                let tid = env_target.id.clone();
                let active_env = selected_id.as_deref() == Some(tid.as_str());
                toolbar = toolbar.child(
                    glass_pill_button(format!("overview-env-{}", tid), p, PillVariant::Ghost, active_env)
                        .px_2p5()
                        .py_1()
                        .child(i18n::target_display_name(language, &env_target))
                        .on_click(cx.listener(move |this, _, _, cx| this.select_target(tid.clone(), cx))),
                );
            }
            toolbar = toolbar.child(div().w(px(1.)).h(px(14.)).mx_0p5().bg(p.divider));
        }
        toolbar = toolbar.child(
            glass_pill_button("overview-check", p, PillVariant::Ghost, false)
                .child(icons::icon(IconName::RefreshCw, 12., if self.status_loading { p.muted } else { p.text }))
                .child(if self.status_loading { self.tr("tool.checking") } else { self.tr("tool.check") })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.refresh_statuses(cx);
                    cx.notify();
                })),
        );
        if ToolId::ALL.iter().any(|tool| target.tool(*tool).active_profile_id.is_some()) {
            toolbar = toolbar.child(
                glass_pill_button("overview-apply-all", p, PillVariant::Primary, false)
                    .child(icons::icon(IconName::Check, 12., p.accent_text))
                    .child(self.tr("tool.apply_all"))
                    .on_click(cx.listener(|this, _, _, cx| this.apply_all(cx))),
            );
        }

        let hero = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .px_1()
            .py_1()
            .w_full()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .min_w(px(0.))
                    .child(div().text_2xl().font_weight(FontWeight::SEMIBOLD).child(self.tr("overview.title")))
                    .when(self.status_loading && target.kind == TargetKind::Wsl, |col| {
                        col.child(div().text_xs().text_color(p.muted).child(self.tr("status.loading_wsl")))
                    })
                    .when_some(target.status_reason.clone(), |col, reason| {
                        col.child(div().text_xs().text_color(p.warning).child(i18n::localize_runtime_text(language, &reason)))
                    }),
            )
            .child(toolbar);

        let mut cards = div().flex().flex_wrap().gap_4().w_full();
        for tool in ToolId::ALL {
            cards = cards.child(self.render_tool_card(&target, tool, multi_env, language, cx));
        }

        let mut body = div().flex().flex_col().gap_4().p_5().w_full().child(hero).child(cards);

        if let Some(fatal) = &self.fatal {
            body = body.child(glass_card(div().p_4().border_color(p.danger), p).child(div().text_sm().text_color(p.danger).child(fatal.clone())));
        }
        body.into_any_element()
    }

    fn render_tool_card(&mut self, target: &Target, tool: ToolId, multi_env: bool, language: Language, cx: &mut Context<Self>) -> AnyElement
    {
        let p = self.palette();
        let state = target.tool(tool);
        let active = state.active_profile().cloned();
        let status = self.statuses.get(&tool).cloned();
        let loading_card = self.status_loading && status.is_none();
        let detection = target.detection(tool);
        let installed = detection.map(|d| d.installed).unwrap_or(false);
        let version = detection.and_then(|d| d.version.clone()).unwrap_or_else(|| "-".to_owned());
        let sync = status.as_ref().map(|s| s.sync.clone()).unwrap_or(SyncState::NeedsAttention {
            details: "not checked".to_owned(),
        });
        let is_corrupt = !loading_card && matches!(sync, SyncState::Corrupt { .. });
        let sync_color = if loading_card { p.muted } else { sync_color(p, &sync) };
        let sync_label = if loading_card { self.tr("status.loading") } else { i18n::sync_text(language, &sync) };
        let sync_detail = if loading_card {
            None
        } else {
            match &sync {
                SyncState::OutOfSync { details }
                | SyncState::ExternalManagedConflict { details }
                | SyncState::ExternalUnmanagedChange { details }
                | SyncState::NativeMissing { details }
                | SyncState::Corrupt { details }
                | SyncState::Unsupported { details }
                | SyncState::NeedsAttention { details } => Some(i18n::localize_runtime_text(language, details)),
                _ => None,
            }
        };
        let active_id = active.as_ref().map(|profile| profile.id.clone());
        let profile_count = state.profiles.len();
        let auth_label = if loading_card {
            self.tr("status.loading")
        } else {
            i18n::auth_text(language, status.as_ref().and_then(|s| s.auth.as_ref()))
        };
        let auth_ok = !loading_card
            && status
                .as_ref()
                .and_then(|s| s.auth.as_ref())
                .is_some_and(|a| matches!(a.kind, AuthKind::Official | AuthKind::AkmuxThirdParty));
        let applied_at = status
            .as_ref()
            .and_then(|s| s.applied.as_ref())
            .and_then(|a| a.applied_at.as_deref())
            .map(i18n::format_timestamp);
        let warnings = status.as_ref().map(|s| s.warnings.clone()).unwrap_or_default();
        let warnings_overflow = warnings.len().saturating_sub(2);
        let credential_missing = status.as_ref().and_then(|s| s.credential_available) == Some(false);

        let mut actions = div().flex().items_center().gap_2().flex_wrap().pt_1();
        if is_corrupt {
            actions = actions.child(
                glass_pill_button(format!("card-backups-{}", tool.key()), p, PillVariant::Danger, false)
                    .child(self.tr("editor.open_backups"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_workbench(tool, WorkbenchTab::Backups, None, true, window, cx);
                    })),
            );
        } else if active.is_some() {
            actions = actions.child(
                glass_pill_button(format!("apply-{}", tool.key()), p, PillVariant::Primary, false)
                    .child(icons::icon(IconName::Check, 12., p.accent_text))
                    .child(self.tr("tool.apply"))
                    .on_click(cx.listener(move |this, _, _, cx| this.apply_tool(tool, false, cx))),
            );
        }

        let edit_id = active_id.clone();
        actions = actions
            .child(
                glass_pill_button(format!("edit-{}", tool.key()), p, PillVariant::Glass, false)
                    .child(self.tr("tool.configure"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_workbench(tool, WorkbenchTab::Profiles, edit_id.clone(), true, window, cx);
                    })),
            )
            .child(
                glass_pill_button(format!("backup-{}", tool.key()), p, PillVariant::Ghost, false)
                    .child(self.tr("tool.backups"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_workbench(tool, WorkbenchTab::Backups, None, true, window, cx);
                    })),
            );
        if installed {
            actions = actions.child(
                glass_pill_button(format!("import-{}", tool.key()), p, PillVariant::Ghost, false)
                    .child(self.tr("tool.import"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_workbench(tool, WorkbenchTab::Import, None, true, window, cx);
                    })),
            );
        }

        glass_card(div().flex_1().min_w(px(275.)).flex().flex_col().justify_between().gap_3().p_4(), p)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2p5()
                                    .child(icons::tool_badge(tool, 32., p))
                                    .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child(tool.display_name())),
                            )
                            .child(
                                div()
                                    .px_2p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(if installed { p.inset_bg } else { hsla(p.danger.h, p.danger.s, p.danger.l, 0.22) })
                                    .border_1()
                                    .border_color(if installed { p.divider } else { p.danger })
                                    .text_xs()
                                    .text_color(if installed { p.muted } else { p.danger })
                                    .child(if installed {
                                        format!("{}{}", i18n::text(language, "tool.version"), version)
                                    } else {
                                        i18n::text(language, "tool.not_installed").to_owned()
                                    }),
                            ),
                    )
                    .child(
                        glass_inset_panel(div().flex().flex_col().gap_1().p_3(), p)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(div().text_xs().text_color(p.muted).child(self.tr("tool.active_profile")))
                                    .when(multi_env, |row| {
                                        row.child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(p.panel)
                                                .border_1()
                                                .border_color(p.divider)
                                                .text_xs()
                                                .text_color(p.muted)
                                                .child(i18n::target_display_name(language, target)),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(active.as_ref().map(|profile| profile.name.clone()).unwrap_or_else(|| self.tr("tool.no_profile").to_owned())),
                            )
                            .when_some(active.as_ref(), |box_col, profile| {
                                box_col.child(div().text_xs().text_color(p.muted).child(format!(
                                    "{} · {}: {}",
                                    i18n::mode_name(language, profile.mode),
                                    self.tr("editor.profiles"),
                                    profile_count
                                )))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().size(px(8.)).rounded_full().bg(sync_color))
                                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(sync_color).child(sync_label)),
                            )
                            .when_some(sync_detail, |col, detail| col.child(div().text_xs().text_color(p.muted).child(detail)))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .text_color(if auth_ok { p.success } else { p.muted })
                                    .child(icons::icon(
                                        if auth_ok { IconName::CircleCheck } else { IconName::Info },
                                        12.,
                                        if auth_ok { p.success } else { p.muted },
                                    ))
                                    .child(auth_label),
                            )
                            .child(div().text_xs().text_color(p.muted).child(format!(
                                "{}: {}",
                                self.tr("tool.applied_at"),
                                applied_at.unwrap_or_else(|| self.tr("tool.never").to_owned())
                            ))),
                    )
                    .when(credential_missing, |card| {
                        card.child(div().text_xs().text_color(p.warning).child(self.tr("error.missing_credential")))
                    })
                    .when(!warnings.is_empty(), |card| {
                        card.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .children(
                                    warnings
                                        .into_iter()
                                        .take(2)
                                        .map(|w| div().text_xs().text_color(p.warning).child(i18n::localize_runtime_text(language, &w))),
                                )
                                .when(warnings_overflow > 0, |col| {
                                    col.child(div().text_xs().text_color(p.muted).child(format!("+{warnings_overflow}")))
                                }),
                        )
                    }),
            )
            .child(actions)
            .into_any_element()
    }
}
