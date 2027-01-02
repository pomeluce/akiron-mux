//! Pure-Rust rich spreadsheet parser (`#43`):
//! - `.xlsx`: full OOXML style/merge/column-width/formula parsing (`xlsx_styles.rs`)
//! - `.xls` & `.ods`: native pure-Rust `calamine` workbook reader (zero external software!)

use std::collections::HashMap;
use std::io::Cursor;

use akmux_protocol::*;
use calamine::{open_workbook_auto_from_rs, Data, Reader};

use super::decode_xml_entities;
use super::docx_styles::slice_between;
use super::xlsx_styles::{excel_serial_to_date_str, format_xlsx_numeric, parse_styles, XlsxStyleSheet};
use super::zip_office::{extract_plain_xml_text, parse_rels_xml, read_zip_entries, xml_attr};

const MAX_ROWS_PER_SHEET: usize = 350;
const MAX_COLS_PER_SHEET: usize = 40;

pub(super) fn parse_spreadsheet_structured(fmt: &str, bytes: &[u8]) -> Option<WorkspaceSpreadsheetDoc>
{
    match fmt {
        "xlsx" => parse_xlsx_rich(bytes).or_else(|| parse_via_calamine(bytes)),
        "xls" | "ods" => parse_via_calamine(bytes),
        _ => None,
    }
}

fn parse_via_calamine(bytes: &[u8]) -> Option<WorkspaceSpreadsheetDoc>
{
    let cursor = Cursor::new(bytes);
    let mut wb = open_workbook_auto_from_rs(cursor).ok()?;
    let names: Vec<String> = wb.sheet_names().to_vec();
    let mut sheets = Vec::new();
    for name in names.into_iter().take(16) {
        let Ok(range) = wb.worksheet_range(&name) else { continue };
        let mut rows = Vec::new();
        let mut max_col = 1usize;
        for (ri, r) in range.rows().take(MAX_ROWS_PER_SHEET).enumerate() {
            let mut cells = Vec::new();
            for (ci, val) in r.iter().take(MAX_COLS_PER_SHEET).enumerate() {
                let (text, is_num) = format_calamine_cell(val);
                if text.is_empty() {
                    continue;
                }
                max_col = max_col.max(ci + 1);
                cells.push(WorkspaceSheetCell {
                    col: ci as u16,
                    value: text,
                    formula: None,
                    col_span: 1,
                    row_span: 1,
                    bold: ri == 0,
                    italic: false,
                    font_size_x10: 0,
                    color_rgb: None,
                    bg_rgb: None,
                    align: if is_num { WorkspaceTextAlign::Right } else { WorkspaceTextAlign::Left },
                    is_numeric: is_num,
                    wrap_text: false,
                });
            }
            if !cells.is_empty() {
                rows.push(WorkspaceSheetRow {
                    row_num: (ri + 1) as u32,
                    height_px: 26,
                    cells,
                });
            }
        }
        sheets.push(WorkspaceSheet {
            name,
            col_count: max_col as u16,
            col_widths_px: vec![],
            rows,
        });
    }
    (!sheets.is_empty()).then_some(WorkspaceSpreadsheetDoc { sheets })
}

fn format_calamine_cell(v: &Data) -> (String, bool)
{
    match v {
        Data::Empty => (String::new(), false),
        Data::String(s) | Data::DateTimeIso(s) | Data::DurationIso(s) => (s.clone(), false),
        Data::Int(i) => (i.to_string(), true),
        Data::Float(f) => {
            if f.fract().abs() < 1e-9 && f.abs() < 1e14 {
                (format!("{}", *f as i64), true)
            } else {
                (format!("{f:.2}").trim_end_matches('0').trim_end_matches('.').to_owned(), true)
            }
        }
        Data::Bool(b) => (if *b { "TRUE" } else { "FALSE" }.into(), false),
        Data::DateTime(dt) => (excel_serial_to_date_str(dt.as_f64()), false),
        Data::Error(e) => (format!("#{e:?}"), false),
    }
}

fn parse_xlsx_rich(bytes: &[u8]) -> Option<WorkspaceSpreadsheetDoc>
{
    let entries = read_zip_entries(bytes)?;
    let shared: Vec<String> = entries
        .get("xl/sharedStrings.xml")
        .map(|d| parse_shared_strings(&String::from_utf8_lossy(d)))
        .unwrap_or_default();
    let styles = entries.get("xl/styles.xml").map(|d| parse_styles(&String::from_utf8_lossy(d))).unwrap_or_default();
    let sheet_names = parse_sheet_names(&entries);

    let mut sheet_files: Vec<(u32, String, &Vec<u8>)> = entries
        .iter()
        .filter_map(|(name, data)| {
            let num: u32 = name.strip_prefix("xl/worksheets/sheet")?.strip_suffix(".xml")?.parse().ok()?;
            let display = sheet_names.get(&num).cloned().unwrap_or_else(|| format!("Sheet {num}"));
            Some((num, display, data))
        })
        .collect();
    sheet_files.sort_by_key(|(n, _, _)| *n);
    if sheet_files.is_empty() {
        return None;
    }

    let mut sheets = Vec::new();
    for (_, name, data) in sheet_files.into_iter().take(16) {
        let xml = String::from_utf8_lossy(data);
        sheets.push(parse_xlsx_sheet(&name, &xml, &shared, &styles));
    }
    Some(WorkspaceSpreadsheetDoc { sheets })
}

