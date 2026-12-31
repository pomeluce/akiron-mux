//! CSV/TSV & XLSX table parsers and styled spreadsheet grid renderer (`#28`).

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::Language;
use crate::theme::NeutralPalette;

pub(super) fn is_tabular_text_file(rel_path: &str) -> Option<char>
{
    let lower = rel_path.to_ascii_lowercase();
    if lower.ends_with(".csv") {
        Some(',')
    } else if lower.ends_with(".tsv") {
        Some('\t')
    } else {
        None
    }
}

pub(super) fn parse_delimited_table(text: &str, delim: char) -> Vec<Vec<String>>
{
    let mut rows = Vec::new();
    for raw_line in text.lines().take(300) {
        if raw_line.trim().is_empty() {
            continue;
        }
        let mut cells = Vec::new();
        let mut cur = String::new();
        let mut in_quotes = false;
        let mut chars = raw_line.chars().peekable();
        while let Some(ch) = chars.next() {
            if in_quotes {
                if ch == '"' {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        cur.push('"');
                    } else {
                        in_quotes = false;
                    }
                } else {
                    cur.push(ch);
                }
            } else if ch == '"' && cur.is_empty() {
                in_quotes = true;
            } else if ch == delim {
                cells.push(std::mem::take(&mut cur).trim().to_owned());
                if cells.len() >= 32 {
                    break;
                }
            } else {
                cur.push(ch);
            }
        }
        if cells.len() < 32 {
            cells.push(cur.trim().to_owned());
        }
        rows.push(cells);
    }
    rows
}

pub(super) fn parse_markdown_sheets(md: &str) -> Vec<(String, Vec<Vec<String>>)>
{
    let mut sheets: Vec<(String, Vec<Vec<String>>)> = Vec::new();
    let mut cur_name: Option<String> = None;
    let mut cur_rows: Vec<Vec<String>> = Vec::new();

    for line in md.lines() {
        let trimmed = line.trim();
        if let Some(title) = trimmed.strip_prefix("## ") {
            if let Some(name) = cur_name.take() {
                sheets.push((name, std::mem::take(&mut cur_rows)));
            }
            cur_name = Some(title.trim().to_owned());
            continue;
        }
        if trimmed.starts_with('|') && trimmed.ends_with('|') && trimmed.len() >= 2 {
            let cells: Vec<String> = trimmed[1..trimmed.len() - 1].split('|').map(|c| c.trim().replace("\\|", "|")).collect();
            let is_sep = !cells.is_empty() && cells.iter().all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')));
            if !is_sep {
                cur_rows.push(cells);
            }
        }
    }
    if let Some(name) = cur_name {
        sheets.push((name, cur_rows));
    }
    sheets
}

fn looks_numeric(s: &str) -> bool
{
    let t = s.trim().trim_start_matches(['$', '€', '¥', '£', '+', '-']).trim_end_matches('%').replace(',', "");
    !t.is_empty() && t.parse::<f64>().is_ok()
}

/// Converts 0-based column index to Excel column letters (`0 -> A`, `25 -> Z`, `26 -> AA`).
fn excel_col_letter(mut idx: usize) -> String
{
    let mut chars = Vec::new();
    loop {
        chars.push((b'A' + (idx % 26) as u8) as char);
        if idx < 26 {
            break;
        }
        idx = idx / 26 - 1;
    }
    chars.into_iter().rev().collect()
}

