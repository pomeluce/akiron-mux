//! Pure-Rust XLSX and PPTX OOXML extractors (real workbook sheet names, sparse columns, slide titles & tables, `#28`).

use std::collections::HashMap;

use super::zip_office::{extract_plain_xml_text, format_markdown_table, read_zip_entries, xml_attr};
use super::{collapse_blank_lines, decode_xml_entities};

pub(super) fn extract_pptx(bytes: &[u8]) -> Option<String>
{
    let entries = read_zip_entries(bytes)?;
    let mut slides: Vec<(u32, String)> = entries
        .iter()
        .filter_map(|(name, data)| {
            let num_str = name.strip_prefix("ppt/slides/slide")?.strip_suffix(".xml")?;
            let num: u32 = num_str.parse().ok()?;
            let xml = String::from_utf8_lossy(data);
            Some((num, parse_pptx_slide(&xml)))
        })
        .collect();
    slides.sort_by_key(|(n, _)| *n);
    if slides.is_empty() {
        return None;
    }
    let mut out = String::new();
    for (num, text) in slides {
        out.push_str(&format!("## Slide {num}\n\n"));
        if text.is_empty() {
            out.push_str("*(No text)*\n\n");
        } else {
            out.push_str(&text);
            out.push_str("\n\n");
        }
    }
    Some(out.trim().to_owned())
}

fn parse_pptx_slide(xml: &str) -> String
{
    let mut blocks = Vec::new();
    let mut rest = xml;
    while let Some(sp_s) = rest.find("<p:sp").filter(|&i| matches!(rest.as_bytes().get(i + 5), Some(b'>' | b' '))) {
        rest = &rest[sp_s..];
        let Some(sp_e) = rest.find("</p:sp>") else { break };
        let sp = &rest[..sp_e];
        rest = &rest[sp_e + 7..];
        let is_title = sp.contains("type=\"title\"") || sp.contains("type=\"ctrTitle\"");
        let mut p_rest = sp;
        while let Some(ps) = p_rest.find("<a:p").filter(|&i| matches!(p_rest.as_bytes().get(i + 4), Some(b'>' | b' '))) {
            p_rest = &p_rest[ps..];
            let Some(pe) = p_rest.find("</a:p>") else { break };
            let p_xml = &p_rest[..pe];
            p_rest = &p_rest[pe + 6..];
            let txt = extract_plain_xml_text(p_xml).trim().to_owned();
            if txt.is_empty() {
                continue;
            }
            if is_title {
                blocks.push(format!("### {txt}"));
            } else {
                let lvl = p_xml
                    .find("<a:pPr")
                    .and_then(|i| p_xml[i..].find('>').and_then(|g| xml_attr(&p_xml[i..i + g], "lvl")))
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(0)
                    .min(4);
                blocks.push(format!("{}- {txt}", "  ".repeat(lvl)));
            }
        }
    }

    let mut t_rest = xml;
    while let Some(ts) = t_rest.find("<a:tbl") {
        t_rest = &t_rest[ts..];
        let Some(te) = t_rest.find("</a:tbl>") else { break };
        let tbl = &t_rest[..te];
        t_rest = &t_rest[te + 8..];
        let mut rows = Vec::new();
        let mut rr = tbl;
        while let Some(rs) = rr.find("<a:tr") {
            rr = &rr[rs..];
            let Some(re) = rr.find("</a:tr>") else { break };
            let r_xml = &rr[..re];
            rr = &rr[re + 7..];
            let mut cells = Vec::new();
            let mut cr = r_xml;
            while let Some(cs) = cr.find("<a:tc") {
                cr = &cr[cs..];
                let Some(ce) = cr.find("</a:tc>") else { break };
                cells.push(extract_plain_xml_text(&cr[..ce]).split_whitespace().collect::<Vec<_>>().join(" "));
                cr = &cr[ce + 7..];
            }
            if !cells.is_empty() {
                rows.push(cells);
            }
        }
        let md = format_markdown_table(&rows, 16, 100);
        if !md.is_empty() {
            blocks.push(md);
        }
    }
    collapse_blank_lines(&blocks.join("\n\n"))
}

pub(super) fn extract_xlsx(bytes: &[u8]) -> Option<String>
{
    let entries = read_zip_entries(bytes)?;
    let shared_strings: Vec<String> = entries
        .get("xl/sharedStrings.xml")
        .map(|data| parse_xlsx_shared_strings(&String::from_utf8_lossy(data)))
        .unwrap_or_default();

    let sheet_names = parse_xlsx_sheet_names(&entries);
    let mut sheets: Vec<(u32, String, &Vec<u8>)> = entries
        .iter()
        .filter_map(|(name, data)| {
            let num_str = name.strip_prefix("xl/worksheets/sheet")?.strip_suffix(".xml")?;
            let num: u32 = num_str.parse().ok()?;
            let display = sheet_names.get(&num).cloned().unwrap_or_else(|| format!("Sheet {num}"));
            Some((num, display, data))
        })
        .collect();
    sheets.sort_by_key(|(n, _, _)| *n);
    if sheets.is_empty() {
        return None;
    }

    let mut out = String::new();
    for (_, title, data) in sheets {
        out.push_str(&format!("## {title}\n\n"));
        let xml = String::from_utf8_lossy(data);
        let rows = parse_xlsx_sheet_rows(&xml, &shared_strings);
        if rows.is_empty() {
            out.push_str("*(Empty sheet)*\n\n");
            continue;
        }
        out.push_str(&format_markdown_table(&rows, 32, 300));
        out.push('\n');
    }
    Some(out.trim().to_owned())
}

