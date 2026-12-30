//! ChatGPT / Codex-style floating interactive Question card docked directly above the Composer.
//!
//! Renders single-select, multi-select, option descriptions, custom "Other" text answers,
//! secret-input hints, multi-question step navigation, and Skip/Cancel dismissal.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::animation::ease_out_cubic;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
use crate::theme::NeutralPalette;
use crate::timeline_model::find_pending_question_request;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    /// Renders the floating ChatGPT/Codex-style Question Card directly above the Composer when a turn awaits user answers.
    pub(in crate::ui) fn render_floating_question_card(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Option<AnyElement>
    {
        let (req_id, title, questions) = self.state.active_thread.as_ref().and_then(|t| find_pending_question_request(&t.turns))?;
        let lang = self.state.language;
        let total = questions.len();
        let step = self.question_card_draft.active_step.min(total.saturating_sub(1));
        let q = questions.get(step)?.clone();
        let selected_list = self.question_card_draft.selected_options.get(&q.id).cloned().unwrap_or_default();
        let using_other = self.question_card_draft.using_other.get(&q.id).copied().unwrap_or(q.options.is_empty());
        let has_answer_here = !self.question_card_draft.answers_for(&q).is_empty();
        let has_any_answer = questions.iter().any(|item| !self.question_card_draft.answers_for(item).is_empty());
        let can_submit = if step + 1 < total { has_answer_here } else { has_any_answer };
        let header_badge = if !q.header.trim().is_empty() {
            Some(q.header.clone())
        } else if !title.trim().is_empty() && title != q.question {
            Some(title)
        } else {
            None
        };

        let mut options_col = div().flex().flex_col().gap_1p5();
        let focused_idx = self.question_card_draft.focused_option_index.min(q.options.len().saturating_sub(1));
        for (oi, opt) in q.options.iter().enumerate() {
            let is_sel = selected_list.iter().any(|s| s == &opt.label);
            let is_kbd_focus = !using_other && oi == focused_idx;
            let q_click = q.clone();
            let lbl_click = opt.label.clone();
            let has_desc = !opt.description.trim().is_empty();
            let indicator: AnyElement = if q.is_multi_select {
                div()
                    .w(px(18.))
                    .h(px(18.))
                    .rounded_md()
                    .flex_shrink_0()
                    .bg(if is_sel { rgb(p.accent_bg) } else { rgb(p.card_bg) })
                    .border_1()
                    .border_color(if is_sel { rgb(p.accent_bg) } else { rgb(p.border_strong) })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(is_sel, |el| el.child(lucide(IconName::Check, 11., 0xFFFFFF)))
                    .into_any_element()
            } else {
                div()
                    .w(px(18.))
                    .h(px(18.))
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(if is_sel { rgb(p.accent_bg) } else { rgb(p.sidebar_bg) })
                    .border_1()
                    .border_color(if is_sel { rgb(p.accent_bg) } else { rgb(p.border_strong) })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if is_sel { rgb(0xFFFFFF) } else { rgb(p.text_secondary) })
                    .child(if is_sel {
                        lucide(IconName::Check, 10., 0xFFFFFF).into_any_element()
                    } else {
                        format!("{}", oi + 1).into_any_element()
                    })
                    .into_any_element()
            };

            let mut row = div()
                .id(SharedString::from(format!("qcard-opt-{step}-{oi}")))
                .px_3()
                .py_2()
                .rounded_xl()
                .cursor_pointer()
                .bg(if is_sel || is_kbd_focus { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
                .border_1()
                .border_color(if is_sel {
                    rgb(p.accent_bg)
                } else if is_kbd_focus {
                    rgb(p.border_strong)
                } else {
                    rgb(p.border)
                })
                .hover(|s| s.bg(rgb(p.hover_bg)))
                .flex()
                .gap_2p5();
            row = if has_desc { row.items_start() } else { row.items_center() };

            options_col = options_col.child(
                row.on_hover(cx.listener(move |this, entered: &bool, _, cx| {
                    if *entered && this.question_card_draft.focused_option_index != oi {
                        this.question_card_draft.focused_option_index = oi;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.question_card_draft.focused_option_index = oi;
                    this.question_card_draft.toggle_option(&q_click, &lbl_click);
                    cx.notify();
                }))
                .child(div().h(px(20.)).flex().items_center().justify_center().flex_shrink_0().child(indicator))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .line_height(px(20.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.text_primary))
                                .child(opt.label.clone()),
                        )
                        .when(has_desc, |el| el.child(div().text_xs().text_color(rgb(p.text_secondary)).child(opt.description.clone()))),
                ),
            );
        }

        if q.allow_other || q.options.is_empty() {
            let q_other = q.clone();
            let other_num = q.options.len() + 1;
            let other_box = if q.options.is_empty() {
                div().w_full().child(Input::new(&self.question_other_input)).into_any_element()
            } else {
                div()
                    .id(SharedString::from(format!("qcard-other-{step}")))
                    .px_3()
                    .py_2()
                    .rounded_xl()
                    .cursor_pointer()
                    .bg(if using_other { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
                    .border_1()
                    .border_color(if using_other { rgb(p.accent_bg) } else { rgb(p.border) })
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.question_card_draft.activate_other(&q_other);
                        this.question_other_input.update(cx, |i, cx| i.focus(window, cx));
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .child(
                                div()
                                    .w(px(18.))
                                    .h(px(18.))
                                    .rounded_full()
                                    .flex_shrink_0()
                                    .bg(if using_other { rgb(p.accent_bg) } else { rgb(p.card_bg) })
                                    .border_1()
                                    .border_color(if using_other { rgb(p.accent_bg) } else { rgb(p.border_strong) })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if using_other { rgb(0xFFFFFF) } else { rgb(p.text_secondary) })
                                    .child(format!("{other_num}")),
                            )
                            .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).child(i18n::pick(
                                lang,
                                "其他（自定义回答）",
                                "Other (custom answer)",
                            ))),
                    )
                    .when(using_other, |el| {
                        el.child(
                            div()
                                .pl_6()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .child(Input::new(&self.question_other_input)),
                        )
                    })
                    .into_any_element()
            };
            options_col = options_col.child(other_box);
        }

        let qs_for_prev = questions.clone();
        let card = div()
            .w_full()
            .min_w_0()
            .max_h(px(340.))
            .overflow_hidden()
            .mb_2()
            .rounded_2xl()
            .bg(rgb(p.card_bg))
            .border_1()
            .border_color(rgb(p.border_strong))
            .shadow_md()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_shrink_0()
                    .px_4()
                    .py_2p5()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(lucide(IconName::MessageSquare, 14., p.accent_bg))
                            .when_some(header_badge, |el, hb| {
                                el.child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(rgb(p.active_bg))
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(p.text_primary))
                                        .truncate()
                                        .child(hb),
                                )
                            })
                            .when(q.is_multi_select, |el| {
                                el.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_secondary))
                                        .child(i18n::pick(lang, "可多选", "Select all that apply")),
                                )
                            })
                            .when(q.is_secret, |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_secondary))
                                        .child(lucide(IconName::Lock, 11., p.text_secondary))
                                        .child(i18n::pick(lang, "敏感内容隐藏记录", "Hidden in history")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .when(total > 1, |el| {
                                el.child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(rgb(p.sidebar_bg))
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_secondary))
                                        .child(format!("{} / {total}", step + 1)),
                                )
                            })
                            .child(
                                div()
                                    .id("qcard-btn-dismiss")
                                    .w(px(24.))
                                    .h(px(24.))
                                    .rounded_md()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.hover_bg)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, window, cx| this.cancel_question_card(window, cx)))
                                    .child(lucide(IconName::X, 13., p.text_secondary)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px_4()
                    .py_2p5()
                    .max_h(px(230.))
                    .id("qcard-body-scroll")
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).child(q.question))
                    .child(options_col),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px_4()
                    .py_2()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(self.secondary_btn(
                                "qcard-btn-skip",
                                i18n::pick(lang, "跳过", "Skip"),
                                p,
                                cx.listener(|this, _, window, cx| this.cancel_question_card(window, cx)),
                            ))
                            .when(step > 0, |el| {
                                el.child(self.secondary_btn(
                                    "qcard-btn-prev",
                                    i18n::pick(lang, "上一题", "Back"),
                                    p,
                                    cx.listener(move |this, _, window, cx| {
                                        this.sync_active_question_custom_text(cx);
                                        this.question_card_draft.active_step = step.saturating_sub(1);
                                        this.sync_question_input_for_active_step(&qs_for_prev, window, cx);
                                        cx.notify();
                                    }),
                                ))
                            }),
                    )
                    .child(
                        div()
                            .id("qcard-btn-next-submit")
                            .h_8()
                            .px_3p5()
                            .rounded_lg()
                            .cursor_pointer()
                            .bg(if can_submit { rgb(p.primary_btn_bg) } else { rgb(p.secondary_btn_bg) })
                            .border_1()
                            .border_color(if can_submit { rgb(p.border_strong) } else { rgb(p.border) })
                            .hover(move |s| s.bg(if can_submit { rgb(p.primary_btn_hover) } else { rgb(p.secondary_btn_hover) }))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if can_submit { rgb(p.primary_btn_fg) } else { rgb(p.text_secondary) })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if can_submit {
                                    this.advance_or_submit_question_card(window, cx);
                                }
                            }))
                            .child(if step + 1 < total {
                                i18n::pick(lang, "下一题", "Next")
                            } else {
                                i18n::pick(lang, "提交回答", "Submit")
                            })
                            .when(step + 1 < total, |el| {
                                el.child(lucide(IconName::ArrowRight, 12., if can_submit { p.primary_btn_fg } else { p.text_secondary }))
                            }),
                    ),
            );

        if self.state.preferences.effective_reduce_motion() {
            Some(card.into_any_element())
        } else {
            Some(
                card.with_animation(
                    SharedString::from(format!("qcard-enter-{req_id}")),
                    Animation::new(Duration::from_millis(160)).with_easing(ease_out_cubic),
                    |el, delta| el.opacity(0.2 + 0.8 * delta).mb(px(8.0 - (1.0 - delta) * 6.0)),
                )
                .into_any_element(),
            )
        }
    }
}
