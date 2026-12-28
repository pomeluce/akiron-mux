//! ChatGPT-style aggregated per-turn Edited Files summary card (`2h`, `#2`).

use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::theme::NeutralPalette;
use crate::timeline_model::EditedFileEntry;
use crate::ui::icons::lucide;
use crate::ui::{ActiveOverlay, AkironMuxApp};

/// Show up to 6 edited files directly; when > 6 files changed in a turn, show the first 5
/// plus a compact expand/collapse toggle row so long file lists never overwhelm the timeline (`#2`).
const MAX_EDITED_FILES_INLINE: usize = 6;
const COLLAPSED_EDITED_FILES_COUNT: usize = 5;

pub(crate) fn visible_edited_file_count(total: usize, expanded: bool) -> usize
{
    if expanded || total <= MAX_EDITED_FILES_INLINE {
        total
    } else {
        COLLAPSED_EDITED_FILES_COUNT
    }
}

impl AkironMuxApp
{
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui) fn render_edited_files_card(
        &self,
        thread_id: &str,
        turn_id: &str,
        files: &[EditedFileEntry],
        total_additions: u32,
        total_deletions: u32,
        p: NeutralPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement
    {
        let lang = self.state.language;
        let file_count = files.len();
        let expanded = self.expanded_edited_file_cards.contains(turn_id);
        let visible_count = visible_edited_file_count(file_count, expanded);
        let hidden_count = file_count.saturating_sub(visible_count);
        let can_collapse = file_count > MAX_EDITED_FILES_INLINE;

        let edited_title = match lang {
            Language::ZhCn => format!("已编辑 {file_count} 个文件"),
            Language::English => format!("Edited {file_count} {}", if file_count == 1 { "file" } else { "files" }),
        };
        let tid_for_undo = thread_id.to_owned();
        let turn_for_undo = turn_id.to_owned();
        let turn_for_stats = turn_id.to_owned();
        let turn_for_view = turn_id.to_owned();
        let turn_for_toggle = turn_id.to_owned();
        let is_hovered = self.hovered_edited_card_turn.as_deref() == Some(turn_id);
        let turn_for_hover = turn_id.to_owned();

        let mut rows = div().flex().flex_col();
        for (idx, f) in files.iter().take(visible_count).enumerate() {
            let fpath = f.path.clone();
            let fpath_click = f.path.clone();
            let turn_for_file = turn_id.to_owned();
            let adds = f.additions;
            let dels = f.deletions;
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("ecard-file-{turn_id}-{idx}")))
                    .px_3p5()
                    .py_2()
                    .cursor_pointer()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.open_changes_for_turn(turn_for_file.clone(), Some(fpath_click.clone()));
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(lucide(IconName::FileText, 13., p.text_secondary))
                            .child(div().flex_1().min_w_0().text_xs().text_color(rgb(p.text_primary)).truncate().child(fpath)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .child(div().text_color(rgb(p.status_ok)).child(format!("+{adds}")))
                            .child(div().text_color(rgb(p.status_error)).child(format!("-{dels}"))),
                    ),
            );
        }

        if can_collapse {
            let toggle_label = if expanded {
                match lang {
                    Language::ZhCn => "收起文件列表".to_owned(),
                    Language::English => "Show fewer files".to_owned(),
                }
            } else {
                match lang {
                    Language::ZhCn => format!("展开其余 {hidden_count} 个文件"),
                    Language::English => format!("Show {hidden_count} more {}", if hidden_count == 1 { "file" } else { "files" }),
                }
            };
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("ecard-toggle-{turn_id}")))
                    .px_3p5()
                    .py_1p5()
                    .cursor_pointer()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(p.sidebar_bg))
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_1p5()
                    .text_xs()
                    .text_color(rgb(p.text_secondary))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.expanded_edited_file_cards.remove(&turn_for_toggle) {
                            this.expanded_edited_file_cards.insert(turn_for_toggle.clone());
                        }
                        cx.notify();
                    }))
                    .child(lucide(if expanded { IconName::ChevronUp } else { IconName::ChevronDown }, 12., p.text_secondary))
                    .child(toggle_label),
            );
        }

        // Exact ChatGPT Edited Files summary card (`2h`):
        // [±] 已编辑 N 个文件                        [撤销] [查看变更]
        //     +150 -28 (hover reveals / highlights 查看变更)
        // ────────────────────────────────────────────────────────────
        // path/to/file                                       +9 -0
        div()
            .id(SharedString::from(format!("edited-files-card-{turn_id}")))
            .rounded_xl()
            .bg(rgb(p.card_bg))
            .border_1()
            .border_color(rgb(p.border))
            .overflow_hidden()
            .flex()
            .flex_col()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    if this.hovered_edited_card_turn.as_deref() != Some(turn_for_hover.as_str()) {
                        this.hovered_edited_card_turn = Some(turn_for_hover.clone());
                        cx.notify();
                    }
                } else if this.hovered_edited_card_turn.as_deref() == Some(turn_for_hover.as_str()) {
                    this.hovered_edited_card_turn = None;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .px_3p5()
                    .py_2p5()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .min_w_0()
                            // Stacked +/- Diff badge icon (`2h`)
                            .child(
                                div()
                                    .w(px(28.))
                                    .h(px(28.))
                                    .rounded_lg()
                                    .bg(rgb(p.sidebar_bg))
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(lucide(IconName::Diff, 15., p.text_primary)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).child(edited_title))
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("ecard-stats-{turn_id}")))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .text_xs()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.state.open_changes_for_turn(turn_for_stats.clone(), None);
                                                cx.notify();
                                            }))
                                            .child(div().text_color(rgb(p.status_ok)).child(format!("+{total_additions}")))
                                            .child(div().text_color(rgb(p.status_error)).child(format!("-{total_deletions}")))
                                            .when(is_hovered, |el| {
                                                el.child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap_0p5()
                                                        .text_xs()
                                                        .text_color(rgb(p.text_secondary))
                                                        .child(format!("· {}", i18n::text(lang, "timeline.view_changes")))
                                                        .child(lucide(IconName::ChevronRight, 11., p.text_secondary)),
                                                )
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .id(SharedString::from(format!("ecard-undo-{turn_id}")))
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
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.active_overlay = ActiveOverlay::ConfirmUndoTurnEdits {
                                            thread_id: tid_for_undo.clone(),
                                            turn_id: turn_for_undo.clone(),
                                            file_count,
                                        };
                                        cx.notify();
                                    }))
                                    .child(lucide(IconName::Undo2, 12., p.text_secondary))
                                    .child(i18n::text(lang, "timeline.undo")),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("ecard-view-{turn_id}")))
                                    .h(px(28.))
                                    .px_2p5()
                                    .rounded_lg()
                                    .cursor_pointer()
                                    .bg(if is_hovered { rgb(p.primary_btn_bg) } else { rgb(p.secondary_btn_bg) })
                                    .border_1()
                                    .border_color(if is_hovered { rgb(p.border_strong) } else { rgb(p.secondary_btn_border) })
                                    .hover(move |s| s.bg(rgb(p.primary_btn_hover)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(rgb(p.primary_btn_fg))
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.state.open_changes_for_turn(turn_for_view.clone(), None);
                                        cx.notify();
                                    }))
                                    .child(i18n::text(lang, "timeline.view_changes")),
                            ),
                    ),
            )
            .child(rows)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests
{
    use super::visible_edited_file_count;

    #[test]
    fn collapses_edited_files_card_only_when_more_than_six_files()
    {
        assert_eq!(visible_edited_file_count(1, false), 1);
        assert_eq!(visible_edited_file_count(5, false), 5);
        assert_eq!(visible_edited_file_count(6, false), 6);
        assert_eq!(visible_edited_file_count(7, false), 5);
        assert_eq!(visible_edited_file_count(18, false), 5);
        assert_eq!(visible_edited_file_count(18, true), 18);
    }
}
