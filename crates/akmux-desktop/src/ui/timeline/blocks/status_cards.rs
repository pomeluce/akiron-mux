//! Dynamic compaction status divider and resolved interactive Q&A summary cards.

use std::time::Duration;

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
use crate::theme::NeutralPalette;
use crate::timeline_model::CompactStatus;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

pub(super) struct CompactDividerProps<'a>
{
    pub id: &'a str,
    pub status: CompactStatus,
    pub label: &'a str,
    pub detail: Option<&'a str>,
    pub retry_command: Option<&'a str>,
}

impl AkironMuxApp
{
    pub(super) fn render_compact_divider(&self, props: CompactDividerProps<'_>, p: NeutralPalette, cx: &mut Context<Self>) -> AnyElement
    {
        let CompactDividerProps {
            id,
            status,
            label,
            detail,
            retry_command,
        } = props;
        let lang = self.state.language;
        let reduce = self.state.preferences.effective_reduce_motion();
        let can_retry = retry_command.is_some()
            && self
                .state
                .active_thread
                .as_ref()
                .is_some_and(|t| !t.locked_in_other_app && t.summary.active_turn_status != Some(TurnStatus::Running));

        let (line_col, pill_border, text_col) = match status {
            CompactStatus::Queued => (p.border, p.border, p.text_secondary),
            CompactStatus::Running => (p.border_strong, p.accent_bg, p.text_primary),
            CompactStatus::Completed => (p.border, p.border, p.text_secondary),
            CompactStatus::Cancelled => (p.border, p.status_warn, p.status_warn),
            CompactStatus::Failed => (p.status_error, p.status_error, p.status_error),
        };

        let leading: AnyElement = match status {
            CompactStatus::Queued => lucide(IconName::Clock, 12., p.text_secondary).into_any_element(),
            CompactStatus::Running => {
                let icon = div().flex().items_center().child(lucide(IconName::LoaderCircle, 12., p.accent_bg));
                if reduce {
                    icon.into_any_element()
                } else {
                    icon.with_animation(
                        SharedString::from(format!("cmp-pulse-{id}")),
                        Animation::new(Duration::from_millis(1100))
                            .repeat()
                            .with_easing(|t| 0.5 - 0.5 * (t * std::f32::consts::TAU).cos()),
                        |el, delta| el.opacity(0.35 + 0.65 * delta),
                    )
                    .into_any_element()
                }
            }
            CompactStatus::Completed => lucide(IconName::Check, 12., p.status_ok).into_any_element(),
            CompactStatus::Cancelled => lucide(IconName::TriangleAlert, 12., p.status_warn).into_any_element(),
            CompactStatus::Failed => lucide(IconName::TriangleAlert, 12., p.status_error).into_any_element(),
        };

        let mut pill = div()
            .px_2p5()
            .py_1()
            .rounded_full()
            .bg(if status == CompactStatus::Completed { rgb(p.canvas_bg) } else { rgb(p.sidebar_bg) })
            .when(status != CompactStatus::Completed, |el| el.border_1().border_color(rgb(pill_border)))
            .flex()
            .items_center()
            .gap_1p5()
            .text_xs()
            .text_color(rgb(text_col))
            .child(leading)
            .child(label.to_owned());

        if status == CompactStatus::Completed {
            if let Some(tok_delta) = detail.filter(|s| !s.trim().is_empty()) {
                pill = pill.child(div().text_size(px(11.)).text_color(rgb(p.text_secondary)).child(format!("· {tok_delta}")));
            }
        }

        if can_retry {
            if let Some(cmd) = retry_command {
                let cmd_owned = cmd.to_owned();
                pill = pill.child(
                    div()
                        .id(SharedString::from(format!("cmp-retry-{id}")))
                        .ml_1()
                        .px_2()
                        .py_0p5()
                        .rounded_full()
                        .cursor_pointer()
                        .bg(rgb(p.secondary_btn_bg))
                        .border_1()
                        .border_color(rgb(p.secondary_btn_border))
                        .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.secondary_btn_fg))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ = this.state.submit_composer_input(cmd_owned.clone());
                            cx.notify();
                        }))
                        .child(lucide(IconName::RotateCw, 10., p.secondary_btn_fg))
                        .child(i18n::text(lang, "timeline.compact_retry")),
                );
            }
        }

        let failure_detail = if status == CompactStatus::Failed {
            detail.filter(|s| !s.trim().is_empty()).map(|s| i18n::format_error_message(s, lang))
        } else {
            None
        };

        div()
            .my_2()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().flex_1().h(px(1.)).bg(rgb(line_col)))
                    .child(pill)
                    .child(div().flex_1().h(px(1.)).bg(rgb(line_col))),
            )
            .when_some(failure_detail, |el, msg| {
                el.child(div().max_w(px(540.)).text_center().text_size(px(11.)).text_color(rgb(p.status_error)).child(msg))
            })
            .into_any_element()
    }

    pub(super) fn render_question_summary(&self, title: &str, questions: &[UserQuestionItem], resolution: &QuestionResolution, p: NeutralPalette) -> AnyElement
    {
        let lang = self.state.language;
        let status_label = if resolution.cancelled {
            i18n::pick(lang, "已跳过", "Skipped")
        } else {
            i18n::pick(lang, "已回答", "Answered")
        };
        let status_col = if resolution.cancelled { p.text_secondary } else { p.status_ok };
        let heading = if title.trim().is_empty() { i18n::pick(lang, "澄清问题", "Question") } else { title };

        let mut card = div()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .px_3p5()
            .py_2p5()
            .rounded_xl()
            .bg(rgb(p.sidebar_bg))
            .border_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_col()
            .gap_2()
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
                            .gap_1p5()
                            .min_w_0()
                            .child(lucide(IconName::MessageSquare, 12., p.text_secondary))
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text_primary))
                                    .child(heading.to_owned()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .flex_shrink_0()
                            .text_size(px(11.))
                            .text_color(rgb(status_col))
                            .child(lucide(if resolution.cancelled { IconName::X } else { IconName::Check }, 11., status_col))
                            .child(status_label),
                    ),
            );

        if !resolution.cancelled {
            let mut rows = div().flex().flex_col().gap_1p5();
            for q in questions {
                let ans_list = resolution.answers.iter().find(|a| a.question_id == q.id).map(|a| a.answers.as_slice()).unwrap_or(&[]);
                let display_ans = if q.is_secret && !ans_list.is_empty() {
                    "••••••".to_owned()
                } else if ans_list.is_empty() {
                    i18n::pick(lang, "未填写", "No answer").to_owned()
                } else {
                    ans_list.join(" · ")
                };
                rows = rows.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_baseline()
                        .justify_between()
                        .gap_2()
                        .text_xs()
                        .child(div().text_color(rgb(p.text_secondary)).child(q.question.clone()))
                        .child(
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded_md()
                                .bg(rgb(p.card_bg))
                                .border_1()
                                .border_color(rgb(p.border))
                                .text_color(rgb(p.text_primary))
                                .font_weight(FontWeight::MEDIUM)
                                .child(display_ans),
                        ),
                );
            }
            card = card.child(rows);
        }

        card.into_any_element()
    }
}
