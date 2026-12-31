//! Pure-Rust ZIP + XML extractors for DOCX, XLSX, PPTX, and ODT documents (`#3`, `#13`, `#28`).

use std::collections::HashMap;
use std::io::Read;

use flate2::read::DeflateDecoder;

use super::{collapse_blank_lines, decode_xml_entities};

/// Minimal pure-Rust ZIP reader supporting Stored (0) and Deflate (8) entries via `flate2`.
pub(super) fn read_zip_entries(bytes: &[u8]) -> Option<HashMap<String, Vec<u8>>>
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

pub(super) fn xml_attr<'a>(tag: &'a str, name: &str) -> Option<&'a str>
{
    for quote in ['"', '\''] {
        let pat = format!("{name}={quote}");
        if let Some(pos) = tag.find(&pat) {
            let tail = &tag[pos + pat.len()..];
            if let Some(end) = tail.find(quote) {
                return Some(&tail[..end]);
            }
        }
    }
    None
}

fn find_closing_tag(xml: &str, open_prefix: &str, close_tag: &str) -> Option<usize>
{
    let mut depth = 0usize;
    let mut pos = 0usize;
    while pos < xml.len() {
        let next_open = xml[pos..].find(open_prefix).map(|i| pos + i);
        let next_close = xml[pos..].find(close_tag).map(|i| pos + i);
        match (next_open, next_close) {
            (Some(o), Some(c)) if o < c => {
                // Ignore self-closing tags like `<w:p/>`
                let tag_end = xml[o..].find('>').map(|e| o + e).unwrap_or(xml.len());
                let is_self_closing = tag_end > o && xml.as_bytes().get(tag_end.saturating_sub(1)) == Some(&b'/');
                if !is_self_closing {
                    depth += 1;
                }
                pos = (tag_end + 1).min(xml.len());
            }
            (_, Some(c)) => {
                if depth <= 1 {
                    return Some(c);
                }
                depth -= 1;
                pos = c + close_tag.len();
            }
            _ => return None,
        }
    }
    None
}

