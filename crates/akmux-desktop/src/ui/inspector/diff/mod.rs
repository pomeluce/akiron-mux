//! Right Sidebar → Changes tab with Left-Right Two-Pane layout (`#15`, `#19`, `#20`):
//! - Top bar: Scope Dropdown (`Last Turn` / `Uncommitted` / `Unstaged` / `Staged` / `Committed ▸` / `Branch`) + controls
//! - Left pane (`flex-1`): Syntax-highlighted `Diff` preview + bottom Inline Review & Commit bar
//! - Center: Draggable vertical splitter sash
//! - Right pane: Directory-grouped Changed Files Tree with Stage/Unstage & Discard controls

mod file_tree;

use akmux_protocol::GitDiffScope;
use gpui_kit::assets::IconName;
use gpui_kit::component::diff::{Diff, DiffMode};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_diff_inspector(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let has_worktree = self.state.active_thread.as_ref().is_some_and(|t| t.summary.worktree_id.is_some());
        let scope = self.state.diff_scope.clone();
        let scope_label: String = match &scope {
            GitDiffScope::LastTurn => i18n::text(lang, "diff.scope_last_turn").to_owned(),
            GitDiffScope::Uncommitted => i18n::text(lang, "diff.scope_uncommitted").to_owned(),
            GitDiffScope::Unstaged => match lang {
                Language::ZhCn => "未暂存".into(),
                Language::English => "Unstaged".into(),
            },
            GitDiffScope::Staged => i18n::text(lang, "diff.scope_staged").to_owned(),
            GitDiffScope::Committed { sha } => {
                let short: String = sha.chars().take(7).collect();
                match lang {
                    Language::ZhCn => format!("已提交 · {short}"),
                    Language::English => format!("Commit · {short}"),
                }
            }
            GitDiffScope::Branch => i18n::text(lang, "diff.scope_branch").to_owned(),
        };
        let can_stage = matches!(scope, GitDiffScope::Uncommitted | GitDiffScope::Unstaged | GitDiffScope::Staged);
        let can_discard = matches!(scope, GitDiffScope::Uncommitted | GitDiffScope::Unstaged);
        let has_unstaged = self.state.diff_files.iter().any(|f| !f.staged);

        let right_tree_pane = self.render_diff_file_tree_pane(&scope, can_stage, can_discard, p, cx);

        let summary_label = match lang {
            Language::ZhCn => format!("{} 文件", self.state.diff_files.len()),
            Language::English => format!("{} files", self.state.diff_files.len()),
        };

        let toolbar = div()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_1p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    // Codex Scope Dropdown (`#15`)
                    .child(
                        div()
                            .id("btn-diff-scope")
                            .relative()
                            .px_2p5()
                            .py_1()
                            .rounded_lg()
                            .cursor_pointer()
                            .bg(rgb(p.secondary_btn_bg))
                            .border_1()
                            .border_color(rgb(p.secondary_btn_border))
                            .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.secondary_btn_fg))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.active_overlay = match &this.active_overlay {
                                    ActiveOverlay::DiffScopeMenu { .. } => {
                                        this.diff_scope_commits_submenu_open = false;
                                        ActiveOverlay::None
                                    }
                                    _ => {
                                        let _ = this.state.refresh_git_commits();
                                        this.diff_scope_commits_submenu_open = matches!(this.state.diff_scope, GitDiffScope::Committed { .. });
                                        ActiveOverlay::DiffScopeMenu {
                                            anchor_key: "diff-scope-anchor".into(),
                                        }
                                    }
                                };
                                cx.notify();
                            }))
                            .child(self.anchor_tracker("diff-scope-anchor"))
                            .child(scope_label)
                            .child(lucide(IconName::ChevronDown, 12., p.text_secondary)),
                    )
                    .child(div().text_color(rgb(p.text_secondary)).child(summary_label))
                    .child(div().text_color(rgb(p.status_ok)).child(format!("+{}", self.state.diff_additions)))
                    .child(div().text_color(rgb(p.status_error)).child(format!("-{}", self.state.diff_deletions))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .when(can_discard && has_unstaged, |el| {
                        el.child(
                            div()
                                .id("btn-stage-all-diff")
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .cursor_pointer()
                                .bg(rgb(p.secondary_btn_bg))
                                .border_1()
                                .border_color(rgb(p.secondary_btn_border))
                                .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                .text_xs()
                                .text_color(rgb(p.secondary_btn_fg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let _ = this.state.stage_all_diff();
                                    cx.notify();
                                }))
                                .child(i18n::text(lang, "diff.stage_all")),
                        )
                    })
                    .child(
                        div()
                            .id("btn-refresh-diff")
                            .p_1p5()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(rgb(p.secondary_btn_bg))
                            .border_1()
                            .border_color(rgb(p.secondary_btn_border))
                            .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let _ = this.state.refresh_active_diff();
                                cx.notify();
                            }))
                            .child(lucide(IconName::RotateCw, 12., p.secondary_btn_fg)),
                    )
                    .child(
                        div()
                            .id("btn-toggle-diff-mode")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(rgb(p.secondary_btn_bg))
                            .border_1()
                            .border_color(rgb(p.secondary_btn_border))
                            .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                            .text_xs()
                            .text_color(rgb(p.secondary_btn_fg))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.diff_split_mode = !this.state.diff_split_mode;
                                let mode = if this.state.diff_split_mode { DiffMode::Split } else { DiffMode::Unified };
                                this.diff_state.update(cx, |ds, cx| ds.set_mode(mode, cx));
                                cx.notify();
                            }))
                            .child(if self.state.diff_split_mode {
                                i18n::text(lang, "inspector.split")
                            } else {
                                i18n::text(lang, "inspector.unified")
                            }),
                    )
                    .when(has_worktree, |el| {
                        el.child(self.primary_btn(
                            "btn-merge-worktree",
                            i18n::text(lang, "inspector.merge_wt"),
                            p,
                            cx.listener(|this, _, _, cx| {
                                let _ = this.state.merge_active_worktree();
                                cx.notify();
                            }),
                        ))
                        .child(self.secondary_btn(
                            "btn-handoff-local",
                            i18n::text(lang, "inspector.handoff_local"),
                            p,
                            cx.listener(|this, _, _, cx| {
                                let _ = this.state.handoff_active_worktree_to_local();
                                cx.notify();
                            }),
                        ))
                    }),
            );

        let target_file = self
            .state
            .diff_selected_file
            .clone()
            .or_else(|| self.state.diff_files.first().map(|f| f.path.clone()))
            .unwrap_or_else(|| "HEAD".into());

        let review_and_commit = div()
            .p_2p5()
            .border_t_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.sidebar_bg))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.review_input)))
                    .child(self.secondary_btn(
                        "btn-send-review-comment",
                        i18n::text(lang, "inspector.review_send"),
                        p,
                        cx.listener(move |this, _, window, cx| {
                            let comment = this.review_input.read(cx).value().to_string();
                            if comment.trim().is_empty() {
                                return;
                            }
                            this.review_input.update(cx, |inp, cx| inp.set_value("", window, cx));
                            let _ = this.state.submit_inline_review_comment(&target_file, 1, 1, "", &comment);
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.commit_input)))
                    .child(self.primary_btn(
                        "btn-git-commit",
                        i18n::text(lang, "inspector.commit"),
                        p,
                        cx.listener(|this, _, window, cx| {
                            let msg = this.commit_input.read(cx).value().to_string();
                            if msg.trim().is_empty() {
                                return;
                            }
                            this.commit_input.update(cx, |inp, cx| inp.set_value("", window, cx));
                            let _ = this.state.commit_active_diff(msg);
                            cx.notify();
                        }),
                    )),
            );

        let diff_bounds_slot = self.diff_pane_bounds.clone();
        let diff_bounds_tracker = canvas(
            move |bounds, _, _| {
                if let Ok(mut g) = diff_bounds_slot.lock() {
                    *g = Some(bounds);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();

        let left_preview_pane = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(if self.state.diff_patch.trim().is_empty() {
                div()
                    .flex_1()
                    .p_6()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(lucide(IconName::Check, 20., p.status_ok))
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "inspector.diff_empty")))
                    .into_any_element()
            } else {
                div()
                    .flex_1()
                    .min_h_0()
                    .child(Diff::new(&self.diff_state).line_number(true).syntax_highlight(true))
                    .into_any_element()
            })
            .child(review_and_commit);

        let splitter = div()
            .id("diff-tree-splitter")
            .w(px(5.))
            .h_full()
            .flex_shrink_0()
            .cursor_col_resize()
            .bg(if self.dragging_diff_splitter { rgb(p.border_strong) } else { rgb(p.sidebar_bg) })
            .hover(|s| s.bg(rgb(p.border_strong)))
            .border_l_1()
            .border_color(rgb(p.border))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    if ev.click_count >= 2 {
                        this.diff_tree_width_px = 240.0;
                        this.dragging_diff_splitter = false;
                    } else {
                        this.dragging_diff_splitter = true;
                    }
                    cx.notify();
                }),
            );

        div().flex_1().min_h_0().bg(rgb(p.canvas_bg)).flex().flex_col().child(toolbar).child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .child(diff_bounds_tracker)
                .child(left_preview_pane)
                .child(splitter)
                .child(right_tree_pane),
        )
    }
}