pub(super) fn render_styled_data_table(rows: &[Vec<String>], p: NeutralPalette, lang: Language) -> AnyElement
{
    if rows.is_empty() {
        return div()
            .p_6()
            .text_center()
            .text_xs()
            .text_color(rgb(p.text_secondary))
            .child(match lang {
                Language::ZhCn => "空白表格",
                Language::English => "Empty table",
            })
            .into_any_element();
    }

    let col_count = rows.iter().map(Vec::len).max().unwrap_or(1).clamp(1, 32);
    let col_widths: Vec<f32> = (0..col_count)
        .map(|ci| {
            let max_chars = rows.iter().take(60).filter_map(|r| r.get(ci)).map(|c| c.chars().count()).max().unwrap_or(4);
            ((max_chars as f32) * 8.2 + 26.0).clamp(88.0, 260.0)
        })
        .collect();

    let sheet_bg = if p.is_dark { rgb(0x1E2026) } else { rgb(0xFFFFFF) };
    let col_hdr_bg = if p.is_dark { rgb(0x272A32) } else { rgb(0xF3F5F8) };
    let grid_border = if p.is_dark { rgb(0x343844) } else { rgb(0xD8DEE8) };

    // Excel / WPS Column Letters row (`A`, `B`, `C`, ...)
    let mut col_letters = div()
        .flex()
        .items_stretch()
        .bg(col_hdr_bg)
        .border_b_1()
        .border_color(grid_border)
        .child(div().w(px(44.)).flex_shrink_0().h(px(24.)).border_r_1().border_color(grid_border));
    for (ci, &cw) in col_widths.iter().enumerate() {
        col_letters = col_letters.child(
            div()
                .w(px(cw))
                .flex_shrink_0()
                .h(px(24.))
                .border_r_1()
                .border_color(grid_border)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(p.text_secondary))
                .child(excel_col_letter(ci)),
        );
    }

    let header_row = &rows[0];
    let mut header_el = div()
        .flex()
        .items_stretch()
        .bg(if p.is_dark { rgb(0x23262E) } else { rgb(0xF8FAFC) })
        .border_b_1()
        .border_color(rgb(p.border_strong))
        .child(
            div()
                .w(px(44.))
                .flex_shrink_0()
                .px_2()
                .py_1p5()
                .bg(col_hdr_bg)
                .border_r_1()
                .border_color(grid_border)
                .text_size(px(11.))
                .text_color(rgb(p.text_secondary))
                .text_right()
                .child("1"),
        );
    for (ci, &cw) in col_widths.iter().enumerate() {
        let txt = header_row.get(ci).map(String::as_str).unwrap_or("");
        header_el = header_el.child(
            div()
                .w(px(cw))
                .flex_shrink_0()
                .px_2p5()
                .py_1p5()
                .border_r_1()
                .border_color(grid_border)
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.text_primary))
                .truncate()
                .child(txt.to_owned()),
        );
    }

    let mut table = div()
        .rounded_lg()
        .bg(sheet_bg)
        .border_1()
        .border_color(grid_border)
        .shadow_sm()
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(col_letters)
        .child(header_el);

    let zebra_bg = if p.is_dark { rgba(0xFFFFFF05) } else { rgba(0x00000004) };
    for (ri, row) in rows.iter().skip(1).enumerate() {
        let mut r_el = div()
            .flex()
            .items_stretch()
            .bg(if ri % 2 == 1 { zebra_bg } else { rgba(0x00000000) })
            .border_b_1()
            .border_color(grid_border)
            .child(
                div()
                    .w(px(44.))
                    .flex_shrink_0()
                    .px_2()
                    .py_1p5()
                    .bg(col_hdr_bg)
                    .border_r_1()
                    .border_color(grid_border)
                    .text_size(px(11.))
                    .text_color(rgb(p.text_secondary))
                    .text_right()
                    .child(format!("{}", ri + 2)),
            );
        for (ci, &cw) in col_widths.iter().enumerate() {
            let txt = row.get(ci).map(String::as_str).unwrap_or("");
            let is_num = looks_numeric(txt);
            r_el = r_el.child(
                div()
                    .w(px(cw))
                    .flex_shrink_0()
                    .px_2p5()
                    .py_1p5()
                    .border_r_1()
                    .border_color(grid_border)
                    .text_xs()
                    .text_color(rgb(p.text_primary))
                    .when(is_num, |el| el.text_right())
                    .truncate()
                    .child(txt.to_owned()),
            );
        }
        table = table.child(r_el);
    }

    let summary_text = match lang {
        Language::ZhCn => format!("{} 行 × {} 列", rows.len(), col_count),
        Language::English => format!("{} rows × {} cols", rows.len(), col_count),
    };
    table = table.child(
        div()
            .px_3()
            .py_1p5()
            .bg(col_hdr_bg)
            .text_size(px(11.))
            .text_color(rgb(p.text_secondary))
            .child(summary_text),
    );

    div().id("file-table-hscroll").w_full().overflow_x_scroll().child(table).into_any_element()
}

#[cfg(test)]
mod tests
{
    use super::{parse_delimited_table, parse_markdown_sheets};

    #[test]
    fn parses_quoted_csv_and_markdown_workbook_sheets()
    {
        let csv = "Name,Notes,Amount\n\"Alpha, Inc.\",\"Quoted \"\"val\"\"\",1200\nBeta,Plain,340\n";
        let rows = parse_delimited_table(csv, ',');
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1], vec!["Alpha, Inc.", "Quoted \"val\"", "1200"]);

        let md = "## Revenue\n\n| Q | Total |\n| --- | --- |\n| Q1 | 100 |\n\n## Costs\n\n| Q | Total |\n| --- | --- |\n| Q1 | 40 |\n";
        let sheets = parse_markdown_sheets(md);
        assert_eq!(sheets.len(), 2);
        assert_eq!(sheets[0].0, "Revenue");
        assert_eq!(sheets[0].1.len(), 2);
        assert_eq!(sheets[1].0, "Costs");
    }
}
