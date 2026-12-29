//! Inline user message editing & ChatGPT-style sibling branch switcher UI (`< 2 / 2 >`).

use akmux_protocol::{TurnBranchInfo, TurnStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Enter, Escape, Textarea};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
use crate::state::ToastLevel;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(in crate::ui) fn start_editing_user_message(&mut self, thread_id: &str, turn_id: &str, current_text: &str, window: &mut Window, cx: &mut Context<Self>)
    {
        let is_running = self
            .state
            .active_thread
            .as_ref()
            .filter(|t| t.summary.id == thread_id)
            .is_some_and(|t| matches!(t.summary.active_turn_status, Some(TurnStatus::Running | TurnStatus::WaitingApproval)));
        if is_running {
            self.state.push_toast(ToastLevel::Warning, i18n::text(self.state.language, "toast.stop_turn_before_branch"));
            cx.notify();
            return;
        }
        self.editing_message_target = Some((thread_id.to_owned(), turn_id.to_owned()));
        let val = current_text.to_owned();
        self.message_edit_input.update(cx, |i, cx| {
            i.set_value(val, window, cx);
            i.focus(window, cx);
        });
        cx.notify();
    }

    pub(in crate::ui) fn cancel_editing_user_message(&mut self, cx: &mut Context<Self>)
    {
        if self.editing_message_target.take().is_some() {
            cx.notify();
        }
    }

    pub(in crate::ui) fn commit_editing_user_message(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let Some((thread_id, turn_id)) = self.editing_message_target.clone() else {
            return;
        };
        let edited = self.message_edit_input.read(cx).value().trim().to_owned();
        if edited.is_empty() {
            return;
        }
        if self.state.edit_and_resend_turn(&thread_id, &turn_id, edited).is_ok() {
            self.editing_message_target = None;
            self.streaming_reveal.reset();
            self.message_edit_input.update(cx, |i, cx| i.set_value("", window, cx));
        }
        cx.notify();
    }

    pub(in crate::ui) fn switch_turn_branch_ui(&mut self, thread_id: &str, target_turn_id: &str, cx: &mut Context<Self>)
    {
        self.editing_message_target = None;
        if self.state.switch_turn_branch(thread_id, target_turn_id).is_ok() {
            self.streaming_reveal.reset();
        }
        cx.notify();
    }

    pub(in crate::ui::timeline::blocks) fn render_turn_branch_switcher(
        &self,
        thread_id: &str,
        id: &str,
        bi: &TurnBranchInfo,
        p: NeutralPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement
    {
        let prev_tid = bi.prev_turn_id.clone();
        let next_tid = bi.next_turn_id.clone();
        let tid_prev = thread_id.to_owned();
        let tid_next = thread_id.to_owned();
        let has_prev = prev_tid.is_some();
        let has_next = next_tid.is_some();
        let label = format!("{} / {}", bi.sibling_index, bi.sibling_count);

        div()
            .flex()
            .items_center()
            .gap_0p5()
            .px_1()
            .py_0p5()
            .rounded_md()
            .bg(rgb(p.hover_bg))
            .text_xs()
            .text_color(rgb(p.text_secondary))
            .child(
                div()
                    .id(SharedString::from(format!("branch-prev-{id}")))
                    .p_0p5()
                    .rounded_sm()
                    .when(has_prev, |b| b.cursor_pointer().hover(|s| s.bg(rgb(p.active_bg))))
                    .when(!has_prev, |b| b.opacity(0.35))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(ref target) = prev_tid {
                            this.switch_turn_branch_ui(&tid_prev, target, cx);
                        }
                    }))
                    .child(lucide(IconName::ChevronLeft, 12., p.text_secondary)),
            )
            .child(div().px_1().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).child(label))
            .child(
                div()
                    .id(SharedString::from(format!("branch-next-{id}")))
                    .p_0p5()
                    .rounded_sm()
                    .when(has_next, |b| b.cursor_pointer().hover(|s| s.bg(rgb(p.active_bg))))
                    .when(!has_next, |b| b.opacity(0.35))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(ref target) = next_tid {
                            this.switch_turn_branch_ui(&tid_next, target, cx);
                        }
                    }))
                    .child(lucide(IconName::ChevronRight, 12., p.text_secondary)),
            )
            .into_any_element()
    }

    pub(in crate::ui::timeline::blocks) fn render_user_message_inline_editor(&self, id: &str, p: NeutralPalette, cx: &mut Context<Self>) -> AnyElement
    {
        let lang = self.state.language;
        let submit_hint = if cfg!(target_os = "macos") { "⌘+Enter" } else { "Ctrl+Enter" };
        let empty = self.message_edit_input.read(cx).value().trim().is_empty();
        div()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_end()
            .child(
                div()
                    .w_full()
                    .max_w(px(620.))
                    .px_3p5()
                    .py_2p5()
                    .rounded_2xl()
                    .bg(rgb(p.card_bg))
                    .border_1()
                    .border_color(rgb(p.accent_bg))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                        this.cancel_editing_user_message(cx);
                        cx.stop_propagation();
                    }))
                    .capture_action(cx.listener(|this, act: &Enter, window, cx| {
                        if act.secondary {
                            this.commit_editing_user_message(window, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(Textarea::new(&self.message_edit_input).bordered(false).appearance(false))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(div().text_xs().text_color(rgb(p.text_secondary)).child(submit_hint))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("cancel-edit-{id}")))
                                            .px_2p5()
                                            .py_1()
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(rgb(p.border))
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(rgb(p.text_secondary))
                                            .hover(|s| s.bg(rgb(p.hover_bg)).text_color(rgb(p.text_primary)))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.cancel_editing_user_message(cx);
                                            }))
                                            .child(i18n::text(lang, "action.cancel")),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("submit-edit-{id}")))
                                            .px_3()
                                            .py_1()
                                            .rounded_lg()
                                            .bg(rgb(if empty { p.hover_bg } else { p.accent_bg }))
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(if empty { p.text_secondary } else { p.accent_fg }))
                                            .when(!empty, |el| {
                                                el.cursor_pointer().on_click(cx.listener(|this, _, window, cx| {
                                                    this.commit_editing_user_message(window, cx);
                                                }))
                                            })
                                            .child(i18n::text(lang, "timeline.save_and_send")),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}
