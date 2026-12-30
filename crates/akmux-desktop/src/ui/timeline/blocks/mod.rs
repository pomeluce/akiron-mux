//! Individual Timeline Display Block renderers (`TL-06`~`TL-11`, `D5`, `D11`).

mod activity;
mod edited_files;
mod status_cards;
mod user_message;
mod user_message_editor;

use gpui_kit::*;

use self::status_cards::CompactDividerProps;
use crate::i18n;
use crate::theme::NeutralPalette;
use crate::timeline_model::{wrap_long_unbroken_lines, TimelineDisplayBlock};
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
                let stream_fade = is_streaming && !self.state.preferences.effective_reduce_motion();
                let md_view = self.render_rich_markdown(SharedString::from(format!("md-{id}")), markdown.clone(), stream_fade, p, cx);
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