fn parse_xlsx_sheet(name: &str, xml: &str, shared: &[String], styles: &XlsxStyleSheet) -> WorkspaceSheet
{
    let col_widths_px = parse_col_widths(xml);
    let merges = parse_merge_cells(xml);

    let mut rows = Vec::new();
    let mut max_col = col_widths_px.len().clamp(1, MAX_COLS_PER_SHEET);
    let mut rest = xml;
    while let Some(rs) = rest.find("<row") {
        rest = &rest[rs..];
        let Some(gt) = rest.find('>') else { break };
        let open_row = &rest[..gt];
        if open_row.ends_with('/') {
            rest = &rest[gt + 1..];
            continue;
        }
        let Some(re) = rest.find("</row>") else { break };
        let row_num = xml_attr(open_row, "r").and_then(|v| v.parse::<u32>().ok()).unwrap_or(rows.len() as u32 + 1);
        let height_px = xml_attr(open_row, "ht")
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|pt| pt.is_finite() && *pt > 0.0)
            .map(|pt| (pt * 1.33).clamp(22.0, 96.0) as u16)
            .unwrap_or(26);
        let row_chunk = &rest[gt + 1..re];
        rest = &rest[re + 6..];

        let mut cells = Vec::new();
        let mut cr = row_chunk;
        let mut auto_col = 0usize;
        while let Some(cs) = cr.find("<c ") {
            cr = &cr[cs..];
            let Some(cgt) = cr.find('>') else { break };
            let open_tag = &cr[..cgt];
            let is_self = open_tag.ends_with('/');
            let (cell_xml, adv) = if is_self {
                (open_tag, cgt + 1)
            } else if let Some(ce) = cr.find("</c>") {
                (&cr[..ce], ce + 4)
            } else {
                break;
            };
            cr = &cr[adv..];

            let col_idx = xml_attr(open_tag, "r").and_then(col_index_from_ref).unwrap_or(auto_col);
            auto_col = col_idx + 1;
            if col_idx >= MAX_COLS_PER_SHEET {
                continue;
            }
            let style_idx = xml_attr(open_tag, "s").and_then(|v| v.parse::<usize>().ok());
            let xf = style_idx.and_then(|i| styles.xfs.get(i));
            let font = xf.and_then(|x| styles.fonts.get(x.font_idx));
            let bg_rgb = xf.and_then(|x| styles.fills.get(x.fill_idx).copied().flatten());

            let cell_type = xml_attr(open_tag, "t").unwrap_or("");
            let raw_val = slice_between(cell_xml, "<v>", "</v>").map(|s| &s[3..]).unwrap_or("").trim();
            let formula = slice_between(cell_xml, "<f", "</f>")
                .and_then(|s| s.find('>').map(|g| decode_xml_entities(s[g + 1..].trim())))
                .filter(|f| !f.is_empty());

            let (value, is_numeric) = match cell_type {
                "s" => (raw_val.parse::<usize>().ok().and_then(|i| shared.get(i)).cloned().unwrap_or_default(), false),
                "inlineStr" => (extract_plain_xml_text(cell_xml), false),
                "b" => (if raw_val == "1" { "TRUE" } else { "FALSE" }.into(), false),
                "str" => (decode_xml_entities(raw_val), false),
                _ if cell_xml.contains("<is>") => (extract_plain_xml_text(cell_xml), false),
                _ => format_xlsx_numeric(raw_val, xf.map(|x| x.num_fmt_id).unwrap_or(0), &styles.custom_num_fmts),
            };

            let (col_span, row_span) = merges.get(&(row_num, col_idx as u16)).copied().unwrap_or((1, 1));
            if value.is_empty() && bg_rgb.is_none() && col_span == 1 {
                continue;
            }
            max_col = max_col.max((col_idx + col_span as usize).min(MAX_COLS_PER_SHEET));
            let align = xf.map(|x| x.align).unwrap_or(if is_numeric { WorkspaceTextAlign::Right } else { WorkspaceTextAlign::Left });
            cells.push(WorkspaceSheetCell {
                col: col_idx as u16,
                value,
                formula,
                col_span,
                row_span,
                bold: font.is_some_and(|f| f.bold),
                italic: font.is_some_and(|f| f.italic),
                font_size_x10: font.map(|f| f.size_x10).unwrap_or(0),
                color_rgb: font.and_then(|f| f.color_rgb),
                bg_rgb,
                align,
                is_numeric,
                wrap_text: xf.is_some_and(|x| x.wrap_text),
            });
        }

        if !cells.is_empty() {
            rows.push(WorkspaceSheetRow { row_num, height_px, cells });
            if rows.len() >= MAX_ROWS_PER_SHEET {
                break;
            }
        }
    }

    WorkspaceSheet {
        name: name.to_owned(),
        col_count: max_col.max(1) as u16,
        col_widths_px,
        rows,
    }
}

