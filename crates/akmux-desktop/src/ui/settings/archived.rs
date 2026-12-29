//! Settings → Archived Chats (Codex / ChatGPT style archived conversations management).

use std::path::Path;

use akmux_protocol::{AgentKind, ThreadSpace, ThreadSummary};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::state::ToastLevel;
use crate::theme::{redact_for_streamer, NeutralPalette};
use crate::ui::icons::{agent_icon, lucide};
use crate::ui::overlay_types::BatchThreadActionKind;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(super) fn render_settings_archived(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let streamer = self.state.preferences.streamer_mode;
        let active_filter = self.state.archived_agent_filter;

        let filtered: Vec<&ThreadSummary> = self.state.archived_threads.iter().filter(|t| active_filter.is_none_or(|a| t.agent == a)).collect();
        let total_count = self.state.archived_threads.len();
        let filtered_count = filtered.len();
        let all_filtered_ids: Vec<String> = filtered.iter().map(|t| t.id.clone()).collect();
        let restore_all_ids = all_filtered_ids.clone();
        let delete_all_ids = all_filtered_ids;
        let scope_label = match active_filter {
            Some(agent) => format!("{} · {}", i18n::text(lang, "settings.archived_chats"), agent.display_name()),
            None => i18n::text(lang, "settings.archived_chats").to_owned(),
        };
        let restore_scope = scope_label.clone();
        let delete_scope = scope_label;

        let mut filter_bar = div().flex().items_center().flex_wrap().gap_1p5().child(self.seg_btn(
            "arch-filter-all",
            &format!("{} ({total_count})", i18n::text(lang, "set.sc.all")),
            active_filter.is_none(),
            p,
            cx.listener(|this, _, _, cx| {
                this.state.archived_agent_filter = None;
                cx.notify();
            }),
        ));

        for &agent in &self.state.enabled_agents {
            let cnt = self.state.archived_threads.iter().filter(|t| t.agent == agent).count();
            filter_bar = filter_bar.child(self.seg_btn(
                SharedString::from(format!("arch-filter-{}", agent.key())),
                &format!("{} ({cnt})", agent.display_name()),
                active_filter == Some(agent),
                p,
                cx.listener(move |this, _, _, cx| {
                    this.state.archived_agent_filter = Some(agent);
                    cx.notify();
                }),
            ));
        }

        let mut rows = div().flex().flex_col().gap_2();
        if filtered.is_empty() {
            rows = rows.child(div().py_4().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "set.arch.empty")));
        } else {
            for (idx, t) in filtered.iter().enumerate() {
                let tid_restore = t.id.clone();
                let tid_delete = t.id.clone();
                let title_del = t.title.clone();
                let location_label = self.archived_thread_location_label(t, lang);
                let time_label = format_compact_timestamp(&t.updated_at);
                let cwd_display = if t.cwd.trim().is_empty() {
                    String::new()
                } else {
                    redact_for_streamer(&t.cwd, streamer)
                };
                let native_sync_badge = if t.agent == AgentKind::Codex && t.native_session_id.is_some() {
                    Some(i18n::text(lang, "set.arch.native_synced"))
                } else {
                    None
                };

                rows = rows.child(
                    div()
                        .p_3()
                        .rounded_xl()
                        .bg(rgb(p.sidebar_bg))
                        .border_1()
                        .border_color(rgb(p.border))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div().flex().items_center().gap_1p5().min_w_0().child(agent_icon(t.agent, 14., p)).child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_sm()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(p.text_primary))
                                            .truncate()
                                            .child(t.title.clone()),
                                    ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .flex_wrap()
                                        .gap_1p5()
                                        .text_xs()
                                        .text_color(rgb(p.text_secondary))
                                        .child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_sm()
                                                .bg(rgb(p.card_bg))
                                                .border_1()
                                                .border_color(rgb(p.border))
                                                .text_size(px(10.5))
                                                .child(t.agent.display_name()),
                                        )
                                        .child(div().px_1p5().py_0p5().rounded_sm().bg(rgb(p.card_bg)).text_size(px(10.5)).child(location_label))
                                        .when_some(native_sync_badge, |el, badge| {
                                            el.child(
                                                div()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(rgb(p.card_bg))
                                                    .text_size(px(10.5))
                                                    .text_color(rgb(p.text_secondary))
                                                    .child(badge),
                                            )
                                        })
                                        .when(!time_label.is_empty(), |el| el.child(div().text_size(px(11.)).child(time_label))),
                                )
                                .when(!cwd_display.is_empty(), |el| {
                                    el.child(div().text_size(px(11.)).text_color(rgb(p.text_secondary)).truncate().child(cwd_display))
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .flex_shrink_0()
                                .child(self.secondary_btn(
                                    SharedString::from(format!("arch-restore-{idx}")),
                                    i18n::text(lang, "set.arch.restore"),
                                    p,
                                    cx.listener(move |this, _, _, cx| {
                                        if this.state.unarchive_thread(&tid_restore).is_ok() {
                                            let msg = i18n::text(this.state.language, "toast.thread_restored").to_owned();
                                            this.state.push_toast(ToastLevel::Success, msg);
                                        }
                                        cx.notify();
                                    }),
                                ))
                                .child(
                                    div()
                                        .id(SharedString::from(format!("arch-del-{idx}")))
                                        .h_8()
                                        .w_8()
                                        .rounded_lg()
                                        .cursor_pointer()
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .bg(rgb(p.secondary_btn_bg))
                                        .hover(|s| s.bg(rgb(p.hover_bg)))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.active_overlay = ActiveOverlay::ConfirmDeleteThread {
                                                thread_id: tid_delete.clone(),
                                                title: title_del.clone(),
                                                delete_native: true,
                                            };
                                            cx.notify();
                                        }))
                                        .child(lucide(IconName::Trash, 13., p.status_error)),
                                ),
                        ),
                );
            }
        }

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text_primary))
                            .child(i18n::text(lang, "settings.archived_chats")),
                    )
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "set.arch.subtitle"))),
            )
            .child(
                self.settings_card(p)
                    .child(
                        div().flex().items_center().justify_between().flex_wrap().gap_2().child(filter_bar).child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .id("btn-arch-refresh")
                                        .h_8()
                                        .px_2p5()
                                        .rounded_lg()
                                        .cursor_pointer()
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .bg(rgb(p.secondary_btn_bg))
                                        .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .text_xs()
                                        .text_color(rgb(p.text_primary))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let _ = this.state.refresh_archived_threads();
                                            cx.notify();
                                        }))
                                        .child(lucide(IconName::RotateCw, 12., p.text_secondary))
                                        .child(i18n::text(lang, "inspector.refresh")),
                                )
                                .when(filtered_count > 0, |el| {
                                    el.child(self.secondary_btn(
                                        "btn-arch-restore-all",
                                        i18n::text(lang, "set.arch.restore_all"),
                                        p,
                                        cx.listener(move |this, _, _, cx| {
                                            this.active_overlay = ActiveOverlay::ConfirmBatchThreadAction {
                                                action: BatchThreadActionKind::Restore,
                                                scope_label: restore_scope.clone(),
                                                thread_ids: restore_all_ids.clone(),
                                            };
                                            cx.notify();
                                        }),
                                    ))
                                    .child(
                                        div()
                                            .id("btn-arch-delete-all")
                                            .h_8()
                                            .px_3()
                                            .rounded_lg()
                                            .cursor_pointer()
                                            .flex_shrink_0()
                                            .border_1()
                                            .border_color(rgb(p.border))
                                            .bg(rgb(p.secondary_btn_bg))
                                            .hover(|s| s.bg(rgb(p.hover_bg)))
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(p.status_error))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.active_overlay = ActiveOverlay::ConfirmBatchThreadAction {
                                                    action: BatchThreadActionKind::Delete,
                                                    scope_label: delete_scope.clone(),
                                                    thread_ids: delete_all_ids.clone(),
                                                };
                                                cx.notify();
                                            }))
                                            .child(lucide(IconName::Trash, 12., p.status_error))
                                            .child(i18n::text(lang, "set.arch.delete_all")),
                                    )
                                }),
                        ),
                    )
                    .child(self.setting_divider(p))
                    .child(rows),
            )
    }

    fn archived_thread_location_label(&self, t: &ThreadSummary, lang: Language) -> String
    {
        match t.space {
            ThreadSpace::Project => t
                .project_id
                .as_deref()
                .and_then(|pid| self.state.projects.iter().find(|pr| pr.id == pid))
                .map(|pr| pr.alias.as_deref().unwrap_or(&pr.name).to_owned())
                .or_else(|| Path::new(&t.cwd).file_name().and_then(|n| n.to_str()).filter(|s| !s.is_empty()).map(ToOwned::to_owned))
                .unwrap_or_else(|| i18n::text(lang, "nav.project_space").to_owned()),
            ThreadSpace::Session => t
                .group_id
                .as_deref()
                .and_then(|gid| self.state.session_groups.iter().find(|g| g.id == gid))
                .map(|g| format!("{} · {}", i18n::text(lang, "nav.session_space"), g.name))
                .unwrap_or_else(|| i18n::text(lang, "nav.session_space").to_owned()),
            ThreadSpace::Discovered => Path::new(&t.cwd)
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .map(|name| format!("{} · {name}", i18n::text(lang, "nav.discovered_inbox")))
                .unwrap_or_else(|| i18n::text(lang, "nav.discovered_inbox").to_owned()),
        }
    }
}

fn format_compact_timestamp(raw: &str) -> String
{
    let s = raw.trim();
    if s.len() >= 16 {
        format!("{} {}", &s[..10], &s[11..16])
    } else {
        s.to_owned()
    }
}