pub(super) fn format_markdown_table(rows: &[Vec<String>], max_cols: usize, max_rows: usize) -> String
{
    if rows.is_empty() {
        return String::new();
    }
    let col_count = rows.iter().map(Vec::len).max().unwrap_or(1).clamp(1, max_cols);
    let mut out = String::new();
    for (ri, row) in rows.iter().take(max_rows).enumerate() {
        out.push('|');
        for ci in 0..col_count {
            let cell = row.get(ci).map(|s| s.replace('|', "\\|").replace(['\r', '\n'], " ").trim().to_owned()).unwrap_or_default();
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
    out
}

pub(super) fn extract_plain_xml_text(xml: &str) -> String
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
            let t = tag_buf.trim();
            if t.starts_with("w:br") || t.starts_with("w:cr") || t.starts_with("a:br") || t.starts_with("text:line-break") {
                out.push('\n');
            } else if t.starts_with("w:tab") || t.starts_with("a:tab") {
                out.push('\t');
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
    out
}

/// Extracts DOCX with preserved headings (`#`–`####`), nested lists, inline bold/italic/code, and Markdown tables (`#28`).
pub(super) fn extract_docx(bytes: &[u8]) -> Option<String>
{
    let entries = read_zip_entries(bytes)?;
    let xml = String::from_utf8_lossy(entries.get("word/document.xml")?);
    let body_slice = xml
        .find("<w:body")
        .and_then(|s| xml[s..].find('>').map(|g| &xml[s + g + 1..]))
        .and_then(|rest| rest.rfind("</w:body>").map(|e| &rest[..e]))
        .unwrap_or(&xml);

    let mut blocks = Vec::new();
    let mut rest = body_slice;
    while !rest.is_empty() {
        let next_p = rest.find("<w:p").filter(|&i| matches!(rest.as_bytes().get(i + 4), Some(b'>' | b' ' | b'/')));
        let next_tbl = rest.find("<w:tbl").filter(|&i| matches!(rest.as_bytes().get(i + 6), Some(b'>' | b' ')));
        match (next_p, next_tbl) {
            (Some(p_pos), Some(t_pos)) if t_pos < p_pos => {
                rest = &rest[t_pos..];
                let Some(end) = find_closing_tag(rest, "<w:tbl", "</w:tbl>") else { break };
                let tbl_md = parse_docx_table(&rest[..end + 8]);
                if !tbl_md.is_empty() {
                    blocks.push(tbl_md);
                }
                rest = &rest[end + 8..];
            }
            (None, Some(t_pos)) => {
                rest = &rest[t_pos..];
                let Some(end) = find_closing_tag(rest, "<w:tbl", "</w:tbl>") else { break };
                let tbl_md = parse_docx_table(&rest[..end + 8]);
                if !tbl_md.is_empty() {
                    blocks.push(tbl_md);
                }
                rest = &rest[end + 8..];
            }
            (Some(p_pos), _) => {
                rest = &rest[p_pos..];
                let Some(gt) = rest.find('>') else { break };
                if rest.as_bytes().get(gt.saturating_sub(1)) == Some(&b'/') {
                    rest = &rest[gt + 1..];
                    continue;
                }
                let Some(end) = rest.find("</w:p>") else { break };
                let p_md = parse_docx_paragraph(&rest[..end + 6]);
                if !p_md.is_empty() {
                    blocks.push(p_md);
                }
                rest = &rest[end + 6..];
            }
            (None, None) => break,
        }
    }
    let joined = collapse_blank_lines(&blocks.join("\n\n"));
    Some(if joined.is_empty() { "*(Empty DOCX document)*".into() } else { joined })
}

fn parse_docx_paragraph(p_xml: &str) -> String
{
    let mut heading_level: Option<usize> = None;
    let mut list_level: Option<usize> = None;
    if let Some(ppr_s) = p_xml.find("<w:pPr") {
        if let Some(ppr_e) = p_xml[ppr_s..].find("</w:pPr>") {
            let ppr = &p_xml[ppr_s..ppr_s + ppr_e];
            if let Some(st_pos) = ppr.find("<w:pStyle") {
                if let Some(gt) = ppr[st_pos..].find('>') {
                    if let Some(val) = xml_attr(&ppr[st_pos..st_pos + gt], "w:val") {
                        let low = val.to_ascii_lowercase();
                        heading_level = if low == "title" || low == "heading1" || low == "1" {
                            Some(1)
                        } else if low == "subtitle" || low == "heading2" || low == "2" {
                            Some(2)
                        } else if low == "heading3" || low == "3" {
                            Some(3)
                        } else if low.starts_with("heading") || low == "4" {
                            Some(4)
                        } else {
                            None
                        };
                    }
                }
            }
            if ppr.contains("<w:numPr") {
                let ilvl = ppr
                    .find("<w:ilvl")
                    .and_then(|i| ppr[i..].find('>').and_then(|g| xml_attr(&ppr[i..i + g], "w:val")))
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(0);
                list_level = Some(ilvl.min(4));
            }
        }
    }

    let mut content = String::new();
    let mut r_rest = p_xml;
    while let Some(rs) = r_rest.find("<w:r") {
        let next_ch = r_rest.as_bytes().get(rs + 4).copied();
        if !matches!(next_ch, Some(b'>' | b' ')) {
            r_rest = &r_rest[rs + 4..];
            continue;
        }
        r_rest = &r_rest[rs..];
        let Some(re) = r_rest.find("</w:r>") else { break };
        let run = &r_rest[..re + 6];
        r_rest = &r_rest[re + 6..];

        let mut bold = false;
        let mut italic = false;
        let mut mono = false;
        if let Some(rpr_s) = run.find("<w:rPr") {
            if let Some(rpr_e) = run[rpr_s..].find("</w:rPr>") {
                let rpr = &run[rpr_s..rpr_s + rpr_e];
                bold = has_docx_toggle(rpr, "w:b");
                italic = has_docx_toggle(rpr, "w:i");
                let rpr_low = rpr.to_ascii_lowercase();
                mono = rpr_low.contains("consolas") || rpr_low.contains("courier") || rpr_low.contains("menlo") || rpr_low.contains("mono");
            }
        }
        let txt = extract_plain_xml_text(run);
        if txt.is_empty() {
            continue;
        }
        if heading_level.is_some() || txt.trim().is_empty() {
            content.push_str(&txt);
        } else if mono && !txt.contains('`') {
            content.push('`');
            content.push_str(txt.trim());
            content.push('`');
        } else if bold && italic {
            content.push_str(&format!("***{}***", txt.trim()));
        } else if bold {
            content.push_str(&format!("**{}**", txt.trim()));
        } else if italic {
            content.push_str(&format!("*{}*", txt.trim()));
        } else {
            content.push_str(&txt);
        }
    }

    let trimmed = content.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some(lvl) = heading_level {
        format!("{} {trimmed}", "#".repeat(lvl))
    } else if let Some(indent) = list_level {
        format!("{}- {trimmed}", "  ".repeat(indent))
    } else {
        trimmed.to_owned()
    }
}

fn has_docx_toggle(rpr: &str, tag: &str) -> bool
{
    let needle = format!("<{tag}");
    let Some(pos) = rpr.find(&needle) else { return false };
    let after = rpr.as_bytes().get(pos + needle.len()).copied();
    if !matches!(after, Some(b'/' | b'>' | b' ')) {
        return false;
    }
    let slice = &rpr[pos..];
    let end = slice.find('>').unwrap_or(slice.len());
    let elem = &slice[..end];
    !elem.contains("val=\"0\"") && !elem.contains("val=\"false\"") && !elem.contains("val='0'")
}

fn parse_docx_table(tbl_xml: &str) -> String
{
    let mut rows = Vec::new();
    let mut rest = tbl_xml;
    while let Some(rs) = rest.find("<w:tr") {
        if !matches!(rest.as_bytes().get(rs + 5), Some(b'>' | b' ')) {
            rest = &rest[rs + 5..];
            continue;
        }
        rest = &rest[rs..];
        let Some(re) = rest.find("</w:tr>") else { break };
        let row_xml = &rest[..re];
        rest = &rest[re + 7..];

        let mut cells = Vec::new();
        let mut cr = row_xml;
        while let Some(cs) = cr.find("<w:tc") {
            if !matches!(cr.as_bytes().get(cs + 5), Some(b'>' | b' ')) {
                cr = &cr[cs + 5..];
                continue;
            }
            cr = &cr[cs..];
            let Some(ce) = cr.find("</w:tc>") else { break };
            let cell_txt = extract_plain_xml_text(&cr[..ce]).split_whitespace().collect::<Vec<_>>().join(" ");
            cells.push(cell_txt);
            cr = &cr[ce + 7..];
        }
        if !cells.is_empty() {
            rows.push(cells);
        }
    }
    format_markdown_table(&rows, 20, 200)
}

pub(super) fn extract_odt(bytes: &[u8]) -> Option<String>
{
    let entries = read_zip_entries(bytes)?;
    let xml = String::from_utf8_lossy(entries.get("content.xml")?);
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
            let t = tag_buf.trim();
            if t.starts_with("text:h") {
                let lvl = xml_attr(t, "text:outline-level").and_then(|v| v.parse::<usize>().ok()).unwrap_or(2).clamp(1, 4);
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push_str("\n\n");
                }
                out.push_str(&format!("{} ", "#".repeat(lvl)));
            } else if t == "/text:p" || t == "/text:h" {
                if !out.ends_with("\n\n") && !out.is_empty() {
                    out.push_str("\n\n");
                }
            } else if t.starts_with("text:line-break") {
                out.push('\n');
            }
        } else if in_tag {
            tag_buf.push(ch);
        } else {
            text_buf.push(ch);
        }
    }
    let body = collapse_blank_lines(&out);
    Some(if body.is_empty() { "*(Empty ODT document)*".into() } else { body })
}
