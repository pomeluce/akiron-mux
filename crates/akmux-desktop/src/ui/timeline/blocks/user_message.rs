//! User message card renderer with:
//! - Overflow-safe layout (never spills wrapped bottom lines past the rounded bubble edge, `#3`)
//! - Mainstream collapsible long-prompt preview with expand/collapse toggle (`#3`)
//! - Localized styled built-in slash command capsule matching Skill pills (`#2`).

use akmux_protocol::{AttachmentRef, BrowserAnnotation, TurnBranchInfo};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::timeline::composer::command_icon_for_name;
use crate::ui::AkironMuxApp;

const COLLAPSE_THRESHOLD_VISUAL_LINES: usize = 6;
const PREVIEW_MAX_VISUAL_LINES: usize = 5;
const PREVIEW_MAX_LINE_UNITS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UserMessagePreview
{
    pub(crate) is_collapsible: bool,
    pub(crate) preview_text: String,
    pub(crate) total_visual_lines: usize,
}

/// Extracts a leading recognized built-in/workspace slash command (e.g. `"/compact"`, `"/plan ..."`),
/// returning `(canonical_cmd_name, localized_display_name, remaining_body)`.
pub(crate) fn extract_leading_builtin_command(lang: Language, text: &str) -> Option<(String, &'static str, &str)>
{
    let trimmed = text.trim_start();
    let rest = trimmed.strip_prefix('/')?;
    let split_idx = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let cmd = &rest[..split_idx];
    if cmd.is_empty() {
        return None;
    }
    let localized = i18n::localized_builtin_command_name(lang, cmd)?;
    let tail = rest[split_idx..].trim_start();
    Some((cmd.to_ascii_lowercase(), localized, tail))
}

fn char_display_units(ch: char) -> usize
{
    if ch.is_ascii() {
        1
    } else {
        2
    }
}

/// Estimates visual line count (explicit newlines + CJK-aware soft wraps) and builds a
/// Markdown-safe collapsed preview when a user prompt exceeds the compact bubble threshold.
pub(crate) fn prepare_user_message_preview(text: &str) -> UserMessagePreview
{
    let mut total_visual_lines = 0usize;
    let mut preview = String::new();
    let mut kept_visual_lines = 0usize;
    let mut truncated = false;

    for raw_line in text.split('\n') {
        let line_units: usize = raw_line.chars().map(char_display_units).sum();
        let line_visual = line_units.div_ceil(PREVIEW_MAX_LINE_UNITS).max(1);
        total_visual_lines = total_visual_lines.saturating_add(line_visual);

        if truncated {
            continue;
        }
        if kept_visual_lines >= PREVIEW_MAX_VISUAL_LINES {
            truncated = true;
            continue;
        }

        let remaining_lines = PREVIEW_MAX_VISUAL_LINES - kept_visual_lines;
        if line_visual <= remaining_lines {
            if !preview.is_empty() {
                preview.push('\n');
            }
            preview.push_str(raw_line);
            kept_visual_lines += line_visual;
        } else {
            // Slice cleanly on UTF-8 character boundary within the remaining visual budget.
            if !preview.is_empty() {
                preview.push('\n');
            }
            let max_units = remaining_lines * PREVIEW_MAX_LINE_UNITS;
            let mut acc_units = 0usize;
            for ch in raw_line.chars() {
                let u = char_display_units(ch);
                if acc_units + u > max_units.saturating_sub(2) {
                    break;
                }
                preview.push(ch);
                acc_units += u;
            }
            preview.push('…');
            kept_visual_lines = PREVIEW_MAX_VISUAL_LINES;
            truncated = true;
        }
    }

    if total_visual_lines <= COLLAPSE_THRESHOLD_VISUAL_LINES {
        return UserMessagePreview {
            is_collapsible: false,
            preview_text: text.to_owned(),
            total_visual_lines,
        };
    }

    if !preview.ends_with('…') {
        let trimmed = preview.trim_end();
        preview = format!("{trimmed}…");
    }
    // Balance any unclosed triple-backtick code fence so collapsed Markdown renders cleanly.
    let fence_count = preview.lines().filter(|l| l.trim_start().starts_with("```")).count();
    if fence_count % 2 == 1 {
        preview.push_str("\n```");
    }

    UserMessagePreview {
        is_collapsible: true,
        preview_text: preview,
        total_visual_lines,
    }
}

impl AkironMuxApp
{
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui::timeline::blocks) fn render_user_message_block(
        &self,
        thread_id: &str,
        id: &str,
        turn_id: &str,
        text: &str,
        attachments: &[AttachmentRef],
        browser_annotations: &[BrowserAnnotation],
        branch_info: Option<&TurnBranchInfo>,
        copied_msg: &'static str,
        p: NeutralPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement
    {
        let lang = self.state.language;
        let is_editing = self.editing_message_target.as_ref().is_some_and(|(tid, tnid)| tid == thread_id && tnid == turn_id);
        if is_editing {
            return self.render_user_message_inline_editor(id, p, cx);
        }

        let text_for_copy = text.to_owned();
        let text_for_edit = text.to_owned();
        let thread_id_edit = thread_id.to_owned();
        let turn_id_edit = turn_id.to_owned();
        let can_edit = !turn_id.is_empty() && !self.state.active_thread.as_ref().is_some_and(|t| t.locked_in_other_app);
        let leading_cmd = extract_leading_builtin_command(lang, text);
        let body_text = leading_cmd.as_ref().map(|(_, _, tail)| *tail).unwrap_or(text);

        let mut chips = div().flex().flex_wrap().items_center().gap_1p5();
        if let Some((ref cmd_name, localized, _)) = leading_cmd {
            chips = chips.child(
                div()
                    .px_2()
                    .py_0p5()
                    .rounded_md()
                    .bg(rgb(p.card_bg))
                    .border_1()
                    .border_color(rgb(p.border_strong))
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(p.text_primary))
                    .child(lucide(command_icon_for_name(cmd_name), 11., p.accent_bg))
                    .child(format!("/{localized}")),
            );
        }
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
        let has_chips = leading_cmd.is_some() || !attachments.is_empty() || !browser_annotations.is_empty();

        let preview = prepare_user_message_preview(body_text);
        let expand_key = format!("{thread_id}:{id}");
        let is_expanded = !preview.is_collapsible || self.expanded_user_messages.contains(&expand_key);
        let display_text = if is_expanded { body_text.to_owned() } else { preview.preview_text };
        let has_body = !display_text.trim().is_empty();
        let md_id = SharedString::from(format!("user-md-{id}-{}", if is_expanded { "full" } else { "fold" }));

        let toggle_label = if is_expanded {
            i18n::pick(lang, "收起", "Show less").to_owned()
        } else {
            match lang {
                Language::ZhCn => format!("展开全文 · {} 行", preview.total_visual_lines),
                Language::English => format!("Show more · {} lines", preview.total_visual_lines),
            }
        };
        let expand_key_click = expand_key;

        div()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_end()
            .gap_1()
            .child(
                div()
                    .max_w(px(580.))
                    .min_w_0()
                    .overflow_hidden()
                    .px_4()
                    .py_3()
                    .rounded_2xl()
                    .bg(rgb(p.active_bg))
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .when(has_chips, |el| el.child(chips))
                    .when(has_body, |el| {
                        el.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .overflow_hidden()
                                .pb_0p5()
                                .text_color(rgb(p.text_primary))
                                .child(self.render_markdown_view(md_id, display_text, p, cx)),
                        )
                    })
                    .when(preview.is_collapsible, |el| {
                        el.child(
                            div().w_full().pt_1p5().mt_0p5().border_t_1().border_color(rgb(p.border)).flex().justify_end().child(
                                div()
                                    .id(SharedString::from(format!("toggle-user-msg-{id}")))
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.hover_bg)))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text_secondary))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if !this.expanded_user_messages.remove(&expand_key_click) {
                                            this.expanded_user_messages.insert(expand_key_click.clone());
                                        }
                                        cx.notify();
                                    }))
                                    .child(lucide(if is_expanded { IconName::ChevronUp } else { IconName::ChevronDown }, 12., p.text_secondary))
                                    .child(toggle_label),
                            ),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .when_some(branch_info.filter(|bi| bi.sibling_count >= 2), |el, bi| {
                        el.child(self.render_turn_branch_switcher(thread_id, id, bi, p, cx))
                    })
                    .when(can_edit, |el| {
                        el.child(
                            div()
                                .id(SharedString::from(format!("edit-user-{id}")))
                                .px_1()
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .text_color(rgb(p.text_secondary))
                                .hover(|s| s.text_color(rgb(p.text_primary)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.start_editing_user_message(&thread_id_edit, &turn_id_edit, &text_for_edit, window, cx);
                                }))
                                .child(lucide(IconName::Pencil, 11., p.text_secondary))
                                .child(i18n::text(lang, "timeline.edit")),
                        )
                    })
                    .child(
                        div()
                            .id(SharedString::from(format!("copy-user-{id}")))
                            .px_1()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(rgb(p.text_secondary))
                            .hover(|s| s.text_color(rgb(p.text_primary)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.copy_to_clipboard(text_for_copy.clone(), copied_msg, cx);
                            }))
                            .child(i18n::text(lang, "timeline.copy")),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests
{
    use super::{extract_leading_builtin_command, prepare_user_message_preview};
    use crate::i18n::Language;

    #[test]
    fn short_user_messages_stay_uncollapsed()
    {
        let p = prepare_user_message_preview("第一行\n第二行\n第三行");
        assert!(!p.is_collapsible);
        assert_eq!(p.total_visual_lines, 3);
        assert_eq!(p.preview_text, "第一行\n第二行\n第三行");
    }

    #[test]
    fn long_multiline_and_cjk_messages_collapse_safely_with_balanced_code_fences()
    {
        let lines = (1..=12).map(|i| format!("Line {i}: details")).collect::<Vec<_>>().join("\n");
        let p = prepare_user_message_preview(&lines);
        assert!(p.is_collapsible);
        assert_eq!(p.total_visual_lines, 12);
        assert!(p.preview_text.lines().count() <= 5);
        assert!(p.preview_text.ends_with('…'));

        // Long single-paragraph Chinese prompt wraps > 6 lines and truncates cleanly on UTF-8 boundary.
        let long_zh = "这是一段很长的中文输入消息，用于验证用户气泡卡片在长文本情况下不会发生底部行溢出，而是自动折叠并展示展开按钮。".repeat(6);
        let p_zh = prepare_user_message_preview(&long_zh);
        assert!(p_zh.is_collapsible);
        assert!(p_zh.preview_text.ends_with('…'));

        // Unclosed fenced code block inside collapsed preview gets auto-closed.
        let fenced = "说明：\n```rust\nfn a() {}\nfn b() {}\nfn c() {}\nfn d() {}\nfn e() {}\n```";
        let p_fenced = prepare_user_message_preview(fenced);
        assert!(p_fenced.is_collapsible);
        let fence_lines = p_fenced.preview_text.lines().filter(|l| l.trim_start().starts_with("```")).count();
        assert_eq!(fence_lines % 2, 0);
    }

    #[test]
    fn extracts_localized_leading_builtin_slash_command()
    {
        let (cmd, loc, tail) = extract_leading_builtin_command(Language::ZhCn, "/compact").unwrap();
        assert_eq!((cmd.as_str(), loc, tail), ("compact", "压缩上下文", ""));

        let (cmd2, loc2, tail2) = extract_leading_builtin_command(Language::ZhCn, "/plan 实现折叠卡片").unwrap();
        assert_eq!((cmd2.as_str(), loc2, tail2), ("plan", "规划模式", "实现折叠卡片"));

        assert!(extract_leading_builtin_command(Language::ZhCn, "/custom-unknown foo").is_none());
        assert!(extract_leading_builtin_command(Language::ZhCn, "normal text").is_none());
    }
}
