//! Queued unconsumed follow-up strip and Up-arrow (`↑` / `Alt+↑`) recall matching Codex / Antigravity / Pi.

use akmux_protocol::QueuedTurnPreview;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Position;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::compact_single_line;
use crate::i18n;
use crate::theme::NeutralPalette;
use crate::ui::{icons, AkironMuxApp};

/// Returns `true` when pressing plain `↑` in the composer should recall the latest unconsumed
/// queued message instead of moving the caret upward inside multi-line text.
pub(crate) fn should_recall_queued_on_up(text: &str, cursor_line: u32, cursor_byte: usize) -> bool
{
    if text.is_empty() {
        return true;
    }
    if cursor_line > 0 {
        return false;
    }
    cursor_byte == 0 || !text.contains('\n')
}

/// Combines a recalled queued message with any unsent text currently in the composer
/// without discarding what the user already typed (preserving execution order).
pub(crate) fn merge_recalled_text(recalled: &str, existing: &str) -> String
{
    if existing.trim().is_empty() {
        recalled.to_owned()
    } else {
        format!("{recalled}\n{existing}")
    }
}

/// Computes the 0-based UTF-16 LSP [`Position`] at the very end of `text`.
pub(crate) fn end_lsp_position(text: &str) -> Position
{
    let mut line = 0u32;
    let mut last_line_start = 0usize;
    for (idx, ch) in text.char_indices() {
        if ch == '\n' {
            line += 1;
            last_line_start = idx + 1;
        }
    }
    let character = text[last_line_start..].encode_utf16().count() as u32;
    Position::new(line, character)
}

impl AkironMuxApp
{
    /// Recalls the most recently queued unconsumed message on `↑` (when at top / empty) or `Alt+↑` (always).
    pub(in crate::ui) fn try_recall_queued_turn_on_up(&mut self, force_alt: bool, window: &mut Window, cx: &mut Context<Self>) -> bool
    {
        let has_queued = self.state.active_thread.as_ref().is_some_and(|t| !t.queued_turns.is_empty() || t.queued_turn_count > 0);
        if !has_queued {
            return false;
        }
        if !force_alt {
            let inp = self.composer_input.read(cx);
            let text = inp.value().to_string();
            let line = inp.cursor_position().line;
            let cursor = inp.cursor().min(text.len());
            if !should_recall_queued_on_up(&text, line, cursor) {
                return false;
            }
        }
        self.recall_queued_turn_into_composer(None, window, cx)
    }