#[cfg(test)]
mod tests
{
    use crate::ui::sync::parse_diff_files_resilient;

    #[test]
    fn resilient_diff_parser_handles_added_files_truncated_hunks_and_malformed_siblings()
    {
        let added = "\
diff --git a/src/new_file.rs b/src/new_file.rs
new file mode 100644
--- /dev/null
+++ b/src/new_file.rs
@@ -0,0 +1,2 @@
+pub fn hello() {}
+pub fn world() {}
";
        let files = parse_diff_files_resilient(added);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path().as_ref(), "src/new_file.rs");

        // Truncated hunk declared +1,100 with only 2 lines present still parses cleanly
        let truncated = "\
diff --git a/src/big_new.rs b/src/big_new.rs
new file mode 100644
--- /dev/null
+++ b/src/big_new.rs
@@ -0,0 +1,100 @@
+line1
+line2
";
        let trunc_files = parse_diff_files_resilient(truncated);
        assert_eq!(trunc_files.len(), 1);
        assert_eq!(trunc_files[0].path().as_ref(), "src/big_new.rs");

        // One malformed chunk must NOT wipe out valid sibling files in the same patch
        let mixed = format!("diff --git a/broken.rs b/broken.rs\n--- a/broken.rs\n+++ b/broken.rs\n@@ invalid @@\n+oops\n{added}");
        let recovered = parse_diff_files_resilient(&mixed);
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].path().as_ref(), "src/new_file.rs");
    }
}
