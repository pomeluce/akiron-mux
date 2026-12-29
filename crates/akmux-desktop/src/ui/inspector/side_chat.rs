//! Independent Side Chat tab inside the ChatGPT Right Sidebar (`2f`).
//!
//! Renders a complete secondary conversation timeline + composer inside the right-sidebar tab
//! without switching or mutating the main active conversation thread.

use akmux_protocol::{ApprovalPermissionMode, TurnStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{MoveUp, Textarea};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::theme::NeutralPalette;
use crate::ui::icons::{agent_icon, lucide};
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(crate) fn submit_side_chat_from_ui(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let text = self.side_chat_input.read(cx).value().to_string();
        if text.trim().is_empty() {
            return;
        }
        if self.state.send_side_chat_turn(text).is_ok() {
            self.side_chat_input.update(cx, |i, cx| i.set_value("", window, cx));
        }
        cx.notify();
    }

    pub(super) fn render_side_chat_inspector(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let side_thread = self.state.side_chat_thread.as_ref();
        let is_running = side_thread.and_then(|t| t.summary.active_turn_status).is_some_and(|s| s == TurnStatus::Running);
        let selected_agent = self.state.selected_side_chat_agent();
        let model_label = self.format_agent_model_pill_label(
            selected_agent,
            self.state.selected_side_chat_model().as_deref(),
            self.state.selected_side_chat_thinking().as_deref(),
        );
        let perm_mode = self.state.selected_side_chat_permission();
        let (perm_icon, perm_label) = match (perm_mode, lang) {
            (ApprovalPermissionMode::Plan, Language::ZhCn) => (IconName::Eye, "规划"),
            (ApprovalPermissionMode::Plan, Language::English) => (IconName::Eye, "Plan"),
            (ApprovalPermissionMode::Ask, Language::ZhCn) => (IconName::Shield, "按需审批"),
            (ApprovalPermissionMode::Ask, Language::English) => (IconName::Shield, "Ask"),
            (ApprovalPermissionMode::AutoEdit, Language::ZhCn) => (IconName::FilePen, "自动"),
            (ApprovalPermissionMode::AutoEdit, Language::English) => (IconName::FilePen, "Auto"),
            (ApprovalPermissionMode::FullAccess, Language::ZhCn) => (IconName::ShieldAlert, "完全访问"),
            (ApprovalPermissionMode::FullAccess, Language::English) => (IconName::ShieldAlert, "Full access"),
        };

        let header = div()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.sidebar_bg))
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
                    .when_some(selected_agent, |el, a| el.child(agent_icon(a, 14., p)))
                    .child(
                        div().text_xs().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).truncate().child(
                            side_thread
                                .map(|t| t.summary.title.clone())
                                .unwrap_or_else(|| i18n::text(lang, "right.side_chat").to_owned()),
                        ),
                    ),
            )
            .child(
                div()
                    .id("btn-side-chat-reset")
                    .px_2()
                    .py_0p5()
                    .rounded_md()
                    .cursor_pointer()
                    .border_1()
                    .border_color(rgb(p.border))
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(rgb(p.text_secondary))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.state.reset_side_chat();
                        this.side_chat_streaming_reveal.reset();
                        this.side_chat_input.update(cx, |i, cx| {
                            i.set_value("", window, cx);
                            i.focus(window, cx);
                        });
                        cx.notify();
                    }))
                    .child(lucide(IconName::SquarePen, 12., p.text_secondary))
                    .child(i18n::text(lang, "side_chat.new")),
            );

        let mut timeline = div()
            .id("side-chat-scroll")
            .track_scroll(&self.side_chat_scroll_handle)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .bg(rgb(p.canvas_bg))
            .p_4()
            .flex()
            .flex_col()
            .gap_3();

        if let Some(thread) = side_thread {
            let blocks = self
                .side_chat_streaming_reveal
                .build_display_blocks(&thread.turns, self.state.preferences.activity_display_mode, lang);
            if blocks.is_empty() {
                timeline = timeline.child(div().p_4().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "side_chat.empty")));
            } else {
                let last_idx = blocks.len().saturating_sub(1);
                let side_streaming = is_running && self.side_chat_streaming_reveal.has_pending();
                for (bidx, block) in blocks.iter().enumerate() {
                    timeline = timeline.child(self.render_display_block(&thread.summary.id, block, side_streaming && bidx == last_idx, p, cx));
                }
            }
        } else {
            timeline = timeline.child(
                div()
                    .my_8()
                    .p_4()
                    .rounded_xl()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(lucide(IconName::MessageSquare, 20., p.text_secondary))
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "side_chat.empty"))),
            );
        }

        let side_queued_bar = self.render_side_chat_queued_turns_bar(p, cx);
        let composer = div()
            .p_3()
            .border_t_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.canvas_bg))
            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                if this.try_recall_side_chat_queued_turn_on_up(false, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                // `#11`: Support Alt+Enter newline (matching CLI), Ctrl+Enter newline, and Alt+Up queued recall.
                let key = ev.keystroke.key.as_str();
                let mods = ev.keystroke.modifiers;
                if key == "up" && mods.alt && !mods.shift && !mods.control && !mods.platform && this.try_recall_side_chat_queued_turn_on_up(true, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if key == "enter" || key == "return" {
                    let alt_nl = mods.alt && !mods.control && !mods.platform;
                    let ctrl_nl = this.state.preferences.send_shortcut == crate::preferences::SendShortcutMode::CtrlEnterNewline && (mods.control || mods.platform) && !mods.alt;
                    if alt_nl || ctrl_nl {
                        this.side_chat_input.update(cx, |inp, cx| inp.insert("\n", window, cx));
                        cx.stop_propagation();
                    }
                }
            }))
            .when_some(side_queued_bar, |el, bar| el.child(bar))
            .child(
                div()
                    .p_2p5()
                    .rounded_xl()
                    .bg(rgb(p.card_bg))
                    .border_1()
                    .border_color(rgb(p.border_strong))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(Textarea::new(&self.side_chat_input).bordered(false).appearance(false))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1p5()
                            // Left: Permission selector (`#4`)
                            .child(
                                div()
                                    .id("btn-side-chat-permission")
                                    .relative()
                                    .h(px(26.))
                                    .px_2()
                                    .rounded_full()
                                    .cursor_pointer()
                                    .bg(if self.active_overlay == ActiveOverlay::SideChatPermissionPicker {
                                        rgb(p.active_bg)
                                    } else {
                                        rgb(p.card_bg)
                                    })
                                    .hover(|s| s.bg(rgb(p.hover_bg)))
                                    .border_1()
                                    .border_color(if perm_mode == ApprovalPermissionMode::FullAccess {
                                        rgb(p.status_warn)
                                    } else {
                                        rgb(p.border)
                                    })
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_size(px(11.))
                                    .text_color(if perm_mode == ApprovalPermissionMode::FullAccess {
                                        rgb(p.status_warn)
                                    } else {
                                        rgb(p.text_secondary)
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.active_overlay = if this.active_overlay == ActiveOverlay::SideChatPermissionPicker {
                                            ActiveOverlay::None
                                        } else {
                                            ActiveOverlay::SideChatPermissionPicker
                                        };
                                        cx.notify();
                                    }))
                                    .child(self.anchor_tracker("side-chat-permission"))
                                    .child(lucide(
                                        perm_icon,
                                        11.,
                                        if perm_mode == ApprovalPermissionMode::FullAccess {
                                            p.status_warn
                                        } else {
                                            p.text_secondary
                                        },
                                    ))
                                    .child(perm_label)
                                    .child(lucide(IconName::ChevronDown, 11., p.text_secondary)),
                            )
                            // Right: Model selector + Send/Stop (`#4`)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .id("btn-side-chat-agent-model")
                                            .relative()
                                            .h(px(26.))
                                            .px_2()
                                            .max_w(px(210.))
                                            .rounded_full()
                                            .cursor_pointer()
                                            .bg(if self.active_overlay == ActiveOverlay::SideChatAgentModelPicker {
                                                rgb(p.active_bg)
                                            } else {
                                                rgb(p.card_bg)
                                            })
                                            .hover(|s| s.bg(rgb(p.hover_bg)))
                                            .border_1()
                                            .border_color(rgb(p.border))
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .text_size(px(11.))
                                            .text_color(rgb(p.text_primary))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                if this.active_overlay == ActiveOverlay::SideChatAgentModelPicker {
                                                    this.active_overlay = ActiveOverlay::None;
                                                    cx.notify();
                                                } else {
                                                    this.open_side_chat_agent_model_picker(window, cx);
                                                }
                                            }))
                                            .child(self.anchor_tracker("side-chat-agent-model"))
                                            .when_some(selected_agent, |el, a| el.child(agent_icon(a, 12., p)))
                                            .child(div().min_w_0().truncate().child(model_label))
                                            .child(lucide(IconName::ChevronDown, 11., p.text_secondary)),
                                    )
                                    .child(if is_running {
                                        div()
                                            .id("btn-side-chat-stop")
                                            .w(px(28.))
                                            .h(px(28.))
                                            .rounded_full()
                                            .cursor_pointer()
                                            .bg(rgb(p.status_error))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .flex_shrink_0()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let _ = this.state.cancel_side_chat_turn();
                                                cx.notify();
                                            }))
                                            .child(lucide(IconName::Square, 12., 0xFFFFFF))
                                    } else {
                                        div()
                                            .id("btn-side-chat-send")
                                            .w(px(28.))
                                            .h(px(28.))
                                            .rounded_full()
                                            .cursor_pointer()
                                            .bg(rgb(p.send_btn_bg))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .flex_shrink_0()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.submit_side_chat_from_ui(window, cx);
                                            }))
                                            .child(lucide(IconName::ArrowUp, 14., p.send_btn_fg))
                                    }),
                            ),
                    ),
            );

        div().flex_1().min_h_0().flex().flex_col().child(header).child(timeline).child(composer)
    }
}
