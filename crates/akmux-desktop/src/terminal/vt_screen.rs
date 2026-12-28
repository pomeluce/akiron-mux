//! ANSI/VT100 terminal screen buffer and escape sequence parser.

use std::collections::VecDeque;

use super::{ansi_256_color, ansi_basic_color, TermCell, TermStyle, MAX_SCROLLBACK_LINES, MAX_TERM_COLS, MAX_TERM_ROWS, MIN_TERM_COLS, MIN_TERM_ROWS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ParseState
{
    Ground,
    Escape,
    CharsetSkip,
    Csi,
    Osc,
    OscEsc,
}

pub struct VtScreen
{
    pub(super) cols: usize,
    pub(super) rows: usize,
    pub(super) cursor_row: usize,
    pub(super) cursor_col: usize,
    style: TermStyle,
    pub(super) grid: Vec<Vec<TermCell>>,
    pub(super) scrollback: VecDeque<Vec<TermCell>>,
    title: String,
    state: ParseState,
    csi_buf: String,
    osc_buf: String,
    utf8_pending: Vec<u8>,
}

impl VtScreen
{
    pub fn new(cols: usize, rows: usize) -> Self
    {
        let cols = cols.clamp(MIN_TERM_COLS, MAX_TERM_COLS);
        let rows = rows.clamp(MIN_TERM_ROWS, MAX_TERM_ROWS);
        Self {
            cols,
            rows,
            cursor_row: 0,
            cursor_col: 0,
            style: TermStyle::default(),
            grid: vec![vec![TermCell::default(); cols]; rows],
            scrollback: VecDeque::new(),
            title: String::new(),
            state: ParseState::Ground,
            csi_buf: String::new(),
            osc_buf: String::new(),
            utf8_pending: Vec::new(),
        }
    }

    pub fn resize(&mut self, cols: usize, rows: usize)
    {
        let cols = cols.clamp(MIN_TERM_COLS, MAX_TERM_COLS);
        let rows = rows.clamp(MIN_TERM_ROWS, MAX_TERM_ROWS);
        if cols == self.cols && rows == self.rows {
            return;
        }
        for line in &mut self.grid {
            line.resize(cols, TermCell::default());
        }
        while self.grid.len() < rows {
            self.grid.push(vec![TermCell::default(); cols]);
        }
        while self.grid.len() > rows {
            if self.cursor_row > 0 {
                let top = self.grid.remove(0);
                self.push_scrollback(top);
                self.cursor_row = self.cursor_row.saturating_sub(1);
            } else {
                self.grid.pop();
            }
        }
        self.cols = cols;
        self.rows = rows;
        self.cursor_row = self.cursor_row.min(rows - 1);
        self.cursor_col = self.cursor_col.min(cols - 1);
    }

    pub fn clear(&mut self)
    {
        self.scrollback.clear();
        for row in &mut self.grid {
            row.fill(TermCell::default());
        }
        self.cursor_row = 0;
        self.cursor_col = 0;
    }

    pub fn title(&self) -> &str
    {
        &self.title
    }

    pub fn feed_bytes(&mut self, bytes: &[u8])
    {
        let mut combined = Vec::with_capacity(self.utf8_pending.len() + bytes.len());
        combined.extend_from_slice(&self.utf8_pending);
        combined.extend_from_slice(bytes);
        self.utf8_pending.clear();

        let mut pos = 0usize;
        while pos < combined.len() {
            match std::str::from_utf8(&combined[pos..]) {
                Ok(valid) => {
                    for ch in valid.chars() {
                        self.feed_char(ch);
                    }
                    break;
                }
                Err(err) => {
                    let valid_len = err.valid_up_to();
                    if valid_len > 0 {
                        if let Ok(valid) = std::str::from_utf8(&combined[pos..pos + valid_len]) {
                            for ch in valid.chars() {
                                self.feed_char(ch);
                            }
                        }
                        pos += valid_len;
                    }
                    if let Some(invalid_len) = err.error_len() {
                        self.feed_char('\u{FFFD}');
                        pos += invalid_len;
                    } else {
                        // Incomplete trailing UTF-8 sequence — preserve for next read chunk.
                        self.utf8_pending.extend_from_slice(&combined[pos..]);
                        break;
                    }
                }
            }
        }
    }

    pub fn feed_char(&mut self, ch: char)
    {
        match self.state {
            ParseState::Ground => match ch {
                '\x1b' => self.state = ParseState::Escape,
                '\r' => self.cursor_col = 0,
                '\n' => self.line_feed(),
                '\x08' => self.cursor_col = self.cursor_col.saturating_sub(1),
                '\t' => {
                    let next_tab = ((self.cursor_col / 8) + 1) * 8;
                    self.cursor_col = next_tab.min(self.cols - 1);
                }
                '\x07' | '\x00' => {}
                c if c.is_control() => {}
                c => self.put_char(c),
            },
            ParseState::Escape => match ch {
                '[' => {
                    self.csi_buf.clear();
                    self.state = ParseState::Csi;
                }
                ']' => {
                    self.osc_buf.clear();
                    self.state = ParseState::Osc;
                }
                '(' | ')' | '*' | '+' => {
                    // Charset designation — consume the following designator byte (e.g. `ESC ( B`)
                    self.state = ParseState::CharsetSkip;
                }
                'c' => {
                    self.clear();
                    self.style = TermStyle::default();
                    self.state = ParseState::Ground;
                }
                _ => self.state = ParseState::Ground,
            },
            ParseState::CharsetSkip => {
                self.state = ParseState::Ground;
            }
            ParseState::Csi => {
                if ('@'..='~').contains(&ch) {
                    let params = std::mem::take(&mut self.csi_buf);
                    self.handle_csi(&params, ch);
                    self.state = ParseState::Ground;
                } else if self.csi_buf.len() < 128 {
                    self.csi_buf.push(ch);
                }
            }
            ParseState::Osc => match ch {
                '\x07' => {
                    self.finish_osc();
                    self.state = ParseState::Ground;
                }
                '\x1b' => self.state = ParseState::OscEsc,
                _ => {
                    if self.osc_buf.len() < 256 {
                        self.osc_buf.push(ch);
                    }
                }
            },
            ParseState::OscEsc => {
                if ch == '\\' {
                    self.finish_osc();
                }
                self.state = ParseState::Ground;
            }
        }
    }

    fn finish_osc(&mut self)
    {
        let raw = std::mem::take(&mut self.osc_buf);
        if let Some((code, val)) = raw.split_once(';') {
            if matches!(code, "0" | "2") && !val.trim().is_empty() {
                self.title = val.trim().to_owned();
            }
        }
    }

    fn put_char(&mut self, ch: char)
    {
        if self.cursor_col >= self.cols {
            self.cursor_col = 0;
            self.line_feed();
        }
        if let Some(row) = self.grid.get_mut(self.cursor_row) {
            if let Some(cell) = row.get_mut(self.cursor_col) {
                cell.ch = ch;
                cell.style = self.style;
            }
        }
        self.cursor_col += 1;
    }

    fn line_feed(&mut self)
    {
        if self.cursor_row + 1 < self.rows {
            self.cursor_row += 1;
        } else {
            let top = self.grid.remove(0);
            self.push_scrollback(top);
            self.grid.push(vec![TermCell::default(); self.cols]);
        }
    }

    fn push_scrollback(&mut self, line: Vec<TermCell>)
    {
        if self.scrollback.len() >= MAX_SCROLLBACK_LINES {
            self.scrollback.pop_front();
        }
        self.scrollback.push_back(line);
    }

    fn handle_csi(&mut self, raw_params: &str, final_ch: char)
    {
        // Ignore private mode prefixes (`?25h`, `?2004h`, `?1049h`, etc.) cleanly
        if let Some(priv_params) = raw_params.strip_prefix('?') {
            if priv_params == "1049" && final_ch == 'h' {
                for row in &mut self.grid {
                    row.fill(TermCell::default());
                }
                self.cursor_row = 0;
                self.cursor_col = 0;
            }
            return;
        }
        let nums: Vec<usize> = if raw_params.is_empty() {
            Vec::new()
        } else {
            raw_params.split(';').map(|s| s.parse::<usize>().unwrap_or(0)).collect()
        };
        let n0 = nums.first().copied().unwrap_or(0);
        let n1 = nums.first().copied().filter(|&v| v > 0).unwrap_or(1);

        match final_ch {
            'A' => self.cursor_row = self.cursor_row.saturating_sub(n1),
            'B' => self.cursor_row = self.cursor_row.saturating_add(n1).min(self.rows - 1),
            'C' => self.cursor_col = self.cursor_col.saturating_add(n1).min(self.cols - 1),
            'D' => self.cursor_col = self.cursor_col.saturating_sub(n1),
            'G' => self.cursor_col = n1.saturating_sub(1).min(self.cols - 1),
            'H' | 'f' => {
                let r = nums.first().copied().filter(|&v| v > 0).unwrap_or(1);
                let c = nums.get(1).copied().filter(|&v| v > 0).unwrap_or(1);
                self.cursor_row = r.saturating_sub(1).min(self.rows - 1);
                self.cursor_col = c.saturating_sub(1).min(self.cols - 1);
            }
            'J' => match n0 {
                0 => {
                    if let Some(row) = self.grid.get_mut(self.cursor_row) {
                        for cell in row.iter_mut().skip(self.cursor_col) {
                            *cell = TermCell::default();
                        }
                    }
                    for row in self.grid.iter_mut().skip(self.cursor_row + 1) {
                        row.fill(TermCell::default());
                    }
                }
                1 => {
                    for row in self.grid.iter_mut().take(self.cursor_row) {
                        row.fill(TermCell::default());
                    }
                    if let Some(row) = self.grid.get_mut(self.cursor_row) {
                        for cell in row.iter_mut().take((self.cursor_col + 1).min(self.cols)) {
                            *cell = TermCell::default();
                        }
                    }
                }
                2 | 3 => {
                    for row in &mut self.grid {
                        row.fill(TermCell::default());
                    }
                    if n0 == 3 {
                        self.scrollback.clear();
                    }
                }
                _ => {}
            },
            'K' => {
                if let Some(row) = self.grid.get_mut(self.cursor_row) {
                    match n0 {
                        0 => {
                            for cell in row.iter_mut().skip(self.cursor_col) {
                                *cell = TermCell::default();
                            }
                        }
                        1 => {
                            for cell in row.iter_mut().take((self.cursor_col + 1).min(self.cols)) {
                                *cell = TermCell::default();
                            }
                        }
                        2 => row.fill(TermCell::default()),
                        _ => {}
                    }
                }
            }
            'm' => self.apply_sgr(&nums),
            _ => {}
        }
    }

    fn apply_sgr(&mut self, nums: &[usize])
    {
        if nums.is_empty() {
            self.style = TermStyle::default();
            return;
        }
        let mut i = 0usize;
        while i < nums.len() {
            match nums[i] {
                0 => self.style = TermStyle::default(),
                1 => self.style.bold = true,
                2 => self.style.dim = true,
                7 => self.style.reverse = true,
                22 => {
                    self.style.bold = false;
                    self.style.dim = false;
                }
                27 => self.style.reverse = false,
                30..=37 => self.style.fg = Some(ansi_basic_color(nums[i] - 30, false)),
                39 => self.style.fg = None,
                40..=47 => self.style.bg = Some(ansi_basic_color(nums[i] - 40, false)),
                49 => self.style.bg = None,
                90..=97 => self.style.fg = Some(ansi_basic_color(nums[i] - 90, true)),
                100..=107 => self.style.bg = Some(ansi_basic_color(nums[i] - 100, true)),
                38 | 48 => {
                    let is_fg = nums[i] == 38;
                    if i + 2 < nums.len() && nums[i + 1] == 5 {
                        let c = ansi_256_color(nums[i + 2] as u8);
                        if is_fg {
                            self.style.fg = Some(c);
                        } else {
                            self.style.bg = Some(c);
                        }
                        i += 2;
                    } else if i + 4 < nums.len() && nums[i + 1] == 2 {
                        let r = (nums[i + 2].min(255) as u32) << 16;
                        let g = (nums[i + 3].min(255) as u32) << 8;
                        let b = nums[i + 4].min(255) as u32;
                        if is_fg {
                            self.style.fg = Some(r | g | b);
                        } else {
                            self.style.bg = Some(r | g | b);
                        }
                        i += 4;
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
}
