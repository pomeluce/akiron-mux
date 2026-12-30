//! Pure-Rust ZIP + XML extractors for DOCX, XLSX, PPTX, and ODT documents.

use std::collections::HashMap;
use std::io::Read;

use flate2::read::DeflateDecoder;

use super::{collapse_blank_lines, decode_xml_entities};

/// Minimal pure-Rust ZIP reader supporting Stored (0) and Deflate (8) entries via `flate2`.
fn read_zip_entries(bytes: &[u8]) -> Option<HashMap<String, Vec<u8>>>
{
    if bytes.len() < 22 {
        return None;
    }
    let search_start = bytes.len().saturating_sub(65_557);
    let eocd_pos = (search_start..=bytes.len() - 22).rev().find(|&i| bytes[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])?;
    let total_entries = u16::from_le_bytes([bytes[eocd_pos + 10], bytes[eocd_pos + 11]]) as usize;
    let cd_size = u32::from_le_bytes([bytes[eocd_pos + 12], bytes[eocd_pos + 13], bytes[eocd_pos + 14], bytes[eocd_pos + 15]]) as usize;
    let cd_offset = u32::from_le_bytes([bytes[eocd_pos + 16], bytes[eocd_pos + 17], bytes[eocd_pos + 18], bytes[eocd_pos + 19]]) as usize;
    if cd_offset.saturating_add(cd_size) > bytes.len() {
        return None;
    }

    let mut map = HashMap::new();
    let mut pos = cd_offset;
    for _ in 0..total_entries.min(512) {
        if pos + 46 > bytes.len() || bytes[pos..pos + 4] != [0x50, 0x4b, 0x01, 0x02] {
            break;
        }
        let method = u16::from_le_bytes([bytes[pos + 10], bytes[pos + 11]]);
        let comp_size = u32::from_le_bytes([bytes[pos + 20], bytes[pos + 21], bytes[pos + 22], bytes[pos + 23]]) as usize;
        let name_len = u16::from_le_bytes([bytes[pos + 28], bytes[pos + 29]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[pos + 30], bytes[pos + 31]]) as usize;
        let comment_len = u16::from_le_bytes([bytes[pos + 32], bytes[pos + 33]]) as usize;
        let local_offset = u32::from_le_bytes([bytes[pos + 42], bytes[pos + 43], bytes[pos + 44], bytes[pos + 45]]) as usize;
        if pos + 46 + name_len > bytes.len() {
            break;
        }
        let name = String::from_utf8_lossy(&bytes[pos + 46..pos + 46 + name_len]).into_owned();
        pos += 46 + name_len + extra_len + comment_len;

        if !name.ends_with(".xml") && !name.ends_with(".rels") {
            continue;
        }
        if local_offset + 30 > bytes.len() || bytes[local_offset..local_offset + 4] != [0x50, 0x4b, 0x03, 0x04] {
            continue;
        }
        let l_name_len = u16::from_le_bytes([bytes[local_offset + 26], bytes[local_offset + 27]]) as usize;
        let l_extra_len = u16::from_le_bytes([bytes[local_offset + 28], bytes[local_offset + 29]]) as usize;
        let data_start = local_offset + 30 + l_name_len + l_extra_len;
        let data_end = data_start.saturating_add(comp_size);
        if data_end > bytes.len() {
            continue;
        }
        let slice = &bytes[data_start..data_end];
        let decoded = match method {
            0 => slice.to_vec(),
            8 => {
                let dec = DeflateDecoder::new(slice);
                let mut out = Vec::new();
                if dec.take(4 * 1024 * 1024).read_to_end(&mut out).is_ok() {
                    out
                } else {
                    continue;
                }
            }
            _ => continue,
        };
        map.insert(name, decoded);
    }
    Some(map)
}

fn extract_xml_paragraphs(xml: &str, para_close_tags: &[&str], line_break_tags: &[&str]) -> String
{
    let mut out = String::new();
    let mut in_tag = false;
    let mut tag_buf = String::new();
    let mut text_buf = String::new();
    for ch in xml.chars() {
        if ch == '<' {
            if !text_buf.is_empty() {
                out.push_str(&decode_xml_entities(&text_buf));
                text_buf.clear();
            }
            in_tag = true;
            tag_buf.clear();
        } else if ch == '>' && in_tag {
            in_tag = false;
            let trimmed = tag_buf.trim();
            if para_close_tags.contains(&trimmed) {
                if !out.ends_with("\n\n") && !out.is_empty() {
                    out.push_str("\n\n");
                }
            } else if line_break_tags.iter().any(|t| trimmed.starts_with(t)) {
                out.push('\n');
            } else if trimmed == "/w:tc" || trimmed == "/table:table-cell" {
                out.push_str(" | ");
            } else if trimmed == "/w:tr" || trimmed == "/table:table-row" {
                out.push('\n');
            }
        } else if in_tag {
            tag_buf.push(ch);
        } else {
            text_buf.push(ch);
        }
    }
    if !text_buf.is_empty() {
        out.push_str(&decode_xml_entities(&text_buf));
    }
    collapse_blank_lines(&out)
}

