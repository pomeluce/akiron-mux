//! Pure-Rust bounded ZIP reader and shared XML parsing primitives for Office/ODT documents (`#43`).

use std::collections::HashMap;
use std::io::Read;

use flate2::read::DeflateDecoder;

use super::decode_xml_entities;

const MAX_TOTAL_XML_BYTES: usize = 16 * 1024 * 1024;
const MAX_TOTAL_MEDIA_BYTES: usize = 4 * 1024 * 1024;
const MAX_SINGLE_XML_BYTES: usize = 4 * 1024 * 1024;
const MAX_SINGLE_MEDIA_BYTES: usize = 2 * 1024 * 1024;

/// Minimal pure-Rust ZIP reader supporting Stored (0) and Deflate (8) entries via `flate2`.
/// Reads XML/rels entries plus optional embedded media assets (`word/media/*`, `ppt/media/*`, `Pictures/*`),
/// enforcing cumulative decompression budgets to prevent ZIP-bomb memory exhaustion (`D2`).
pub(super) fn read_zip_entries_filtered(bytes: &[u8], include_media: bool) -> Option<HashMap<String, Vec<u8>>>
{
    if bytes.len() < 22 {
        return None;
    }
    let search_start = bytes.len().saturating_sub(65_557);
    let eocd_pos = (search_start..=bytes.len() - 22).rev().find(|&i| {
        if bytes[i..i + 4] != [0x50, 0x4b, 0x05, 0x06] {
            return false;
        }
        let comment_len = u16::from_le_bytes([bytes[i + 20], bytes[i + 21]]) as usize;
        i + 22 + comment_len == bytes.len()
    })?;
    let total_entries = u16::from_le_bytes([bytes[eocd_pos + 10], bytes[eocd_pos + 11]]) as usize;
    let cd_size = u32::from_le_bytes([bytes[eocd_pos + 12], bytes[eocd_pos + 13], bytes[eocd_pos + 14], bytes[eocd_pos + 15]]) as usize;
    let cd_offset = u32::from_le_bytes([bytes[eocd_pos + 16], bytes[eocd_pos + 17], bytes[eocd_pos + 18], bytes[eocd_pos + 19]]) as usize;
    if cd_offset.saturating_add(cd_size) > bytes.len() {
        return None;
    }

    let mut map = HashMap::new();
    let mut xml_bytes_total = 0usize;
    let mut media_bytes_total = 0usize;
    let mut pos = cd_offset;
    for _ in 0..total_entries.min(1024) {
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

        let is_xml = name.ends_with(".xml") || name.ends_with(".rels");
        let is_media = include_media && is_embedded_image_entry(&name);
        if !is_xml && !is_media {
            continue;
        }
        let remaining_budget = if is_media {
            MAX_TOTAL_MEDIA_BYTES.saturating_sub(media_bytes_total).min(MAX_SINGLE_MEDIA_BYTES)
        } else {
            MAX_TOTAL_XML_BYTES.saturating_sub(xml_bytes_total).min(MAX_SINGLE_XML_BYTES)
        };
        if remaining_budget == 0 {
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
            0 => {
                if is_media && slice.len() > remaining_budget {
                    continue;
                }
                slice[..slice.len().min(remaining_budget)].to_vec()
            }
            8 => {
                let dec = DeflateDecoder::new(slice);
                let mut out = Vec::new();
                let limit = remaining_budget.saturating_add(1) as u64;
                if dec.take(limit).read_to_end(&mut out).is_ok() {
                    if out.len() > remaining_budget {
                        if is_media {
                            continue;
                        }
                        out.truncate(remaining_budget);
                    }
                    out
                } else {
                    continue;
                }
            }
            _ => continue,
        };
        if is_media {
            media_bytes_total = media_bytes_total.saturating_add(decoded.len());
        } else {
            xml_bytes_total = xml_bytes_total.saturating_add(decoded.len());
        }
        map.insert(name, decoded);
    }
    Some(map)
}

pub(super) fn read_zip_entries(bytes: &[u8]) -> Option<HashMap<String, Vec<u8>>>
{
    read_zip_entries_filtered(bytes, false)
}

fn is_embedded_image_entry(name: &str) -> bool
{
    let low = name.to_ascii_lowercase();
    (low.starts_with("word/media/") || low.starts_with("ppt/media/") || low.starts_with("xl/media/") || low.starts_with("pictures/"))
        && (low.ends_with(".png") || low.ends_with(".jpg") || low.ends_with(".jpeg") || low.ends_with(".webp") || low.ends_with(".gif"))
}

