//! Settings → Worktree (`9j`: Creation & Cleanup Policies + Managed Worktrees List).

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::state::ToastLevel;
use crate::theme::{redact_for_streamer, NeutralPalette};
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(super) fn render_settings_worktrees(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let ws = &self.state.host_workspace_settings;
        let streamer = self.state.preferences.streamer_mode;

        let mut wt_rows = div().flex().flex_col().gap_2();
        if self.state.managed_worktrees.is_empty() {
            wt_rows = wt_rows.child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "set.wt.empty")));
        } else {
            for (idx, wt) in self.state.managed_worktrees.iter().enumerate() {
                let wid_merge = wt.id.clone();
                let wid_handoff = wt.id.clone();
                let wid_rm = wt.id.clone();
                let is_dirty = wt.is_dirty;
                let proj_name = self
                    .state
                    .projects
                    .iter()
                    .find(|pr| pr.id == wt.project_id)
                    .map(|pr| pr.alias.as_deref().unwrap_or(&pr.name).to_owned())
                    .unwrap_or_else(|| wt.project_id.clone());
                let path_disp = redact_for_streamer(&wt.path, streamer);
                let port_badge = wt.allocated_port.map(|pt| format!(":{pt}"));

                wt_rows = wt_rows.child(
                    div()
                        .p_3()
                        .rounded_xl()
                        .bg(rgb(p.sidebar_bg))
                        .border_1()
                        .border_color(if is_dirty { rgb(p.status_warn) } else { rgb(p.border) })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(lucide(IconName::GitBranch, 13., p.text_secondary))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(p.text_primary))
                                                .child(format!("{proj_name} · {}", wt.branch)),
                                        )
                                        .when_some(port_badge, |el, pb| {
                                            el.child(
                                                div()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(rgb(p.card_bg))
                                                    .text_xs()
                                                    .text_color(rgb(p.text_secondary))
                                                    .child(pb),
                                            )
                                        })
                                        .when(is_dirty, |el| {
                                            el.child(
                                                div()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(rgb(p.status_warn))
                                                    .text_color(rgb(0xFFFFFF))
                                                    .text_xs()
                                                    .child(match lang {
                                                        Language::ZhCn => "有未提交修改",
                                                        Language::English => "Dirty",
                                                    }),
                                            )
                                        }),
                                )
                                .child(div().text_xs().text_color(rgb(p.text_secondary)).truncate().child(path_disp)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .flex_shrink_0()
                                .child(self.secondary_btn(
                                    SharedString::from(format!("wt-ho-{idx}")),
                                    i18n::text(lang, "inspector.handoff_local"),
                                    p,
                                    cx.listener(move |t, _, _, cx| {
                                        let _ = t.state.handoff_managed_worktree(&wid_handoff);
                                        cx.notify();
                                    }),
                                ))
                                .child(self.primary_btn(
                                    SharedString::from(format!("wt-mg-{idx}")),
                                    i18n::text(lang, "inspector.merge_wt"),
                                    p,
                                    cx.listener(move |t, _, _, cx| {
                                        let _ = t.state.merge_managed_worktree(&wid_merge);
                                        cx.notify();
                                    }),
                                ))
                                .child(
                                    div()
                                        .id(SharedString::from(format!("wt-rm-{idx}")))
                                        .p_1p5()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .hover(|s| s.bg(rgb(p.hover_bg)))
                                        .on_click(cx.listener({
                                            let branch = wt.branch.clone();
                                            move |t, _, _, cx| {
                                                t.active_overlay = crate::ui::ActiveOverlay::ConfirmRemoveWorktree {
                                                    worktree_id: wid_rm.clone(),
                                                    branch: branch.clone(),
                                                    is_dirty,
                                                };
                                                cx.notify();
                                            }
                                        }))
                                        .child(lucide(IconName::Trash, 12., p.status_error)),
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
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_primary))
                    .child(i18n::text(lang, "settings.worktrees")),
            )
            // ---- Creation & Cleanup (`9j`) ----
            .child(self.settings_section_heading(i18n::text(lang, "set.wt.policy_heading"), p))
            .child(
                self.settings_card(p)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text_primary))
                                    .child(i18n::text(lang, "set.ws.wt_prefix")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().flex_1().child(Input::new(&self.ws_wt_prefix_input)))
                                    .child(self.primary_btn(
                                        "btn-save-wt-prefix",
                                        i18n::text(lang, "action.save"),
                                        p,
                                        cx.listener(|this, _, _, cx| {
                                            let mut next = this.state.host_workspace_settings.clone();
                                            let pref = this.ws_wt_prefix_input.read(cx).value().trim().to_owned();
                                            if !pref.is_empty() {
                                                next.worktree_branch_prefix = pref;
                                            }
                                            if this.state.save_host_workspace_settings(next).is_ok() {
                                                let msg = i18n::text(this.state.language, "toast.ws_saved").to_owned();
                                                this.state.push_toast(ToastLevel::Success, msg);
                                            }
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    )
                    .child(self.setting_row(
                        i18n::text(lang, "set.ws.wt_cleanup"),
                        i18n::text(lang, "set.ws.wt_cleanup_desc"),
                        self.toggle_btn(
                            "tg-wt-cleanup",
                            ws.worktree_auto_cleanup,
                            p,
                            cx.listener(|t, _, _, cx| {
                                let mut next = t.state.host_workspace_settings.clone();
                                next.worktree_auto_cleanup = !next.worktree_auto_cleanup;
                                let _ = t.state.save_host_workspace_settings(next);
                                cx.notify();
                            }),
                        ),
                        p,
                    ))
                    .child(self.setting_row(
                        i18n::text(lang, "set.ws.wt_hook"),
                        i18n::text(lang, "set.ws.wt_hook_desc"),
                        self.toggle_btn(
                            "tg-wt-hook",
                            ws.worktree_auto_setup_hook,
                            p,
                            cx.listener(|t, _, _, cx| {
                                let mut next = t.state.host_workspace_settings.clone();
                                next.worktree_auto_setup_hook = !next.worktree_auto_setup_hook;
                                let _ = t.state.save_host_workspace_settings(next);
                                cx.notify();
                            }),
                        ),
                        p,
                    )),
            )
            // ---- Managed Worktrees (`9j`) ----
            .child(self.settings_section_heading(i18n::text(lang, "set.wt.managed_heading"), p))
            .child(
                self.settings_card(p)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_xs().text_color(rgb(p.text_secondary)).child(format!(
                                "{} ({})",
                                i18n::text(lang, "set.wt.managed_heading"),
                                self.state.managed_worktrees.len()
                            )))
                            .child(
                                div()
                                    .id("btn-wt-refresh")
                                    .px_2p5()
                                    .py_1()
                                    .rounded_lg()
                                    .cursor_pointer()
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .hover(|s| s.bg(rgb(p.hover_bg)))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(rgb(p.text_primary))
                                    .on_click(cx.listener(|t, _, _, cx| {
                                        let _ = t.state.refresh_all_worktrees();
                                        cx.notify();
                                    }))
                                    .child(lucide(IconName::RotateCw, 12., p.text_secondary))
                                    .child(i18n::text(lang, "inspector.refresh")),
                            ),
                    )
                    .child(wt_rows),
            )
    }
}
