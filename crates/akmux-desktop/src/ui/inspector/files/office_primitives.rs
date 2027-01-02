//! Shared pure-Rust Office viewer primitives (`A3`): Excel column naming, contrast luminance,
//! continuous `StyledText` run builder, and styled Office table renderer.

use std::ops::Range;

use akmux_protocol::{WorkspaceTextAlign, WorkspaceTextRun, WorkspaceWordTableRow};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

/// Converts a 0-based column index to Excel column letters (`0 -> A`, `25 -> Z`, `26 -> AA`).
pub(super) fn excel_col_letter(mut idx: usize) -> String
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

/// Computes WCAG relative luminance (`0.0..=1.0`) for automatic contrast-aware text on custom fills.
pub(super) fn rgb_luminance(hex: u32) -> f32
{
    let r = ((hex >> 16) & 0xFF) as f32 / 255.0;
    let g = ((hex >> 8) & 0xFF) as f32 / 255.0;
    let b = (hex & 0xFF) as f32 / 255.0;
    0.299 * r + 0.587 * g + 0.114 * b
}

/// Builds a continuously-wrapping GPUI `StyledText` preserving every inline run's weight,
/// italic, underline, strikethrough, color, and highlight shading.
pub(super) fn build_styled_runs_text(runs: &[WorkspaceTextRun], default_ink: u32) -> StyledText
{
    let mut full = String::new();
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for run in runs {
        if run.text.is_empty() {
            continue;
        }
        let start = full.len();
        full.push_str(&run.text);
        let end = full.len();

        let mut style = HighlightStyle::default();
        let mut touched = false;
        if run.bold {
            style.font_weight = Some(FontWeight::BOLD);
            touched = true;
        }
        if run.italic {
            style.font_style = Some(FontStyle::Italic);
            touched = true;
        }
        if run.underline {
            style.underline = Some(UnderlineStyle {
                thickness: px(1.),
                color: None,
                wavy: false,
            });
            touched = true;
        }
        if run.strikethrough {
            style.strikethrough = Some(StrikethroughStyle { thickness: px(1.), color: None });
            touched = true;
        }
        if run.code {
            style.color = Some(Hsla::from(rgb(0xB42318)));
            style.background_color = Some(Hsla::from(rgb(0xF1F5F9)));
            touched = true;
        } else {
            if let Some(col) = run.color_rgb {
                style.color = Some(Hsla::from(rgb(col)));
                touched = true;
            } else if default_ink != 0x1F2328 {
                style.color = Some(Hsla::from(rgb(default_ink)));
                touched = true;
            }
            if let Some(bg) = run.bg_rgb {
                style.background_color = Some(Hsla::from(rgb(bg)));
                touched = true;
            }
        }
        if touched {
            highlights.push((start..end, style));
        }
    }
    if highlights.is_empty() {
        StyledText::new(full)
    } else {
        StyledText::new(full).with_highlights(highlights)
    }
}

/// Renders a styled Office table (shared between Word paper pages and PowerPoint slides).
pub(super) fn render_office_table(rows: &[WorkspaceWordTableRow], col_weights: &[u16], scale: f32, compact: bool) -> Div
{
    let border_col = rgb(0xCBD5E1);
    let hdr_bg = rgb(0xEFF4FA);
    let zebra_bg = rgb(0xF8FAFC);
    let pad_x = if compact { px(6. * scale) } else { px(9. * scale) };
    let pad_y = if compact { px(4. * scale) } else { px(6. * scale) };
    let font_px = ((if compact { 11.0 } else { 12.5 }) * scale).clamp(9.0, 22.0);

    let mut tbl = div()
        .w_full()
        .rounded(px(3.))
        .border_1()
        .border_color(border_col)
        .bg(rgb(0xFFFFFF))
        .overflow_hidden()
        .flex()
        .flex_col();

    for (ri, row) in rows.iter().enumerate() {
        let mut r_el = div()
            .w_full()
            .flex()
            .items_stretch()
            .when(ri > 0, |el| el.border_t_1().border_color(border_col))
            .bg(if row.is_header {
                hdr_bg
            } else if ri % 2 == 0 {
                zebra_bg
            } else {
                rgb(0xFFFFFF)
            });

        let mut col_cursor = 0usize;
        for (ci, cell) in row.cells.iter().enumerate() {
            let span = cell.col_span.max(1) as usize;
            let weight: f32 = if !col_weights.is_empty() {
                (col_cursor..col_cursor + span)
                    .map(|idx| col_weights.get(idx).copied().unwrap_or(100) as f32)
                    .sum::<f32>()
                    .max(40.0)
            } else {
                span as f32
            };
            col_cursor += span;

            let default_ink = cell.bg_rgb.map(|bg| if rgb_luminance(bg) < 0.45 { 0xFFFFFF } else { 0x1F2328 }).unwrap_or(0x1F2328);

            let mut c_el = div()
                .flex_basis(px(0.))
                .flex_grow(weight)
                .min_w_0()
                .px(pad_x)
                .py(pad_y)
                .when(ci > 0, |el| el.border_l_1().border_color(border_col))
                .when_some(cell.bg_rgb, |el, bg| el.bg(rgb(bg)))
                .flex()
                .flex_col()
                .gap(px(2.))
                .text_size(px(font_px))
                .line_height(px(font_px * 1.45))
                .text_color(rgb(default_ink))
                .when(cell.is_header, |el| el.font_weight(FontWeight::SEMIBOLD))
                .when(cell.align == WorkspaceTextAlign::Center, |el| el.text_center())
                .when(cell.align == WorkspaceTextAlign::Right, |el| el.text_right());

            if cell.paragraphs.is_empty() {
                c_el = c_el.child(" ");
            } else {
                for para_runs in &cell.paragraphs {
                    c_el = c_el.child(build_styled_runs_text(para_runs, default_ink));
                }
            }
            r_el = r_el.child(c_el);
        }
        tbl = tbl.child(r_el);
    }
    tbl
}

#[cfg(test)]
mod tests
{
    use super::{excel_col_letter, rgb_luminance};

    #[test]
    fn shared_office_primitives_and_bmp_ico_image_features_work()
    {
        assert_eq!(excel_col_letter(0), "A");
        assert_eq!(excel_col_letter(25), "Z");
        assert_eq!(excel_col_letter(26), "AA");
        assert!(rgb_luminance(0xFFFFFF) > 0.99);
        assert!(rgb_luminance(0x000000) < 0.01);

        // Verify `image` crate BMP and ICO codecs enabled in `Cargo.toml` (`L2`).
        let mut bmp_bytes = std::io::Cursor::new(Vec::new());
        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([0x12, 0x34, 0x56, 0xFF]));
        img.write_to(&mut bmp_bytes, image::ImageFormat::Bmp).expect("encode bmp");
        let dec_bmp = image::load_from_memory(bmp_bytes.get_ref()).expect("decode bmp");
        assert_eq!(dec_bmp.width(), 2);

        let mut ico_bytes = std::io::Cursor::new(Vec::new());
        img.write_to(&mut ico_bytes, image::ImageFormat::Ico).expect("encode ico");
        let dec_ico = image::load_from_memory(ico_bytes.get_ref()).expect("decode ico");
        assert_eq!(dec_ico.height(), 2);
    }
}
