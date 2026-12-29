//! Right Sidebar → Changes directory-grouped Changed Files Tree with Stage/Unstage & Discard controls (`#19`).

use std::collections::BTreeMap;

use akmux_protocol::{GitDiffFileSummary, GitDiffScope};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_diff_file_tree_pane(&self, scope: &GitDiffScope, can_stage: bool, can_discard: bool, p: NeutralPalette, cx: &mut Context<Self>)
        -> impl IntoElement
    {
        let lang = self.state.language;
        let selected_file = self.state.diff_selected_file.as_deref();
        let tree_width = self.diff_tree_width_px.clamp(170.0, 440.0);

        // Group changed files by directory for clean right-pane Changes Tree (`#19`)
        let mut by_dir: BTreeMap<String, Vec<(usize, &GitDiffFileSummary)>> = BTreeMap::new();
        for (idx, f) in self.state.diff_files.iter().enumerate() {
            let dir = match f.path.rsplit_once(['/', '\\']) {
                Some((parent, _)) => parent.replace('\\', "/"),
                None => String::new(),
            };
            by_dir.entry(dir).or_default().push((idx, f));
        }

        let mut tree_list = div().id("diff-files-scroll").flex_1().min_h_0().overflow_y_scroll().p_1p5().flex().flex_col().gap_0p5();
        if selected_file.is_some() {
            tree_list = tree_list.child(
                div()
                    .id("diff-file-show-all")
                    .mb_1()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(rgb(p.secondary_btn_bg))
                    .border_1()
                    .border_color(rgb(p.secondary_btn_border))
                    .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .text_color(rgb(p.secondary_btn_fg))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.diff_selected_file = None;
                        cx.notify();
                    }))
                    .child(lucide(IconName::ArrowLeft, 11., p.text_secondary))
                    .child(format!("{} ({})", i18n::text(lang, "diff.all_files"), self.state.diff_files.len())),
            );
        }

        if self.state.diff_files.is_empty() {
            tree_list = tree_list.child(div().p_3().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "inspector.diff_empty")));
        } else {
            for (dir_path, items) in by_dir {
                if !dir_path.is_empty() {
                    tree_list = tree_list.child(
                        div()
                            .px_1p5()
                            .pt_1p5()
                            .pb_0p5()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_secondary))
                            .child(lucide(IconName::FolderOpen, 11., p.text_secondary))
                            .child(div().flex_1().min_w_0().truncate().child(dir_path)),
                    );
                }
                for (idx, f) in items {
                    let path_discard = f.path.clone();
                    let path_stage = f.path.clone();
                    let path_sel = f.path.clone();
                    let file_name = f.path.rsplit(['/', '\\']).next().unwrap_or(&f.path).to_owned();
                    let is_sel = selected_file == Some(f.path.as_str());
                    let is_staged = f.staged;
                    let status_col = match f.status.as_str() {
                        "A" | "U" | "?" | "??" => p.status_ok,
                        "D" => p.status_error,
                        _ => p.status_warn,
                    };

                    tree_list = tree_list.child(
                        div()
                            .id(SharedString::from(format!("diff-file-row-{idx}")))
                            .pl(if f.path.contains(['/', '\\']) { px(16.) } else { px(6.) })
                            .pr_1p5()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(if is_sel { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1p5()
                            .text_xs()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.state.diff_selected_file.as_deref() == Some(path_sel.as_str()) {
                                    this.state.diff_selected_file = None;
                                } else {
                                    this.state.diff_selected_file = Some(path_sel.clone());
                                }
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(status_col))
                                            .child(f.status.clone()),
                                    )
                                    .child(div().flex_1().min_w_0().text_color(rgb(p.text_primary)).truncate().child(file_name))
                                    .when(is_staged && *scope == GitDiffScope::Uncommitted, |el| {
                                        el.child(div().w(px(5.)).h(px(5.)).rounded_full().flex_shrink_0().bg(rgb(p.accent_bg)))
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .flex_shrink_0()
                                    .text_size(px(11.))
                                    .child(div().text_color(rgb(p.status_ok)).child(format!("+{}", f.additions)))
                                    .child(div().text_color(rgb(p.status_error)).child(format!("-{}", f.deletions)))
                                    .when(can_stage, |el| {
                                        el.child(
                                            div()
                                                .id(SharedString::from(format!("stage-toggle-{idx}")))
                                                .p_0p5()
                                                .rounded_sm()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(rgb(p.active_bg)))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    if is_staged {
                                                        let _ = this.state.unstage_diff_file(path_stage.clone());
                                                    } else {
                                                        let _ = this.state.stage_diff_file(path_stage.clone());
                                                    }
                                                    cx.notify();
                                                }))
                                                .child(lucide(
                                                    if is_staged { IconName::Minus } else { IconName::Plus },
                                                    11.,
                                                    if is_staged { p.text_secondary } else { p.accent_bg },
                                                )),
                                        )
                                    })
                                    .when(can_discard, |el| {
                                        el.child(
                                            div()
                                                .id(SharedString::from(format!("discard-{idx}")))
                                                .p_0p5()
                                                .rounded_sm()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(rgb(p.active_bg)))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.active_overlay = ActiveOverlay::ConfirmDiscardFile { path: path_discard.clone() };
                                                    cx.notify();
                                                }))
                                                .child(lucide(IconName::Undo2, 11., p.status_error)),
                                        )
                                    }),
                            ),
                    );
                }
            }
        }

        div()
            .w(px(tree_width))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(p.sidebar_bg))
            .flex()
            .flex_col()
            .child(
                div()
                    .px_2p5()
                    .py_1p5()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_secondary))
                    .child(match lang {
                        Language::ZhCn => format!("变更文件 ({})", self.state.diff_files.len()),
                        Language::English => format!("Changed Files ({})", self.state.diff_files.len()),
                    }),
            )
            .child(tree_list)
    }
}