pub(super) fn media_mime_for_path(path: &str) -> &'static str
{
    let low = path.to_ascii_lowercase();
    if low.ends_with(".jpg") || low.ends_with(".jpeg") {
        "image/jpeg"
    } else if low.ends_with(".webp") {
        "image/webp"
    } else if low.ends_with(".gif") {
        "image/gif"
    } else {
        "image/png"
    }
}

pub(super) fn parse_hex_rgb(raw: &str) -> Option<u32>
{
    let clean = raw.trim().trim_start_matches('#');
    if !clean.is_ascii() || clean.eq_ignore_ascii_case("auto") || clean.eq_ignore_ascii_case("none") {
        return None;
    }
    if clean.len() == 8 {
        u32::from_str_radix(&clean[2..], 16).ok()
    } else if clean.len() == 6 {
        u32::from_str_radix(clean, 16).ok()
    } else {
        None
    }
}

/// Extracts an XML attribute value while requiring a whitespace/start boundary before `name`
/// so e.g. `kumimoji="1"` never matches `i` and `cx="100"` never matches `x` (`L1`).
pub(super) fn xml_attr<'a>(tag: &'a str, name: &str) -> Option<&'a str>
{
    for quote in ['"', '\''] {
        let pat = format!("{name}={quote}");
        let mut scan = 0usize;
        while let Some(rel) = tag[scan..].find(&pat) {
            let pos = scan + rel;
            let boundary_ok = pos == 0 || tag.as_bytes()[pos - 1].is_ascii_whitespace();
            if boundary_ok {
                let tail = &tag[pos + pat.len()..];
                if let Some(end) = tail.find(quote) {
                    return Some(&tail[..end]);
                }
                break;
            }
            scan = pos + 1;
        }
    }
    None
}

/// Parses an OOXML `.rels` file into a map of `Id -> Target`.
pub(super) fn parse_rels_xml(bytes: Option<&Vec<u8>>) -> HashMap<String, String>
{
    let mut out = HashMap::new();
    let Some(bytes) = bytes else { return out };
    let xml = String::from_utf8_lossy(bytes);
    let mut rest = xml.as_ref();
    while let Some(pos) = find_exact_open_tag(rest, 0, "<Relationship") {
        rest = &rest[pos..];
        let Some(gt) = rest.find('>') else { break };
        let tag = &rest[..gt];
        if let (Some(id), Some(target)) = (xml_attr(tag, "Id"), xml_attr(tag, "Target")) {
            out.insert(id.to_owned(), target.to_owned());
        }
        rest = &rest[gt + 1..];
    }
    out
}

/// Reads an explicit OOXML toggle element (`<w:b/>`, `<w:b w:val="0"/>`, `<b val="false"/>`),
/// skipping prefix collisions like `<w:bCs/>` or `<w:iCs/>` (`L1`).
pub(super) fn docx_toggle_state(rpr: &str, tag: &str) -> Option<bool>
{
    let needle = format!("<{tag}");
    let pos = find_exact_open_tag(rpr, 0, &needle)?;
    let slice = &rpr[pos..];
    let end = slice.find('>').unwrap_or(slice.len());
    let elem = &slice[..end];
    let val = xml_attr(elem, "w:val").or_else(|| xml_attr(elem, "val"));
    match val {
        Some(v) if v == "0" || v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("none") => Some(false),
        _ => Some(true),
    }
}

pub(super) fn has_docx_toggle(rpr: &str, tag: &str) -> bool
{
    docx_toggle_state(rpr, tag).unwrap_or(false)
}

pub(super) fn find_closing_tag(xml: &str, open_prefix: &str, close_tag: &str) -> Option<usize>
{
    let mut depth = 0usize;
    let mut pos = 0usize;
    while pos < xml.len() {
        let next_open = find_exact_open_tag(xml, pos, open_prefix);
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

pub(super) fn find_exact_open_tag(xml: &str, from: usize, open_prefix: &str) -> Option<usize>
{
    let mut scan = from;
    while let Some(rel) = xml[scan..].find(open_prefix) {
        let idx = scan + rel;
        let next_b = xml.as_bytes().get(idx + open_prefix.len()).copied();
        if matches!(next_b, Some(b'>' | b' ' | b'/' | b'\t' | b'\r' | b'\n')) {
            return Some(idx);
        }
        scan = idx + open_prefix.len();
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
