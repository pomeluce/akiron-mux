//! Individual Timeline Display Block renderers (`TL-06`~`TL-11`, `D5`, `D11`).

mod activity;
mod edited_files;
mod status_cards;
mod user_message;
mod user_message_editor;

use akmux_protocol::NoticeLevel;
use gpui_kit::assets::IconName;
use gpui_kit::*;

use self::status_cards::CompactDividerProps;
use crate::i18n;
use crate::theme::NeutralPalette;
use crate::timeline_model::{is_quota_or_rate_limit_text, is_standalone_quota_alert_markdown, wrap_long_unbroken_lines, TimelineDisplayBlock};
use crate::ui::icons::lucide;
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
                turn_id,
                text,
                attachments,
                browser_annotations,
                branch_info,
            } => self.render_user_message_block(thread_id, id, turn_id, text, attachments, browser_annotations, branch_info.as_ref(), copied_msg, p, cx),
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
                let is_quota_alert = is_standalone_quota_alert_markdown(markdown);
                let body_el: AnyElement = if is_quota_alert {
                    div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(p.status_error))
                        .bg(rgb(p.diff_del_bg))
                        .flex()
                        .items_start()
                        .gap_2()
                        .text_xs()
                        .text_color(rgb(p.status_error))
                        .child(div().pt_0p5().flex_shrink_0().child(lucide(IconName::TriangleAlert, 13., p.status_error)))
                        .child(div().flex_1().min_w_0().child(wrap_long_unbroken_lines(markdown.trim(), 84)))
                        .into_any_element()
                } else {
                    let stream_fade = is_streaming && !self.state.preferences.effective_reduce_motion();
                    let md_view = self.render_rich_markdown(SharedString::from(format!("md-{id}")), markdown.clone(), stream_fade, p, cx);
                    div().w_full().min_w_0().text_color(rgb(p.text_primary)).child(md_view).into_any_element()
                };
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(body_el)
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
            TimelineDisplayBlock::SystemNotice { level, message, .. } => {
                let is_err = *level == NoticeLevel::Error || is_quota_or_rate_limit_text(message);
                let is_warn = !is_err && *level == NoticeLevel::Warning;
                let (fg, border_col, bg_col, icon) = if is_err {
                    (p.status_error, p.status_error, p.diff_del_bg, IconName::TriangleAlert)
                } else if is_warn {
                    (p.status_warn, p.status_warn, p.sidebar_bg, IconName::TriangleAlert)
                } else {
                    (p.text_secondary, p.border, p.sidebar_bg, IconName::Info)
                };
                let display_msg = if is_err && is_quota_or_rate_limit_text(message) {
                    i18n::format_error_message(message, lang)
                } else {
                    wrap_long_unbroken_lines(message, 84)
                };
                div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(border_col))
                    .bg(rgb(bg_col))
                    .flex()
                    .items_start()
                    .gap_2()
                    .text_xs()
                    .text_color(rgb(fg))
                    .child(div().pt_0p5().flex_shrink_0().child(lucide(icon, 13., fg)))
                    .child(div().flex_1().min_w_0().child(display_msg))
                    .into_any_element()
            }
            TimelineDisplayBlock::TurnError { message, .. } => div()
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .px_3()
                .py_2()
                .rounded_lg()
                .border_1()
                .border_color(rgb(p.status_error))
                .bg(rgb(p.diff_del_bg))
                .flex()
                .items_start()
                .gap_2()
                .text_xs()
                .text_color(rgb(p.status_error))
                .child(div().pt_0p5().flex_shrink_0().child(lucide(IconName::TriangleAlert, 13., p.status_error)))
                .child(div().flex_1().min_w_0().child(i18n::format_error_message(message, lang)))
                .into_any_element(),
        }
    }
}