fn parse_col_widths(xml: &str) -> Vec<u16>
{
    let mut out = Vec::new();
    let Some(cols) = slice_between(xml, "<cols", "</cols>") else { return out };
    let mut r = cols;
    while let Some(pos) = r.find("<col ") {
        r = &r[pos..];
        let Some(gt) = r.find('>') else { break };
        let tag = &r[..gt];
        r = &r[gt + 1..];
        let min_c = xml_attr(tag, "min").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1);
        let max_c = xml_attr(tag, "max").and_then(|v| v.parse::<usize>().ok()).unwrap_or(min_c).min(MAX_COLS_PER_SHEET);
        let w = xml_attr(tag, "width")
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(12.0);
        let px_w = (w * 7.8 + 16.0).clamp(64.0, 320.0) as u16;
        if max_c >= min_c && min_c >= 1 {
            if out.len() < max_c {
                out.resize(max_c, 110);
            }
            for item in out.iter_mut().take(max_c).skip(min_c - 1) {
                *item = px_w;
            }
        }
    }
    out
}

fn parse_merge_cells(xml: &str) -> HashMap<(u32, u16), (u16, u16)>
{
    let mut out = HashMap::new();
    let Some(mc) = slice_between(xml, "<mergeCells", "</mergeCells>") else { return out };
    let mut r = mc;
    while let Some(pos) = r.find("<mergeCell ") {
        r = &r[pos..];
        let Some(gt) = r.find('>') else { break };
        if let Some(ref_str) = xml_attr(&r[..gt], "ref") {
            if let Some((start, end)) = ref_str.split_once(':') {
                if let (Some((sr, sc)), Some((er, ec))) = (parse_cell_ref(start), parse_cell_ref(end)) {
                    let cspan = (ec.saturating_sub(sc) + 1).clamp(1, 16) as u16;
                    let rspan = (er.saturating_sub(sr) + 1).clamp(1, 32) as u16;
                    out.insert((sr, sc as u16), (cspan, rspan));
                }
            }
        }
        r = &r[gt + 1..];
    }
    out
}

fn parse_cell_ref(r: &str) -> Option<(u32, usize)>
{
    let col = col_index_from_ref(r)?;
    let digits: String = r.chars().skip_while(|c| c.is_ascii_alphabetic()).collect();
    let row = digits.parse::<u32>().ok()?;
    Some((row, col))
}

pub(super) fn col_index_from_ref(cell_ref: &str) -> Option<usize>
{
    let mut idx = 0usize;
    let mut saw = false;
    for b in cell_ref.bytes() {
        if b.is_ascii_alphabetic() {
            saw = true;
            let digit = (b.to_ascii_uppercase() - b'A') as usize + 1;
            idx = idx.checked_mul(26)?.checked_add(digit)?;
        } else {
            break;
        }
    }
    saw.then(|| idx.saturating_sub(1))
}

fn parse_shared_strings(xml: &str) -> Vec<String>
{
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(s) = rest.find("<si") {
        rest = &rest[s..];
        let Some(e) = rest.find("</si>") else { break };
        out.push(extract_plain_xml_text(&rest[..e + 5]));
        rest = &rest[e + 5..];
    }
    out
}

fn parse_sheet_names(entries: &HashMap<String, Vec<u8>>) -> HashMap<u32, String>
{
    let mut out = HashMap::new();
    let Some(wb_bytes) = entries.get("xl/workbook.xml") else { return out };
    let wb = String::from_utf8_lossy(wb_bytes);
    let mut rel_targets: HashMap<String, u32> = HashMap::new();
    for (id, target) in parse_rels_xml(entries.get("xl/_rels/workbook.xml.rels")) {
        if let Some(num) = target
            .rsplit('/')
            .next()
            .and_then(|f| f.strip_prefix("sheet"))
            .and_then(|s| s.strip_suffix(".xml"))
            .and_then(|n| n.parse::<u32>().ok())
        {
            rel_targets.insert(id, num);
        }
    }
    let mut r = wb.as_ref();
    let mut seq = 1u32;
    while let Some(pos) = r.find("<sheet ") {
        r = &r[pos..];
        let Some(gt) = r.find('>') else { break };
        let tag = &r[..gt];
        if let Some(name) = xml_attr(tag, "name") {
            let num = xml_attr(tag, "r:id").and_then(|rid| rel_targets.get(rid).copied()).unwrap_or(seq);
            out.insert(num, decode_xml_entities(name));
            seq += 1;
        }
        r = &r[gt + 1..];
    }
    out
}