pub(super) fn extract_docx(bytes: &[u8]) -> Option<String>
{
    let entries = read_zip_entries(bytes)?;
    let xml = String::from_utf8_lossy(entries.get("word/document.xml")?);
    let body = extract_xml_paragraphs(&xml, &["/w:p"], &["w:br", "w:cr"]);
    Some(if body.is_empty() { "*(Empty DOCX document)*".into() } else { body })
}

pub(super) fn extract_odt(bytes: &[u8]) -> Option<String>
{
    let entries = read_zip_entries(bytes)?;
    let xml = String::from_utf8_lossy(entries.get("content.xml")?);
    let body = extract_xml_paragraphs(&xml, &["/text:p", "/text:h"], &["text:line-break"]);
    Some(if body.is_empty() { "*(Empty ODT document)*".into() } else { body })
}

pub(super) fn extract_pptx(bytes: &[u8]) -> Option<String>
{
    let entries = read_zip_entries(bytes)?;
    let mut slides: Vec<(u32, String)> = entries
        .iter()
        .filter_map(|(name, data)| {
            let num_str = name.strip_prefix("ppt/slides/slide")?.strip_suffix(".xml")?;
            let num: u32 = num_str.parse().ok()?;
            let xml = String::from_utf8_lossy(data);
            let text = extract_xml_paragraphs(&xml, &["/a:p"], &["a:br"]);
            Some((num, text))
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

pub(super) fn extract_xlsx(bytes: &[u8]) -> Option<String>
{
    let entries = read_zip_entries(bytes)?;
    let shared_strings: Vec<String> = entries
        .get("xl/sharedStrings.xml")
        .map(|data| parse_xlsx_shared_strings(&String::from_utf8_lossy(data)))
        .unwrap_or_default();

    let mut sheets: Vec<(u32, &Vec<u8>)> = entries
        .iter()
        .filter_map(|(name, data)| {
            let num_str = name.strip_prefix("xl/worksheets/sheet")?.strip_suffix(".xml")?;
            Some((num_str.parse().ok()?, data))
        })
        .collect();
    sheets.sort_by_key(|(n, _)| *n);
    if sheets.is_empty() {
        return None;
    }

    let mut out = String::new();
    for (num, data) in sheets {
        out.push_str(&format!("## Sheet {num}\n\n"));
        let xml = String::from_utf8_lossy(data);
        let rows = parse_xlsx_sheet_rows(&xml, &shared_strings);
        if rows.is_empty() {
            out.push_str("*(Empty sheet)*\n\n");
            continue;
        }
        let col_count = rows.iter().map(Vec::len).max().unwrap_or(1).clamp(1, 24);
        for (ri, row) in rows.iter().take(200).enumerate() {
            out.push('|');
            for ci in 0..col_count {
                let cell = row.get(ci).map(|s| s.replace('|', "\\|").replace('\n', " ")).unwrap_or_default();
                out.push_str(&format!(" {cell} |"));
            }
            out.push('\n');
            if ri == 0 {
                out.push('|');
                for _ in 0..col_count {
                    out.push_str(" --- |");
                }
                out.push('\n');
            }
        }
        out.push('\n');
    }
    Some(out.trim().to_owned())
}

fn parse_xlsx_shared_strings(xml: &str) -> Vec<String>
{
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<si") {
        rest = &rest[start..];
        let Some(end) = rest.find("</si>") else { break };
        out.push(extract_xml_paragraphs(&rest[..end + 5], &[], &[]));
        rest = &rest[end + 5..];
    }
    out
}

fn parse_xlsx_sheet_rows(xml: &str, shared: &[String]) -> Vec<Vec<String>>
{
    let mut rows = Vec::new();
    let mut rest = xml;
    while let Some(rs) = rest.find("<row") {
        rest = &rest[rs..];
        let Some(re) = rest.find("</row>") else { break };
        let row_chunk = &rest[..re];
        let mut cells = Vec::new();
        let mut cr = row_chunk;
        while let Some(cs) = cr.find("<c ") {
            cr = &cr[cs..];
            let Some(ce) = cr.find("</c>") else { break };
            let cell_xml = &cr[..ce];
            let is_shared = cell_xml.contains("t=\"s\"") || cell_xml.contains("t='s'");
            let val = if let Some(vs) = cell_xml.find("<v>") {
                let tail = &cell_xml[vs + 3..];
                tail.find("</v>").map(|ve| tail[..ve].trim()).unwrap_or("")
            } else {
                ""
            };
            let text = if is_shared {
                val.parse::<usize>().ok().and_then(|i| shared.get(i)).cloned().unwrap_or_default()
            } else if cell_xml.contains("<is>") {
                extract_xml_paragraphs(cell_xml, &[], &[])
            } else {
                decode_xml_entities(val)
            };
            cells.push(text);
            cr = &cr[ce + 4..];
        }
        if !cells.is_empty() {
            rows.push(cells);
        }
        rest = &rest[re + 6..];
    }
    rows
}
