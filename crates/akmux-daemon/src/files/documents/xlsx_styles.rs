//! XLSX `xl/styles.xml` parser and Excel numeric/serial-date formatters (`#43`).

use std::collections::HashMap;

use akmux_protocol::WorkspaceTextAlign;

use super::decode_xml_entities;
use super::docx_styles::{find_tag_attr, slice_between};
use super::zip_office::{find_exact_open_tag, has_docx_toggle, parse_hex_rgb, xml_attr};

#[derive(Default, Clone)]
pub(super) struct XlsxFontStyle
{
    pub bold: bool,
    pub italic: bool,
    pub size_x10: u16,
    pub color_rgb: Option<u32>,
}

#[derive(Default, Clone)]
pub(super) struct XlsxCellStyle
{
    pub font_idx: usize,
    pub fill_idx: usize,
    pub num_fmt_id: u32,
    pub align: WorkspaceTextAlign,
    pub wrap_text: bool,
}

#[derive(Default)]
pub(super) struct XlsxStyleSheet
{
    pub fonts: Vec<XlsxFontStyle>,
    pub fills: Vec<Option<u32>>,
    pub xfs: Vec<XlsxCellStyle>,
    pub custom_num_fmts: HashMap<u32, String>,
}

pub(super) fn parse_styles(xml: &str) -> XlsxStyleSheet
{
    let mut ss = XlsxStyleSheet::default();
    if let Some(nf) = slice_between(xml, "<numFmts", "</numFmts>") {
        let mut r = nf;
        while let Some(pos) = r.find("<numFmt ") {
            r = &r[pos..];
            let Some(gt) = r.find('>') else { break };
            if let (Some(id), Some(code)) = (xml_attr(&r[..gt], "numFmtId").and_then(|v| v.parse::<u32>().ok()), xml_attr(&r[..gt], "formatCode")) {
                ss.custom_num_fmts.insert(id, decode_xml_entities(code));
            }
            r = &r[gt + 1..];
        }
    }
    if let Some(fonts) = slice_between(xml, "<fonts", "</fonts>") {
        let mut r = fonts;
        while let Some(pos) = find_exact_open_tag(r, 0, "<font") {
            r = &r[pos..];
            let Some(gt) = r.find('>') else { break };
            if r.as_bytes().get(gt.saturating_sub(1)) == Some(&b'/') {
                ss.fonts.push(XlsxFontStyle::default());
                r = &r[gt + 1..];
                continue;
            }
            let Some(end) = r.find("</font>") else { break };
            let chunk = &r[..end];
            r = &r[end + 7..];
            let bold = has_docx_toggle(chunk, "b");
            let italic = has_docx_toggle(chunk, "i");
            let size_x10 = find_tag_attr(chunk, "<sz", "val")
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|p| p.is_finite() && *p > 0.0)
                .map(|p| (p * 10.0).clamp(0.0, 720.0) as u16)
                .unwrap_or(0);
            let color_rgb = find_tag_attr(chunk, "<color", "rgb").and_then(parse_hex_rgb);
            ss.fonts.push(XlsxFontStyle {
                bold,
                italic,
                size_x10,
                color_rgb,
            });
        }
    }
    if let Some(fills) = slice_between(xml, "<fills", "</fills>") {
        let mut r = fills;
        while let Some(pos) = find_exact_open_tag(r, 0, "<fill") {
            r = &r[pos..];
            let Some(gt) = r.find('>') else { break };
            if r.as_bytes().get(gt.saturating_sub(1)) == Some(&b'/') {
                ss.fills.push(None);
                r = &r[gt + 1..];
                continue;
            }
            let Some(end) = r.find("</fill>") else { break };
            let chunk = &r[..end];
            r = &r[end + 7..];
            let bg = if chunk.contains("patternType=\"solid\"") || chunk.contains("patternType='solid'") {
                find_tag_attr(chunk, "<fgColor", "rgb")
                    .and_then(parse_hex_rgb)
                    .or_else(|| find_tag_attr(chunk, "<fgColor", "theme").and_then(|t| t.parse::<u8>().ok()).and_then(office_theme_fill_rgb))
            } else {
                None
            };
            ss.fills.push(bg);
        }
    }
    if let Some(xfs) = slice_between(xml, "<cellXfs", "</cellXfs>") {
        let mut r = xfs;
        while let Some(pos) = r.find("<xf ") {
            r = &r[pos..];
            let Some(gt) = r.find('>') else { break };
            let open = &r[..gt];
            let chunk = if open.ends_with('/') {
                r = &r[gt + 1..];
                open
            } else if let Some(end) = r.find("</xf>") {
                let c = &r[..end];
                r = &r[end + 5..];
                c
            } else {
                break;
            };
            let font_idx = xml_attr(open, "fontId").and_then(|v| v.parse().ok()).unwrap_or(0);
            let fill_idx = xml_attr(open, "fillId").and_then(|v| v.parse().ok()).unwrap_or(0);
            let num_fmt_id = xml_attr(open, "numFmtId").and_then(|v| v.parse().ok()).unwrap_or(0);
            let align = match find_tag_attr(chunk, "<alignment", "horizontal").unwrap_or("") {
                "center" => WorkspaceTextAlign::Center,
                "right" => WorkspaceTextAlign::Right,
                _ => WorkspaceTextAlign::Left,
            };
            let wrap_text = find_tag_attr(chunk, "<alignment", "wrapText").is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
            ss.xfs.push(XlsxCellStyle {
                font_idx,
                fill_idx,
                num_fmt_id,
                align,
                wrap_text,
            });
        }
    }
    ss
}

