//! Built-in pure-Rust Excel / WPS Spreadsheets Workbook Viewer (`#43`).
//!
//! Renders `WorkspaceSpreadsheetDoc` (`.xlsx`, `.xls`, `.ods`) with an interactive Formula Bar
//! (`A1`, `fx`), parsed column widths, merged cell spans (`col_span`), real cell background fill &
//! text colors, bold/italic/alignment, row numbers, Excel column letters, and bottom sheet tabs.

use akmux_protocol::{WorkspaceFilePreview, WorkspaceSheet, WorkspaceSheetCell, WorkspaceSpreadsheetDoc, WorkspaceTextAlign};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::office_primitives::{excel_col_letter, rgb_luminance};
use crate::i18n::Language;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

const MAX_SHEET_COLS: usize = 40;

fn resolve_sheet_col_widths(sheet: &WorkspaceSheet, zoom: f32) -> Vec<f32>
{
    let col_count = usize::from(sheet.col_count.max(1)).min(40);
    (0..col_count)
        .map(|ci| {
            let base = if let Some(&w) = sheet.col_widths_px.get(ci).filter(|&&w| w > 0) {
                f32::from(w)
            } else {
                let max_chars = sheet
                    .rows
                    .iter()
                    .take(80)
                    .filter_map(|r| r.cells.iter().find(|c| usize::from(c.col) == ci && c.col_span <= 1))
                    .map(|c| c.value.chars().count())
                    .max()
                    .unwrap_or(5);
                ((max_chars as f32) * 8.4 + 24.0).clamp(84.0, 260.0)
            };
            (base * zoom).clamp(56.0, 420.0)
        })
        .collect()
}