    /// Atomically pops an unconsumed queued message from `akmuxd` and loads it into the main composer.
    pub(in crate::ui) fn recall_queued_turn_into_composer(&mut self, turn_id: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> bool
    {
        match self.state.recall_queued_turn(turn_id) {
            Ok(Some(recalled)) => {
                let existing = self.composer_input.read(cx).value().to_string();
                let merged = merge_recalled_text(&recalled, &existing);
                let end_pos = end_lsp_position(&merged);
                let val_for_input = merged.clone();
                self.composer_input.update(cx, |inp, cx| {
                    inp.set_value(val_for_input, window, cx);
                    inp.set_cursor_position(end_pos, window, cx);
                });
                self.state.save_composer_text(merged.clone());
                self.sync_trigger_selection_for_text(&merged, merged.len());
                cx.notify();
                true
            }
            Ok(None) => {
                // Queue was already consumed just before recall; refresh UI so stale pills clear.
                cx.notify();
                false
            }
            Err(_) => {
                cx.notify();
                false
            }
        }
    }

    /// Recalls the most recently queued unconsumed message in the Right Sidebar Side Chat composer.
    pub(in crate::ui) fn try_recall_side_chat_queued_turn_on_up(&mut self, force_alt: bool, window: &mut Window, cx: &mut Context<Self>) -> bool
    {
        let has_queued = self.state.side_chat_thread.as_ref().is_some_and(|t| !t.queued_turns.is_empty() || t.queued_turn_count > 0);
        if !has_queued {
            return false;
        }
        if !force_alt {
            let inp = self.side_chat_input.read(cx);
            let text = inp.value().to_string();
            let line = inp.cursor_position().line;
            let cursor = inp.cursor().min(text.len());
            if !should_recall_queued_on_up(&text, line, cursor) {
                return false;
            }
        }
        self.recall_side_chat_queued_turn_into_input(None, window, cx)
    }

    pub(in crate::ui) fn recall_side_chat_queued_turn_into_input(&mut self, turn_id: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> bool
    {
        match self.state.recall_side_chat_queued_turn(turn_id) {
            Ok(Some(recalled)) => {
                let existing = self.side_chat_input.read(cx).value().to_string();
                let merged = merge_recalled_text(&recalled, &existing);
                let end_pos = end_lsp_position(&merged);
                self.side_chat_input.update(cx, |inp, cx| {
                    inp.set_value(merged, window, cx);
                    inp.set_cursor_position(end_pos, window, cx);
                });
                cx.notify();
                true
            }
            _ => {
                cx.notify();
                false
            }
        }
    }

    /// Renders unconsumed queued follow-up messages above the main composer with click-to-recall,
    /// `↑` recall hint on the latest item, and per-item discard (`×`).
    pub(in crate::ui) fn render_queued_turns_bar(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Option<AnyElement>
    {
        let active = self.state.active_thread.as_ref()?;
        let items: &[QueuedTurnPreview] = &active.queued_turns;
        let count = active.queued_turn_count.max(items.len() as u32);
        if count == 0 {
            return None;
        }
        let lang = self.state.language;
        let recall_hint = i18n::text(lang, "timeline.queued_recall_hint");

        let mut list = div()
            .id("composer-queued-turns-bar")
            .w_full()
            .min_w_0()
            .max_h(px(120.))
            .overflow_y_scroll()
            .mb_1p5()
            .p_1p5()
            .rounded_xl()
            .bg(rgb(p.sidebar_bg))
            .border_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_col()
            .gap_1();

        if items.is_empty() {
            list = list.child(
                div()
                    .id("queued-turn-fallback")
                    .px_2()
                    .py_1()
                    .rounded_lg()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.recall_queued_turn_into_composer(None, window, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .text_color(rgb(p.text_secondary))
                            .child(icons::lucide(IconName::CornerDownRight, 12., p.text_secondary))
                            .child(format!("{}{count}", i18n::text(lang, "timeline.queued_prefix"))),
                    )
                    .child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_md()
                            .bg(rgb(p.card_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .text_size(px(10.5))
                            .text_color(rgb(p.text_secondary))
                            .child(recall_hint),
                    ),
            );
            return Some(list.into_any_element());
        }

        let send_now_label = match lang {
            crate::i18n::Language::ZhCn => "立即发送",
            crate::i18n::Language::English => "Send now",
        };
        let last_idx = items.len().saturating_sub(1);
        for (idx, item) in items.iter().enumerate() {
            let is_last = idx == last_idx;
            let tid_recall = item.turn_id.clone();
            let tid_send_now = item.turn_id.clone();
            let tid_discard = item.turn_id.clone();
            let preview = compact_single_line(self.state.queued_turn_display_text(item), 110);
            list = list.child(
                div()
                    .w_full()
                    .min_w_0()
                    .rounded_lg()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .id(SharedString::from(format!("queued-turn-recall-{idx}-{}", item.turn_id)))
                            .flex_1()
                            .min_w_0()
                            .px_2()
                            .py_1()
                            .rounded_lg()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.recall_queued_turn_into_composer(Some(tid_recall.clone()), window, cx);
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(icons::lucide(IconName::CornerDownRight, 12., p.text_secondary))
                                    .child(div().flex_1().min_w_0().truncate().text_xs().text_color(rgb(p.text_primary)).child(preview)),
                            )
                            .when(is_last, |el| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_md()
                                        .bg(rgb(p.card_bg))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .text_size(px(10.5))
                                        .text_color(rgb(p.text_secondary))
                                        .child(recall_hint),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("queued-turn-send-now-{idx}-{}", item.turn_id)))
                            .h(px(22.))
                            .px_1p5()
                            .rounded_md()
                            .flex_shrink_0()
                            .cursor_pointer()
                            .bg(rgb(p.card_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .hover(|s| s.bg(rgb(p.hover_bg)).border_color(rgb(p.border_strong)))
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text_primary))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let _ = this.state.send_queued_turn_now(false, Some(tid_send_now.clone()));
                                cx.notify();
                            }))
                            .child(icons::lucide(IconName::Zap, 10.5, p.accent_bg))
                            .child(send_now_label),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("queued-turn-discard-{idx}-{}", item.turn_id)))
                            .w(px(22.))
                            .h(px(22.))
                            .rounded_md()
                            .flex_shrink_0()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let _ = this.state.discard_queued_turn(tid_discard.clone());
                                cx.notify();
                            }))
                            .child(icons::lucide(IconName::X, 11., p.text_secondary)),
                    ),
            );
        }
        Some(list.into_any_element())
    }

    /// Compact unconsumed queued follow-up strip for the Right Sidebar Side Chat composer.
    pub(in crate::ui) fn render_side_chat_queued_turns_bar(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Option<AnyElement>
    {
        let side = self.state.side_chat_thread.as_ref()?;
        let items = &side.queued_turns;
        let count = side.queued_turn_count.max(items.len() as u32);
        if count == 0 {
            return None;
        }
        let lang = self.state.language;
        let recall_hint = i18n::text(lang, "timeline.queued_recall_hint");
        let last_idx = items.len().saturating_sub(1);
        let mut list = div()
            .id("side-chat-queued-turns-bar")
            .w_full()
            .min_w_0()
            .max_h(px(88.))
            .overflow_y_scroll()
            .mb_1p5()
            .p_1()
            .rounded_lg()
            .bg(rgb(p.sidebar_bg))
            .border_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_col()
            .gap_0p5();
        for (idx, item) in items.iter().enumerate() {
            let is_last = idx == last_idx;
            let tid_recall = item.turn_id.clone();
            let tid_discard = item.turn_id.clone();
            let preview = compact_single_line(&item.text, 72);
            list = list.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .id(SharedString::from(format!("side-queued-recall-{idx}-{}", item.turn_id)))
                            .flex_1()
                            .min_w_0()
                            .px_1p5()
                            .py_0p5()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1p5()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.recall_side_chat_queued_turn_into_input(Some(tid_recall.clone()), window, cx);
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(icons::lucide(IconName::CornerDownRight, 11., p.text_secondary))
                                    .child(div().flex_1().min_w_0().truncate().text_size(px(11.)).text_color(rgb(p.text_primary)).child(preview)),
                            )
                            .when(is_last, |el| {
                                el.child(div().flex_shrink_0().text_size(px(10.)).text_color(rgb(p.text_secondary)).child(recall_hint))
                            }),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("side-queued-discard-{idx}-{}", item.turn_id)))
                            .w(px(20.))
                            .h(px(20.))
                            .rounded_md()
                            .flex_shrink_0()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let _ = this.state.discard_side_chat_queued_turn(tid_discard.clone());
                                cx.notify();
                            }))
                            .child(icons::lucide(IconName::X, 10., p.text_secondary)),
                    ),
            );
        }
        Some(list.into_any_element())
    }
}