fn office_theme_fill_rgb(theme_idx: u8) -> Option<u32>
{
    match theme_idx {
        0 => Some(0xFFFFFF),
        2 => Some(0xE7E6E6),
        3 => Some(0x44546A),
        4 => Some(0xD9E1F2),
        5 => Some(0xFCE4D6),
        6 => Some(0xEDEDED),
        7 => Some(0xFFF2CC),
        8 => Some(0xD9E1F2),
        9 => Some(0xE2EFDA),
        _ => None,
    }
}

pub(super) fn format_xlsx_numeric(raw: &str, num_fmt_id: u32, custom: &HashMap<u32, String>) -> (String, bool)
{
    if raw.is_empty() {
        return (String::new(), false);
    }
    let Ok(val) = raw.parse::<f64>() else {
        return (decode_xml_entities(raw), false);
    };
    let custom_code = custom.get(&num_fmt_id).map(String::as_str).unwrap_or("");
    let is_date =
        matches!(num_fmt_id, 14..=22 | 45..=47) || (!custom_code.is_empty() && (custom_code.contains("yy") || custom_code.contains("mm/dd") || custom_code.contains("yyyy")));
    if is_date && (1.0..=100_000.0).contains(&val) {
        return (excel_serial_to_date_str(val), false);
    }
    if matches!(num_fmt_id, 9 | 10) || custom_code.contains('%') {
        return (format!("{:.1}%", val * 100.0), true);
    }
    if val.fract().abs() < 1e-9 && val.abs() < 1e14 {
        (format!("{}", val as i64), true)
    } else {
        let s = format!("{val:.2}");
        (s.trim_end_matches('0').trim_end_matches('.').to_owned(), true)
    }
}

pub(super) fn excel_serial_to_date_str(serial: f64) -> String
{
    let days = serial.floor() as i64;
    let adj = if days > 59 { days - 2 } else { days - 1 };
    let base = chrono::NaiveDate::from_ymd_opt(1900, 1, 1);
    if let Some(d) = base.and_then(|b| b.checked_add_signed(chrono::Duration::days(adj))) {
        d.format("%Y-%m-%d").to_string()
    } else {
        format!("{serial:.0}")
    }
}
