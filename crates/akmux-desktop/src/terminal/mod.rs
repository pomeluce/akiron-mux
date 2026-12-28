//! Client-side ANSI/VT100 Screen Engine & Keystroke Encoder (`2c`, `#4`, `#10`).
//!
//! Actual shell execution & PTY lifecycle run natively inside `akmuxd` on the active Host
//! (Local, WSL2, Remote SSH, or Remote E2EE) via `OpenTerminalSession` / `TerminalWrite` /
//! `TerminalResize` / `CloseTerminalSession` RPCs and `TerminalOutput` / `TerminalExited` events.

mod keys;
#[cfg(test)]
mod tests;
mod vt_screen;

use base64::Engine;

pub use keys::encode_terminal_key;
pub use vt_screen::VtScreen;

pub(super) const MAX_SCROLLBACK_LINES: usize = 1500;
pub(super) const MIN_TERM_COLS: usize = 20;
pub(super) const MAX_TERM_COLS: usize = 500;
pub(super) const MIN_TERM_ROWS: usize = 5;
pub(super) const MAX_TERM_ROWS: usize = 200;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TermStyle
{
    pub fg: Option<u32>,
    pub bg: Option<u32>,
    pub bold: bool,
    pub dim: bool,
    pub reverse: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TermCell
{
    pub ch: char,
    pub style: TermStyle,
}

impl Default for TermCell
{
    fn default() -> Self
    {
        Self {
            ch: ' ',
            style: TermStyle::default(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct TermSpan
{
    pub text: String,
    pub style: TermStyle,
}

#[derive(Clone, Debug)]
pub struct TermLineSnapshot
{
    pub spans: Vec<TermSpan>,
    pub cursor_col: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct TerminalSnapshot
{
    pub title: String,
    pub shell_label: String,
    pub cwd: String,
    pub cols: usize,
    pub rows: usize,
    pub exited: bool,
    pub lines: Vec<TermLineSnapshot>,
}

impl VtScreen
{
    pub fn snapshot_lines(&self, max_tail_lines: usize) -> Vec<TermLineSnapshot>
    {
        // Trim trailing completely blank rows below cursor for clean display
        let mut last_non_empty = self.cursor_row;
        for (idx, row) in self.grid.iter().enumerate() {
            if row.iter().any(|c| c.ch != ' ' || c.style.bg.is_some()) {
                last_non_empty = last_non_empty.max(idx);
            }
        }

        let sb_len = self.scrollback.len();
        let active_len = (last_non_empty + 1).min(self.grid.len());
        let total = sb_len + active_len;
        let skip = total.saturating_sub(max_tail_lines);

        let mut out = Vec::with_capacity(total.saturating_sub(skip));
        for (idx, line) in self.scrollback.iter().enumerate() {
            if idx < skip {
                continue;
            }
            out.push(cells_to_line_snapshot(line, None));
        }
        for (idx, line) in self.grid.iter().take(active_len).enumerate() {
            if sb_len + idx < skip {
                continue;
            }
            let cur = (idx == self.cursor_row).then_some(self.cursor_col);
            out.push(cells_to_line_snapshot(line, cur));
        }
        out
    }

    pub fn plain_text(&self) -> String
    {
        let mut lines = Vec::new();
        for row in &self.scrollback {
            lines.push(row_to_trimmed_string(row));
        }
        for row in &self.grid {
            lines.push(row_to_trimmed_string(row));
        }
        while lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        lines.join("\n")
    }
}

fn row_to_trimmed_string(row: &[TermCell]) -> String
{
    let s: String = row.iter().map(|c| c.ch).collect();
    s.trim_end().to_owned()
}

fn cells_to_line_snapshot(row: &[TermCell], cursor_col: Option<usize>) -> TermLineSnapshot
{
    let mut end = row.len();
    while end > 0 && row[end - 1].ch == ' ' && row[end - 1].style.bg.is_none() {
        end -= 1;
    }
    if let Some(c) = cursor_col {
        end = end.max(c.min(row.len()));
    }
    let mut spans: Vec<TermSpan> = Vec::new();
    for cell in row.iter().take(end) {
        if let Some(last) = spans.last_mut() {
            if last.style == cell.style {
                last.text.push(cell.ch);
                continue;
            }
        }
        let mut t = String::new();
        t.push(cell.ch);
        spans.push(TermSpan { text: t, style: cell.style });
    }
    TermLineSnapshot { spans, cursor_col }
}

pub(super) fn ansi_basic_color(idx: usize, bright: bool) -> u32
{
    const NORMAL: [u32; 8] = [0x1E1E1E, 0xDC2626, 0x16A34A, 0xCA8A04, 0x2563EB, 0x9333EA, 0x0891B2, 0xD4D4D4];
    const BRIGHT: [u32; 8] = [0x6E6E6E, 0xF87171, 0x4ADE80, 0xFACC15, 0x60A5FA, 0xC084FC, 0x22D3EE, 0xFAFAFA];
    if bright {
        BRIGHT[idx % 8]
    } else {
        NORMAL[idx % 8]
    }
}

pub(super) fn ansi_256_color(code: u8) -> u32
{
    match code {
        0..=7 => ansi_basic_color(code as usize, false),
        8..=15 => ansi_basic_color((code - 8) as usize, true),
        16..=231 => {
            let n = code - 16;
            let r = (n / 36) as u32;
            let g = ((n % 36) / 6) as u32;
            let b = (n % 6) as u32;
            let map = |v: u32| if v == 0 { 0 } else { 55 + v * 40 };
            (map(r) << 16) | (map(g) << 8) | map(b)
        }
        232..=255 => {
            let v = (8 + (code - 232) as u32 * 10).min(255);
            (v << 16) | (v << 8) | v
        }
    }
}

/// Client-side VT100 view for one Host-daemon PTY session (`#4`, `#10`).
pub struct HostTerminalSession
{
    pub session_id: String,
    pub host_id: String,
    pub shell_label: String,
    pub cwd: String,
    pub screen: VtScreen,
    pub exited: bool,
    pub last_sent_size: (usize, usize),
}

impl HostTerminalSession
{
    pub fn new(session_id: String, host_id: String, shell_label: String, cwd: String, cols: usize, rows: usize) -> Self
    {
        let cols = cols.clamp(MIN_TERM_COLS, MAX_TERM_COLS);
        let rows = rows.clamp(MIN_TERM_ROWS, MAX_TERM_ROWS);
        Self {
            session_id,
            host_id,
            shell_label,
            cwd,
            screen: VtScreen::new(cols, rows),
            exited: false,
            last_sent_size: (cols, rows),
        }
    }

    pub fn feed_output_base64(&mut self, data_base64: &str)
    {
        if let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(data_base64) {
            self.screen.feed_bytes(&raw);
        }
    }

    pub fn plain_text(&self) -> String
    {
        self.screen.plain_text()
    }

    pub fn snapshot(&self, max_tail_lines: usize) -> TerminalSnapshot
    {
        TerminalSnapshot {
            title: self.screen.title().to_owned(),
            shell_label: self.shell_label.clone(),
            cwd: self.cwd.clone(),
            cols: self.screen.cols,
            rows: self.screen.rows,
            exited: self.exited,
            lines: self.screen.snapshot_lines(max_tail_lines),
        }
    }
}
