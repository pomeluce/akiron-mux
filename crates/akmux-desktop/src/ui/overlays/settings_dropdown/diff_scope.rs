//! Anchored Diff Scope dropdown menu with 2nd-level Git Commit history submenu (`#15`, `#20`).

use akmux_protocol::GitDiffScope;
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::theme::NeutralPalette;
use crate::ui::{icons, ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    /// Anchored Scope dropdown menu for Right Sidebar Changes matching Codex Desktop (`#20`):
    /// `上一轮` / `未提交` / `未暂存` / `已暂存` / `已提交 ▸` (2nd-level Commit history submenu) / `分支`.
    pub(in crate::ui) fn overlay_diff_scope_menu(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let cur = self.state.diff_scope.clone();
        let is_committed = matches!(cur, GitDiffScope::Committed { .. });
        let submenu_open = self.diff_scope_commits_submenu_open || is_committed;

        let simple_items: [(GitDiffScope, String); 4] = [
            (GitDiffScope::LastTurn, i18n::text(lang, "diff.scope_last_turn").to_owned()),
            (GitDiffScope::Uncommitted, i18n::text(lang, "diff.scope_uncommitted").to_owned()),
            (
                GitDiffScope::Unstaged,
                match lang {
                    Language::ZhCn => "未暂存".into(),
                    Language::English => "Unstaged".into(),
                },
            ),
            (GitDiffScope::Staged, i18n::text(lang, "diff.scope_staged").to_owned()),
        ];

        let mut left_col = div().w(px(212.)).flex().flex_col().gap_0p5();
        for (idx, (scope, lbl)) in simple_items.into_iter().enumerate() {
            let active = cur == scope;
            left_col = left_col.child(
                div()
                    .id(SharedString::from(format!("diff-scope-opt-{idx}")))
                    .px_2p5()
                    .py_1p5()
                    .rounded_lg()
                    .cursor_pointer()
                    .bg(if active { rgb(p.active_bg) } else { rgb(p.popover_bg) })
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_sm()
                    .text_color(rgb(p.text_primary))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if *hovered && this.diff_scope_commits_submenu_open {
                            this.diff_scope_commits_submenu_open = false;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.state.set_diff_scope(scope.clone());
                        this.diff_scope_commits_submenu_open = false;
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }))
                    .child(lbl)
                    .when(active, |el| el.child(icons::lucide(IconName::Check, 13., p.accent_bg))),
            );
        }

        // 5th item: `已提交 ▸` (triggers 2nd-level Git Commit history list)
        left_col = left_col
            .child(
                div()
                    .id("diff-scope-committed-trigger")
                    .px_2p5()
                    .py_1p5()
                    .rounded_lg()
                    .cursor_pointer()
                    .bg(if submenu_open { rgb(p.active_bg) } else { rgb(p.popover_bg) })
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_sm()
                    .text_color(rgb(p.text_primary))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if *hovered && !this.diff_scope_commits_submenu_open {
                            this.diff_scope_commits_submenu_open = true;
                            if this.state.diff_commits.is_empty() {
                                let _ = this.state.refresh_git_commits();
                            }
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.diff_scope_commits_submenu_open = !this.diff_scope_commits_submenu_open;
                        if this.diff_scope_commits_submenu_open && this.state.diff_commits.is_empty() {
                            let _ = this.state.refresh_git_commits();
                        }
                        cx.notify();
                    }))
                    .child(match lang {
                        Language::ZhCn => "已提交",
                        Language::English => "Committed",
                    })
                    .child(icons::lucide(IconName::ChevronRight, 13., p.text_secondary)),
            )
            // 6th item: `分支`
            .child({
                let active = cur == GitDiffScope::Branch;
                div()
                    .id("diff-scope-opt-branch")
                    .px_2p5()
                    .py_1p5()
                    .rounded_lg()
                    .cursor_pointer()
                    .bg(if active { rgb(p.active_bg) } else { rgb(p.popover_bg) })
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_sm()
                    .text_color(rgb(p.text_primary))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let _ = this.state.set_diff_scope(GitDiffScope::Branch);
                        this.diff_scope_commits_submenu_open = false;
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }))
                    .child(i18n::text(lang, "diff.scope_branch"))
                    .when(active, |el| el.child(icons::lucide(IconName::Check, 13., p.accent_bg)))
            });

        if !submenu_open {
            return self.popover_card(228., p).child(left_col);
        }

        // 2nd-level scrollable Commit History list
        let mut commits_col = div()
            .id("diff-commits-submenu-scroll")
            .w(px(264.))
            .max_h(px(300.))
            .overflow_y_scroll()
            .pl_2()
            .border_l_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_col()
            .gap_0p5();

        if self.state.diff_commits.is_empty() {
            commits_col = commits_col.child(div().px_2().py_3().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                Language::ZhCn => "暂无历史提交记录",
                Language::English => "No git commits found",
            }));
        } else {
            for (cidx, c) in self.state.diff_commits.iter().enumerate() {
                let sha = c.sha.clone();
                let active_c = matches!(&cur, GitDiffScope::Committed { sha: cur_sha } if cur_sha == &c.sha);
                commits_col = commits_col.child(
                    div()
                        .id(SharedString::from(format!("diff-commit-{cidx}")))
                        .px_2()
                        .py_1p5()
                        .rounded_lg()
                        .cursor_pointer()
                        .bg(if active_c { rgb(p.active_bg) } else { rgb(p.popover_bg) })
                        .hover(|s| s.bg(rgb(p.hover_bg)))
                        .flex()
                        .items_start()
                        .justify_between()
                        .gap_1p5()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ = this.state.set_diff_scope(GitDiffScope::Committed { sha: sha.clone() });
                            this.diff_scope_commits_submenu_open = false;
                            this.active_overlay = ActiveOverlay::None;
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
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(p.text_primary))
                                        .truncate()
                                        .child(c.subject.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_secondary))
                                        .truncate()
                                        .child(format!("{} · {}", c.short_sha, c.author)),
                                ),
                        )
                        .when(active_c, |el| el.child(icons::lucide(IconName::Check, 12., p.accent_bg))),
                );
            }
        }

        let win_w = f32::from(self.get_window_size().width).max(360.);
        div()
            .id("popover-card-scroll")
            .w(px(496.0_f32.min((win_w - 24.).max(240.))))
            .max_h_full()
            .overflow_y_scroll()
            .p_2()
            .rounded_xl()
            .bg(rgb(p.popover_bg))
            .border_1()
            .border_color(rgb(p.border_strong))
            .shadow_lg()
            .flex()
            .gap_1p5()
            .child(left_col)
            .child(commits_col)
    }
}