fn parse_xlsx_sheet_names(entries: &HashMap<String, Vec<u8>>) -> HashMap<u32, String>
{
    let mut out = HashMap::new();
    let Some(wb_bytes) = entries.get("xl/workbook.xml") else { return out };
    let wb = String::from_utf8_lossy(wb_bytes);
    let mut rel_targets: HashMap<String, u32> = HashMap::new();
    if let Some(rels_bytes) = entries.get("xl/_rels/workbook.xml.rels") {
        let rels = String::from_utf8_lossy(rels_bytes);
        let mut r = rels.as_ref();
        while let Some(pos) = r.find("<Relationship") {
            r = &r[pos..];
            let Some(gt) = r.find('>') else { break };
            let tag = &r[..gt];
            if let (Some(id), Some(target)) = (xml_attr(tag, "Id"), xml_attr(tag, "Target")) {
                if let Some(num) = target
                    .rsplit('/')
                    .next()
                    .and_then(|f| f.strip_prefix("sheet"))
                    .and_then(|s| s.strip_suffix(".xml"))
                    .and_then(|n| n.parse::<u32>().ok())
                {
                    rel_targets.insert(id.to_owned(), num);
                }
            }
            r = &r[gt + 1..];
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

fn parse_xlsx_shared_strings(xml: &str) -> Vec<String>
{
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<si") {
        rest = &rest[start..];
        let Some(end) = rest.find("</si>") else { break };
        out.push(extract_plain_xml_text(&rest[..end + 5]));
        rest = &rest[end + 5..];
    }
    out
}

fn xlsx_col_index(cell_ref: &str) -> Option<usize>
{
    let mut idx = 0usize;
    let mut saw_letter = false;
    for b in cell_ref.bytes() {
        if b.is_ascii_alphabetic() {
            saw_letter = true;
            idx = idx * 26 + ((b.to_ascii_uppercase() - b'A') as usize + 1);
        } else {
            break;
        }
    }
    saw_letter.then(|| idx.saturating_sub(1))
}

fn parse_xlsx_sheet_rows(xml: &str, shared: &[String]) -> Vec<Vec<String>>
{
    let mut rows = Vec::new();
    let mut rest = xml;
    while let Some(rs) = rest.find("<row") {
        rest = &rest[rs..];
        let Some(re) = rest.find("</row>") else { break };
        let row_chunk = &rest[..re];
        let mut cells: Vec<String> = Vec::new();
        let mut cr = row_chunk;
        while let Some(cs) = cr.find("<c ") {
            cr = &cr[cs..];
            let Some(gt) = cr.find('>') else { break };
            let open_tag = &cr[..gt];
            let is_self_closing = open_tag.ends_with('/');
            let (cell_xml, advance) = if is_self_closing {
                (open_tag, gt + 1)
            } else if let Some(ce) = cr.find("</c>") {
                (&cr[..ce], ce + 4)
            } else {
                break;
            };
            let cell_type = xml_attr(open_tag, "t").unwrap_or("");
            let val = if let Some(vs) = cell_xml.find("<v>") {
                let tail = &cell_xml[vs + 3..];
                tail.find("</v>").map(|ve| tail[..ve].trim()).unwrap_or("")
            } else {
                ""
            };
            let text = match cell_type {
                "s" => val.parse::<usize>().ok().and_then(|i| shared.get(i)).cloned().unwrap_or_default(),
                "inlineStr" => extract_plain_xml_text(cell_xml),
                "b" => {
                    if val == "1" {
                        "TRUE".into()
                    } else {
                        "FALSE".into()
                    }
                }
                _ if cell_xml.contains("<is>") => extract_plain_xml_text(cell_xml),
                _ => decode_xml_entities(val),
            };
            let target_col = xml_attr(open_tag, "r").and_then(xlsx_col_index).unwrap_or(cells.len()).min(31);
            if target_col >= cells.len() {
                cells.resize(target_col + 1, String::new());
            }
            cells[target_col] = text;
            cr = &cr[advance..];
        }
        if cells.iter().any(|c| !c.trim().is_empty()) {
            rows.push(cells);
        }
        rest = &rest[re + 6..];
    }
    rows
}