#[cfg(test)]
mod tests
{
    use gpui_kit::component::input::Position;

    use super::{end_lsp_position, merge_recalled_text, should_recall_queued_on_up};

    #[test]
    fn up_recall_predicate_respects_multiline_cursor_and_empty_or_top_edge()
    {
        assert!(should_recall_queued_on_up("", 0, 0));
        assert!(should_recall_queued_on_up("single line", 0, 11));
        assert!(should_recall_queued_on_up("line1\nline2", 0, 0));
        assert!(!should_recall_queued_on_up("line1\nline2", 0, 3));
        assert!(!should_recall_queued_on_up("line1\nline2", 1, 8));
    }

    #[test]
    fn merge_recalled_text_preserves_existing_unsent_input()
    {
        assert_eq!(merge_recalled_text("queued msg", ""), "queued msg");
        assert_eq!(merge_recalled_text("queued msg", "   "), "queued msg");
        assert_eq!(merge_recalled_text("first", "second"), "first\nsecond");
    }

    #[test]
    fn end_lsp_position_counts_lines_and_utf16_columns()
    {
        assert_eq!(end_lsp_position(""), Position::new(0, 0));
        assert_eq!(end_lsp_position("你好"), Position::new(0, 2));
        assert_eq!(end_lsp_position("第一行\n😀a"), Position::new(1, 3));
    }
}
