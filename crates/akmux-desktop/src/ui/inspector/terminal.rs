//! Host-Native Interactive PTY Terminal tab inside the ChatGPT Right Sidebar (`2c`, `#4`, `#10`, `#13`):
//! - Runs natively inside `akmuxd` on the active Host (Local, WSL2, Remote SSH, or E2EE Remote)
//! - Auto-closes its Right Sidebar tab immediately on shell `exit` (`RpcEvent::TerminalExited`)
//! - Computes exact cell row height (`ascent + descent`) from GPUI's `TextSystem` so Powerline /
//!   Nerd Font icons align 1:1 with text background fills (`padding_top == 0`).

use gpui_kit::*;

use crate::i18n;
use crate::state::RightTabKind;
use crate::terminal::encode_terminal_key;
use crate::theme::NeutralPalette;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(crate) fn spawn_terminal_tab_id(&mut self) -> String
    {
        self.next_pty_seq = self.next_pty_seq.wrapping_add(1);
        format!("pty-{}", self.next_pty_seq)
    }

    /// Measures exact terminal cell `(char_w, line_h)` from GPUI's `TextSystem` for the active Nerd/Code font.
    /// Matching `line_h` to `ascent + descent` ensures Powerline & Nerd Font glyphs (`\u{e0b0}` etc.)
    /// span the exact height of `paint_line_background` with zero vertical mismatch (`#4b`).
    fn measure_terminal_cell_metrics(&self, code_px: f32, term_font: &str, font_fallbacks: &FontFallbacks, cx: &App) -> (f32, f32)
    {
        let font = Font {
            family: SharedString::from(term_font.to_owned()),
            features: FontFeatures::default(),
            fallbacks: Some(font_fallbacks.clone()),
            weight: FontWeight::NORMAL,
            style: FontStyle::Normal,
        };
        let ts = cx.text_system();
        let font_id = ts.resolve_font(&font);
        let ascent = f32::from(ts.ascent(font_id, px(code_px))).abs();
        let descent = f32::from(ts.descent(font_id, px(code_px))).abs();
        let measured_h = ascent + descent;
        let line_h = if measured_h >= code_px * 0.9 && measured_h <= code_px * 1.65 {
            measured_h.ceil()
        } else {
            (code_px * 1.22).round()
        };
        let char_w = ts
            .advance(font_id, px(code_px), 'M')
            .map(|sz| f32::from(sz.width))
            .ok()
            .filter(|&w| w >= 4.0 && w <= code_px * 1.5)
            .unwrap_or_else(|| (code_px * 0.6).max(6.2));
        (char_w, line_h)
    }

    fn build_terminal_font_fallbacks(&self, term_font: &str) -> FontFallbacks
    {
        let mut fallbacks = Vec::new();
        if !term_font.eq_ignore_ascii_case("Maple Mono Normal NL NF CN") {
            fallbacks.push("Maple Mono Normal NL NF CN".to_owned());
        }
        if !term_font.eq_ignore_ascii_case("Maple Mono Normal NL NF") {
            fallbacks.push("Maple Mono Normal NL NF".to_owned());
        }
        if let Some(cjk) = self.resolved_cjk_font.as_ref() {
            fallbacks.push(cjk.clone());
        }
        fallbacks.push("monospace".to_owned());
        FontFallbacks::from_fonts(fallbacks)
    }

    fn estimate_terminal_grid_for_metrics(&self, char_w: f32, line_h: f32) -> (usize, usize)
    {
        let usable_w = (self.state.inspector_width_px - 28.0).max(200.0);
        let win_h = f32::from(self.get_window_size().height).max(480.0);
        let usable_h = (win_h - 92.0).max(200.0);
        let cols = ((usable_w / char_w.max(5.0)) as usize).clamp(32, 220);
        let rows = ((usable_h / line_h.max(12.0)) as usize).clamp(16, 80);
        (cols, rows)
    }

    pub(crate) fn ensure_active_terminal_spawned(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let pty_id = match self.state.active_right_tab().map(|t| &t.kind) {
            Some(RightTabKind::Terminal { pty_id }) => pty_id.clone(),
            _ => return,
        };
        let code_px = f32::from(self.state.preferences.terminal_font_size_px).clamp(10.0, 24.0);
        let term_font = self.effective_terminal_font_family();
        let fallbacks = self.build_terminal_font_fallbacks(&term_font);
        let (char_w, line_h) = self.measure_terminal_cell_metrics(code_px, &term_font, &fallbacks, cx);
        let (cols, rows) = self.estimate_terminal_grid_for_metrics(char_w, line_h);

        if !self.state.terminal_sessions.contains_key(&pty_id) {
            self.spawn_host_terminal_async(pty_id, cols as u16, rows as u16, window, cx);
        } else {
            self.dispatch_terminal_resize_async(&pty_id, cols, rows, cx);
        }
    }

    pub(super) fn render_terminal_inspector(&self, pty_id: &str, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let pid_key = pty_id.to_owned();
        let copied_msg = i18n::text(lang, "toast.copied");

        let term_bg = if p.is_dark { 0x111111 } else { 0x18181B };
        let term_fg = 0xE5E7EB;
        let term_dim = 0x9CA3AF;
        let term_font = self.effective_terminal_font_family();
        let term_font_shared = SharedString::from(term_font.clone());
        let code_px = f32::from(self.state.preferences.terminal_font_size_px).clamp(10.0, 24.0);
        let font_fallbacks = self.build_terminal_font_fallbacks(&term_font);
        let (_char_w, line_h) = self.measure_terminal_cell_metrics(code_px, &term_font, &font_fallbacks, cx);

        let snapshot = self.state.terminal_sessions.get(pty_id).map(|t| t.snapshot(400));
        let is_opening = self.host_dispatch.terminal_opening_ptys.contains(pty_id);
        let failed_err = self.host_dispatch.terminal_failed_ptys.get(pty_id).cloned();

        let mut lines_col = div()
            .id("terminal-output-scroll")
            .track_scroll(&self.terminal_scroll_handle)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_3()
            .font_family(term_font_shared.clone())
            .font_weight(FontWeight::NORMAL)
            .text_size(px(code_px))
            .flex()
            .flex_col();
        lines_col.text_style().font_fallbacks = Some(font_fallbacks.clone());

        if let Some(snap) = snapshot {
            if snap.lines.is_empty() {
                lines_col = lines_col.child(
                    div()
                        .font_family(term_font_shared.clone())
                        .text_color(rgb(term_dim))
                        .child(i18n::text(lang, "term.focus_hint")),
                );
            } else {
                for line in snap.lines {
                    let (line_text, highlights) = build_terminal_styled_line(&line, term_bg, term_fg, term_dim);
                    // Render the entire terminal row as a single `StyledText` with exact `ascent + descent`
                    // `line_height` so Nerd Font / Powerline glyphs and text backgrounds match pixel-for-pixel (`#4b`).
                    let styled = StyledText::new(line_text).with_highlights(highlights);
                    let mut row = div()
                        .w_full()
                        .h(px(line_h))
                        .line_height(px(line_h))
                        .whitespace_nowrap()
                        .font_family(term_font_shared.clone())
                        .text_size(px(code_px))
                        .text_color(rgb(term_fg))
                        .child(styled);
                    row.text_style().font_fallbacks = Some(font_fallbacks.clone());
                    lines_col = lines_col.child(row);
                }
            }
        } else if let Some(err_msg) = failed_err {
            lines_col = lines_col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().text_color(rgb(p.status_error)).child(err_msg))
                    .child(
                        div()
                            .text_color(rgb(term_dim))
                            .child(i18n::pick(lang, "点击终端区域重试启动…", "Click terminal area to retry…")),
                    ),
            );
        } else if is_opening {
            lines_col = lines_col.child(div().text_color(rgb(term_dim)).child(i18n::pick(lang, "正在启动主机终端…", "Starting host terminal…")));
        } else {
            lines_col = lines_col.child(div().text_color(rgb(term_dim)).child(i18n::text(lang, "term.focus_hint")));
        }

        let pid_retry = pty_id.to_owned();
        let mut stage = div()
            .id("terminal-stage")
            .track_focus(&self.terminal_focus_handle)
            .flex_1()
            .min_h_0()
            .bg(rgb(term_bg))
            .font_family(term_font_shared)
            .font_weight(FontWeight::NORMAL)
            .cursor_text()
            .flex()
            .flex_col()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.host_dispatch.terminal_failed_ptys.remove(&pid_retry);
                    this.ensure_active_terminal_spawned(window, cx);
                    this.terminal_focus_handle.focus(window, cx);
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                let ctrl = ev.keystroke.modifiers.control;
                let alt = ev.keystroke.modifiers.alt;
                let shift = ev.keystroke.modifiers.shift;
                let platform = ev.keystroke.modifiers.platform;
                let primary_mod = if cfg!(target_os = "macos") { platform } else { ctrl };
                let k = ev.keystroke.key.as_str();

                // Live terminal font zoom (`Ctrl+=` / `Ctrl+-` / `Ctrl+0`, `#10`)
                if primary_mod && !alt {
                    if matches!(k, "=" | "+") {
                        this.state.update_preferences(|pr| pr.terminal_font_size_px = (pr.terminal_font_size_px + 1).min(24));
                        this.ensure_active_terminal_spawned(window, cx);
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    if k == "-" {
                        this.state
                            .update_preferences(|pr| pr.terminal_font_size_px = pr.terminal_font_size_px.saturating_sub(1).max(10));
                        this.ensure_active_terminal_spawned(window, cx);
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    if k == "0" {
                        this.state.update_preferences(|pr| pr.terminal_font_size_px = 13);
                        this.ensure_active_terminal_spawned(window, cx);
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                }

                // Paste (`Ctrl+Shift+V` / `Cmd+V`)
                if ((ctrl && shift) || (cfg!(target_os = "macos") && platform)) && k.eq_ignore_ascii_case("v") {
                    if let Some(item) = cx.read_from_clipboard() {
                        if let Some(txt) = item.text() {
                            this.dispatch_terminal_write_async(&pid_key, txt.as_bytes(), cx);
                        }
                    }
                    cx.stop_propagation();
                    return;
                }
                // Copy (`Ctrl+Shift+C` / `Cmd+C`)
                if ((ctrl && shift) || (cfg!(target_os = "macos") && platform)) && k.eq_ignore_ascii_case("c") {
                    if let Some(t) = this.state.terminal_sessions.get(&pid_key) {
                        this.copy_to_clipboard(t.plain_text(), copied_msg, cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                if platform {
                    return;
                }
                if let Some(bytes) = encode_terminal_key(k, ev.keystroke.key_char.as_deref(), ctrl, alt) {
                    this.dispatch_terminal_write_async(&pid_key, &bytes, cx);
                    this.terminal_scroll_handle.scroll_to_bottom();
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(lines_col);
        stage.text_style().font_fallbacks = Some(font_fallbacks);
        stage
    }
}

/// Builds ONE unified `(text, highlights)` pair for a terminal row so Nerd Font / Powerline
/// glyphs, Latin/CJK text, and the active cursor block at `line.cursor_col` all share ONE exact baseline (`#4b`).
fn build_terminal_styled_line(line: &crate::terminal::TermLineSnapshot, term_bg: u32, term_fg: u32, term_dim: u32) -> (String, Vec<(std::ops::Range<usize>, HighlightStyle)>)
{
    let mut line_text = String::new();
    let mut highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
    let mut col_idx: usize = 0;
    let cursor_col = line.cursor_col;
    let mut cursor_painted = false;

    let cursor_style = HighlightStyle {
        color: Some(rgb(term_bg).into()),
        background_color: Some(rgb(0xE5E7EB).into()),
        ..Default::default()
    };

    for span in &line.spans {
        if span.text.is_empty() {
            continue;
        }
        let fg = if span.style.reverse {
            term_bg
        } else if let Some(c) = span.style.fg {
            c
        } else if span.style.dim {
            term_dim
        } else {
            term_fg
        };
        let bg = if span.style.reverse { Some(span.style.fg.unwrap_or(term_fg)) } else { span.style.bg };
        let base_style = HighlightStyle {
            color: Some(rgb(fg).into()),
            background_color: bg.map(|c| rgb(c).into()),
            font_weight: if span.style.bold { Some(FontWeight::BOLD) } else { None },
            ..Default::default()
        };

        let span_chars = span.text.chars().count();
        let span_end_col = col_idx + span_chars;

        if let Some(ccol) = cursor_col {
            if !cursor_painted && ccol >= col_idx && ccol < span_end_col {
                let rel_char = ccol - col_idx;
                let mut byte_split_start = 0usize;
                let mut byte_split_end = span.text.len();
                for (ci, (bi, ch)) in span.text.char_indices().enumerate() {
                    if ci == rel_char {
                        byte_split_start = bi;
                        byte_split_end = bi + ch.len_utf8();
                        break;
                    }
                }
                let before = &span.text[..byte_split_start];
                let cell = &span.text[byte_split_start..byte_split_end];
                let after = &span.text[byte_split_end..];
                if !before.is_empty() {
                    let s = line_text.len();
                    line_text.push_str(before);
                    highlights.push((s..line_text.len(), base_style));
                }
                let cs = line_text.len();
                line_text.push_str(cell);
                highlights.push((cs..line_text.len(), cursor_style));
                if !after.is_empty() {
                    let s = line_text.len();
                    line_text.push_str(after);
                    highlights.push((s..line_text.len(), base_style));
                }
                cursor_painted = true;
                col_idx = span_end_col;
                continue;
            }
        }

        let start = line_text.len();
        line_text.push_str(&span.text);
        highlights.push((start..line_text.len(), base_style));
        col_idx = span_end_col;
    }

    if let Some(ccol) = cursor_col {
        if !cursor_painted {
            if ccol > col_idx {
                let pad = (ccol - col_idx).min(256);
                let s = line_text.len();
                for _ in 0..pad {
                    line_text.push(' ');
                }
                highlights.push((
                    s..line_text.len(),
                    HighlightStyle {
                        color: Some(rgb(term_fg).into()),
                        ..Default::default()
                    },
                ));
            }
            let cs = line_text.len();
            line_text.push(' ');
            highlights.push((cs..line_text.len(), cursor_style));
        }
    }

    if line_text.is_empty() {
        line_text.push(' ');
    }
    (line_text, highlights)
}

#[cfg(test)]
mod tests
{
    use gpui_kit::rgb;

    use super::build_terminal_styled_line;
    use crate::terminal::{TermLineSnapshot, TermSpan, TermStyle};

    #[::core::prelude::v1::test]
    fn terminal_cursor_highlights_exact_column_inside_single_styled_text()
    {
        let line = TermLineSnapshot {
            spans: vec![TermSpan {
                text: "echo hi".into(),
                style: TermStyle::default(),
            }],
            cursor_col: Some(2),
        };
        let (text, hl) = build_terminal_styled_line(&line, 0x111111, 0xEEEEEE, 0x888888);
        assert_eq!(text, "echo hi");
        assert_eq!(hl.len(), 3);
        assert_eq!(hl[0].0, 0..2);
        assert_eq!(hl[1].0, 2..3);
        assert_eq!(hl[1].1.background_color, Some(rgb(0xE5E7EB).into()));
        assert_eq!(hl[2].0, 3..7);

        let end_line = TermLineSnapshot {
            spans: vec![TermSpan {
                text: "ls".into(),
                style: TermStyle::default(),
            }],
            cursor_col: Some(4),
        };
        let (text2, hl2) = build_terminal_styled_line(&end_line, 0x111111, 0xEEEEEE, 0x888888);
        assert_eq!(text2, "ls   ");
        assert_eq!(hl2.last().unwrap().0, 4..5);
        assert_eq!(hl2.last().unwrap().1.background_color, Some(rgb(0xE5E7EB).into()));
    }
}
