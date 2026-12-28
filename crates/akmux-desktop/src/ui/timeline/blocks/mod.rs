//! Individual Timeline Display Block renderers (`TL-06`~`TL-11`, `D5`, `D11`).

mod activity;
mod edited_files;
mod status_cards;

use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use self::status_cards::CompactDividerProps;
use crate::i18n;
use crate::theme::NeutralPalette;
use crate::timeline_model::{wrap_long_unbroken_lines, TimelineDisplayBlock};
use crate::ui::icons::lucide;
use crate::ui::timeline::{compact_single_line, localized_approval_resolution_label};
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(in crate::ui) fn render_display_block(&self, thread_id: &str, block: &TimelineDisplayBlock, is_streaming: bool, p: NeutralPalette, cx: &mut Context<Self>) -> AnyElement
    {
        let lang = self.state.language;
        let copied_msg = i18n::text(lang, "toast.copied");

        match block {
            TimelineDisplayBlock::UserMessage {
                id,
                text,
                attachments,
                browser_annotations,
            } => {
                let text_for_copy = text.clone();
                let mut chips = div().flex().flex_wrap().gap_1();
                for a in attachments {
                    chips = chips.child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .bg(rgb(p.card_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(rgb(p.text_secondary))
                            .child(lucide(IconName::Paperclip, 11., p.text_secondary))
                            .child(a.file_name.clone()),
                    );
                }
                for b in browser_annotations {
                    chips = chips.child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .bg(rgb(p.card_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(rgb(p.text_secondary))
                            .child(lucide(IconName::Crosshair, 11., p.text_secondary))
                            .child(b.selector.clone()),
                    );
                }
                let has_chips = !attachments.is_empty() || !browser_annotations.is_empty();

                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap_1()
                    .child(
                        div()
                            .max_w(px(580.))
                            .px_4()
                            .py_2p5()
                            .rounded_2xl()
                            .bg(rgb(p.active_bg))
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .when(has_chips, |el| el.child(chips))
                            .child(
                                div()
                                    .text_color(rgb(p.text_primary))
                                    .child(self.render_markdown_view(SharedString::from(format!("user-md-{id}")), text.clone(), p, cx)),
                            ),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("copy-user-{id}")))
                            .px_1p5()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(rgb(p.text_secondary))
                            .hover(|s| s.text_color(rgb(p.text_primary)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.copy_to_clipboard(text_for_copy.clone(), copied_msg, cx);
                            }))
                            .child(i18n::text(lang, "timeline.copy")),
                    )
                    .into_any_element()
            }
            TimelineDisplayBlock::CompactDivider {
                id,
                status,
                label,
                detail,
                retry_command,
            } => self.render_compact_divider(
                CompactDividerProps {
                    id,
                    status: *status,
                    label,
                    detail: detail.as_deref(),
                    retry_command: retry_command.as_deref(),
                },
                p,
                cx,
            ),
            TimelineDisplayBlock::ActivityGroup {
                group_id,
                summary_label,
                is_running,
                steps,
            } => self.render_activity_group(group_id, summary_label, *is_running, steps, p, cx),
            TimelineDisplayBlock::AssistantMarkdown { id, markdown } => {
                let copy_md = markdown.clone();
                let mut md_view = self.render_markdown_view(SharedString::from(format!("md-{id}")), markdown.clone(), p, cx);
                if is_streaming && !self.state.preferences.effective_reduce_motion() {
                    md_view = md_view.stream_fade(true);
                }
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().w_full().min_w_0().text_color(rgb(p.text_primary)).child(md_view))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .id(SharedString::from(format!("copy-md-{id}")))
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(rgb(p.text_secondary))
                                    .hover(|s| s.text_color(rgb(p.text_primary)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.copy_to_clipboard(copy_md.clone(), copied_msg, cx);
                                    }))
                                    .child(i18n::text(lang, "timeline.copy")),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("fork-md-{id}")))
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(rgb(p.text_secondary))
                                    .hover(|s| s.text_color(rgb(p.text_primary)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let _ = this.state.fork_active_thread();
                                        cx.notify();
                                    }))
                                    .child(i18n::text(lang, "timeline.fork")),
                            ),
                    )
                    .into_any_element()
            }
            TimelineDisplayBlock::EditedFilesCard {
                turn_id,
                files,
                total_additions,
                total_deletions,
            } => self.render_edited_files_card(thread_id, turn_id, files, *total_additions, *total_deletions, p, cx),
            TimelineDisplayBlock::ApprovalRequest { title, resolution, .. } => {
                // Resolved approvals render as an ultra-compact single-line inline status row
                // rather than a full bordered card so completed approvals never bloat timeline height (`#2`).
                let one_line = compact_single_line(title, 72);
                if let Some(res) = resolution {
                    let is_denied = matches!(
                        res.option_id.as_str(),
                        "deny" | "deny_once" | "deny_always" | "decline" | "reject_once" | "reject_always" | "cancel"
                    );
                    let res_col = if is_denied { p.status_error } else { p.status_ok };
                    let res_label = localized_approval_resolution_label(&res.option_id, lang);
                    return div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .py_0p5()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .child(lucide(if is_denied { IconName::X } else { IconName::Check }, 11., res_col))
                        .child(div().flex_shrink_0().font_weight(FontWeight::MEDIUM).text_color(rgb(res_col)).child(res_label))
                        .when(!one_line.is_empty(), |el| {
                            el.child(div().flex_shrink_0().text_color(rgb(p.text_secondary)).child("·"))
                                .child(div().flex_1().min_w_0().truncate().text_color(rgb(p.text_secondary)).child(one_line))
                        })
                        .into_any_element();
                }
                // Unresolved approvals float directly above the Composer (`approval_card.rs`).
                div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .py_0p5()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .text_color(rgb(p.status_warn))
                    .child(lucide(IconName::ShieldAlert, 11., p.status_warn))
                    .child(div().flex_1().min_w_0().truncate().child(one_line))
                    .into_any_element()
            }
            TimelineDisplayBlock::QuestionSummary { title, questions, resolution, .. } => self.render_question_summary(title, questions, resolution, p),
            TimelineDisplayBlock::BrowserSnapshot { url, console_errors_count, .. } => div()
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .px_3()
                .py_2()
                .rounded_lg()
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.sidebar_bg))
                .text_xs()
                .text_color(rgb(p.text_secondary))
                .child(format!("◎ {url} (errors: {console_errors_count})"))
                .into_any_element(),
            TimelineDisplayBlock::SystemNotice { message, .. } => div()
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .px_3()
                .py_1p5()
                .rounded_md()
                .bg(rgb(p.sidebar_bg))
                .text_xs()
                .text_color(rgb(p.text_secondary))
                .child(wrap_long_unbroken_lines(message, 84))
                .into_any_element(),
            TimelineDisplayBlock::TurnError { message, .. } => div()
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .px_3()
                .py_2()
                .rounded_lg()
                .border_1()
                .border_color(rgb(p.status_error))
                .bg(rgb(p.sidebar_bg))
                .text_xs()
                .text_color(rgb(p.status_error))
                .child(i18n::format_error_message(message, lang))
                .into_any_element(),
        }
    }
}