impl AkironMuxApp
{
    /// Renders `WorkspaceSpreadsheetDoc` with Excel/WPS ribbon, formula bar, styled merged grid, and bottom tabs (`#43`).
    pub(super) fn render_spreadsheet_view(&self, prev: &WorkspaceFilePreview, wb: &WorkspaceSpreadsheetDoc, p: NeutralPalette, cx: &mut Context<Self>) -> AnyElement
    {
        let lang = self.state.language;
        if wb.sheets.is_empty() {
            return div()
                .p_6()
                .text_xs()
                .text_color(rgb(p.text_secondary))
                .child(match lang {
                    Language::ZhCn => "空白工作簿",
                    Language::English => "Empty workbook",
                })
                .into_any_element();
        }

        let active_idx = self.file_xlsx_sheet_idx.min(wb.sheets.len().saturating_sub(1));
        let sheet = &wb.sheets[active_idx];
        let zoom = (self.file_image_zoom * 100.0).round().clamp(70.0, 160.0) / 100.0;
        let col_widths = resolve_sheet_col_widths(sheet, zoom);
        let col_count = col_widths.len();

        let fmt_badge = prev.document_format.as_deref().unwrap_or("XLSX").to_ascii_uppercase();
        let summary = match lang {
            Language::ZhCn => format!("{} 个工作表 · {} 行 × {} 列", wb.sheets.len(), sheet.rows.len(), col_count),
            Language::English => format!("{} sheet(s) · {} rows × {} cols", wb.sheets.len(), sheet.rows.len(), col_count),
        };
        let toolbar = self.render_doc_zoom_toolbar(fmt_badge, 0x107C41, summary, (0.7, 1.6), p, cx);

        // Selected cell address + live Formula Bar (`A1`, `fx =SUM(...)`)
        let (sel_row, sel_col) = self
            .file_sheet_selected_cell
            .unwrap_or_else(|| sheet.rows.first().and_then(|r| r.cells.first().map(|c| (r.row_num, c.col))).unwrap_or((1, 0)));
        let selected_cell: Option<&WorkspaceSheetCell> = sheet.rows.iter().find(|r| r.row_num == sel_row).and_then(|r| r.cells.iter().find(|c| c.col == sel_col));
        let sel_ref = format!("{}{}", excel_col_letter(usize::from(sel_col)), sel_row);
        let formula_bar_text = selected_cell
            .map(|c| match c.formula.as_deref() {
                Some(f) => format!("={f}   →   {}", c.value),
                None => c.value.clone(),
            })
            .unwrap_or_default();

        let formula_bar = div()
            .w_full()
            .h(px(30.))
            .px_3()
            .bg(rgb(p.card_bg))
            .border_b_1()
            .border_color(rgb(p.border))
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .w(px(54.))
                    .h(px(22.))
                    .rounded(px(4.))
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_primary))
                    .child(sel_ref),
            )
            .child(div().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).italic().text_color(rgb(0x107C41)).child("fx"))
            .child(div().w(px(1.)).h(px(16.)).bg(rgb(p.border)))
            .child(div().flex_1().min_w_0().text_xs().text_color(rgb(p.text_primary)).truncate().child(formula_bar_text));

        // Authentic worksheet colors (white paper grid in light mode; clean neutral grid in dark mode)
        let sheet_bg = if p.is_dark { rgb(0x1A1D24) } else { rgb(0xFFFFFF) };
        let hdr_bg = if p.is_dark { rgb(0x252932) } else { rgb(0xF3F5F8) };
        let grid_border = if p.is_dark { rgb(0x323744) } else { rgb(0xD8DEE8) };
        let default_ink = if p.is_dark { 0xE5E7EB } else { 0x1F2328 };
        let excel_green = rgb(0x107C41);

        // Column header bar (`A`, `B`, `C`, ...)
        let mut col_hdr = div()
            .flex()
            .items_stretch()
            .bg(hdr_bg)
            .border_b_1()
            .border_color(grid_border)
            .child(div().w(px(44.)).h(px(24.)).flex_shrink_0().border_r_1().border_color(grid_border).bg(hdr_bg));
        for (ci, &cw) in col_widths.iter().enumerate() {
            let col_active = usize::from(sel_col) == ci;
            col_hdr = col_hdr.child(
                div()
                    .w(px(cw))
                    .h(px(24.))
                    .flex_shrink_0()
                    .border_r_1()
                    .border_color(grid_border)
                    .when(col_active, |el| el.bg(rgba(0x107C411E)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.5))
                    .font_weight(if col_active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                    .text_color(if col_active { excel_green } else { rgb(p.text_secondary) })
                    .child(excel_col_letter(ci)),
            );
        }

        let mut grid = div().bg(sheet_bg).flex().flex_col().child(col_hdr);
        let cell_font_px = (12.0 * zoom).clamp(10.0, 18.0);

        for row in &sheet.rows {
            let row_active = row.row_num == sel_row;
            let row_h = (f32::from(row.height_px.max(24)) * zoom).clamp(22.0, 96.0);
            let mut row_cells: [Option<&WorkspaceSheetCell>; MAX_SHEET_COLS] = [None; MAX_SHEET_COLS];
            for c in &row.cells {
                let idx = usize::from(c.col);
                if idx < MAX_SHEET_COLS {
                    row_cells[idx] = Some(c);
                }
            }

            let mut r_el = div().flex().items_stretch().min_h(px(row_h)).border_b_1().border_color(grid_border).child(
                div()
                    .w(px(44.))
                    .flex_shrink_0()
                    .px_2()
                    .bg(if row_active { rgba(0x107C411E) } else { hdr_bg })
                    .border_r_1()
                    .border_color(grid_border)
                    .flex()
                    .items_center()
                    .justify_end()
                    .text_size(px(10.5))
                    .font_weight(if row_active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .text_color(if row_active { excel_green } else { rgb(p.text_secondary) })
                    .child(row.row_num.to_string()),
            );

            let mut ci = 0usize;
            while ci < col_count {
                if let Some(cell) = row_cells.get(ci).copied().flatten() {
                    let span = usize::from(cell.col_span.max(1)).min(col_count - ci);
                    let total_w: f32 = col_widths[ci..ci + span].iter().sum();
                    let is_sel = row_active && usize::from(sel_col) == ci;
                    let ink = match (cell.color_rgb, cell.bg_rgb) {
                        (Some(c), _) => c,
                        (None, Some(bg)) => {
                            if rgb_luminance(bg) < 0.48 {
                                0xFFFFFF
                            } else {
                                0x1F2328
                            }
                        }
                        (None, None) => default_ink,
                    };
                    let c_row = row.row_num;
                    let c_col = cell.col;
                    let sz = if cell.font_size_x10 > 0 {
                        (f32::from(cell.font_size_x10) / 10.0 * zoom).clamp(10.0, 22.0)
                    } else {
                        cell_font_px
                    };

                    let mut c_div = div()
                        .id(SharedString::from(format!("sh-c-{active_idx}-{c_row}-{c_col}")))
                        .w(px(total_w))
                        .flex_shrink_0()
                        .px_2()
                        .py_1()
                        .cursor_pointer()
                        .border_r_1()
                        .border_color(grid_border)
                        .when_some(cell.bg_rgb, |el, bg| el.bg(rgb(bg)))
                        .when(is_sel, |el| el.border_2().border_color(excel_green))
                        .flex()
                        .items_center()
                        .when(cell.align == WorkspaceTextAlign::Center, |el| el.justify_center())
                        .when(cell.align == WorkspaceTextAlign::Right, |el| el.justify_end())
                        .text_size(px(sz))
                        .text_color(rgb(ink))
                        .when(cell.bold, |el| el.font_weight(FontWeight::BOLD))
                        .when(cell.italic, |el| el.italic())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.file_sheet_selected_cell = Some((c_row, c_col));
                            cx.notify();
                        }));
                    if cell.wrap_text {
                        c_div = c_div.child(div().w_full().min_w_0().child(cell.value.clone()));
                    } else {
                        c_div = c_div.child(div().w_full().min_w_0().truncate().child(cell.value.clone()));
                    }
                    r_el = r_el.child(c_div);
                    ci += span;
                } else {
                    let c_row = row.row_num;
                    let c_col = ci as u16;
                    let is_sel = row_active && usize::from(sel_col) == ci;
                    r_el = r_el.child(
                        div()
                            .id(SharedString::from(format!("sh-e-{active_idx}-{c_row}-{c_col}")))
                            .w(px(col_widths[ci]))
                            .flex_shrink_0()
                            .cursor_pointer()
                            .border_r_1()
                            .border_color(grid_border)
                            .when(is_sel, |el| el.border_2().border_color(excel_green))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.file_sheet_selected_cell = Some((c_row, c_col));
                                cx.notify();
                            })),
                    );
                    ci += 1;
                }
            }
            grid = grid.child(r_el);
        }

        // Authentic bottom Excel/WPS Sheet Tab strip
        let mut sheet_tabs = div()
            .w_full()
            .px_3()
            .py_1p5()
            .bg(rgb(p.sidebar_bg))
            .border_t_1()
            .border_color(rgb(p.border))
            .flex()
            .items_center()
            .flex_wrap()
            .gap_1p5();
        for (si, sh) in wb.sheets.iter().enumerate() {
            let active = si == active_idx;
            sheet_tabs = sheet_tabs.child(
                div()
                    .id(SharedString::from(format!("wb-sheet-tab-{si}")))
                    .h(px(26.))
                    .px_2p5()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(if active { sheet_bg } else { rgba(0x00000000) })
                    .border_1()
                    .border_color(if active { rgb(p.border_strong) } else { rgba(0x00000000) })
                    .when(active, |el| el.border_b_2().border_color(excel_green))
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .text_color(if active { excel_green } else { rgb(p.text_secondary) })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.file_xlsx_sheet_idx = si;
                        this.file_sheet_selected_cell = None;
                        cx.notify();
                    }))
                    .child(lucide(IconName::FileSpreadsheet, 12., if active { 0x107C41 } else { p.text_secondary }))
                    .child(sh.name.clone()),
            );
        }

        div()
            .w_full()
            .min_h_full()
            .bg(sheet_bg)
            .flex()
            .flex_col()
            .child(toolbar)
            .child(formula_bar)
            .child(div().id("sheet-grid-hscroll").w_full().flex_1().overflow_x_scroll().child(grid))
            .child(sheet_tabs)
            .into_any_element()
    }
}
