//! DOCX styles, numbering, relationships, header/footer, and XML attribute helpers (`#43`).

use std::collections::HashMap;

use akmux_protocol::WorkspaceTextAlign;

use super::zip_office::{extract_plain_xml_text, has_docx_toggle, parse_hex_rgb, xml_attr};

#[derive(Default, Clone)]
pub(super) struct StyleDefaults
{
    pub heading_level: Option<u8>,
    pub align: Option<WorkspaceTextAlign>,
    pub bold: bool,
    pub italic: bool,
    pub font_size_x10: u16,
    pub color_rgb: Option<u32>,
}

pub(super) fn extract_header_footer(entries: &HashMap<String, Vec<u8>>, prefix: &str) -> Option<String>
{
    let mut keys: Vec<&String> = entries.keys().filter(|k| k.starts_with(prefix) && k.ends_with(".xml")).collect();
    keys.sort();
    for k in keys {
        let xml = String::from_utf8_lossy(&entries[k]);
        let txt = extract_plain_xml_text(&xml).split_whitespace().collect::<Vec<_>>().join(" ");
        if !txt.is_empty() {
            return Some(txt.chars().take(120).collect());
        }
    }
    None
}

pub(super) fn parse_numbering_xml(bytes: Option<&Vec<u8>>) -> HashMap<String, bool>
{
    let mut abstract_ordered: HashMap<String, bool> = HashMap::new();
    let mut out = HashMap::new();
    let Some(bytes) = bytes else { return out };
    let xml = String::from_utf8_lossy(bytes);
    let mut rest = xml.as_ref();
    while let Some(pos) = rest.find("<w:abstractNum ") {
        rest = &rest[pos..];
        let Some(end) = rest.find("</w:abstractNum>") else { break };
        let chunk = &rest[..end];
        if let Some(gt) = chunk.find('>') {
            if let Some(aid) = xml_attr(&chunk[..gt], "w:abstractNumId") {
                let ordered = chunk.contains("w:val=\"decimal\"") || chunk.contains("w:val=\"lowerRoman\"") || chunk.contains("w:val=\"upperLetter\"");
                abstract_ordered.insert(aid.to_owned(), ordered);
            }
        }
        rest = &rest[end + 16..];
    }
    let mut rest = xml.as_ref();
    while let Some(pos) = rest.find("<w:num ") {
        rest = &rest[pos..];
        let Some(end) = rest.find("</w:num>") else { break };
        let chunk = &rest[..end];
        if let Some(gt) = chunk.find('>') {
            if let Some(nid) = xml_attr(&chunk[..gt], "w:numId") {
                let ordered = chunk
                    .find("<w:abstractNumId")
                    .and_then(|i| chunk[i..].find('>').and_then(|g| xml_attr(&chunk[i..i + g], "w:val")))
                    .and_then(|aid| abstract_ordered.get(aid).copied())
                    .unwrap_or(false);
                out.insert(nid.to_owned(), ordered);
            }
        }
        rest = &rest[end + 8..];
    }
    out
}

pub(super) fn parse_styles_xml(bytes: Option<&Vec<u8>>) -> HashMap<String, StyleDefaults>
{
    let mut out = HashMap::new();
    let Some(bytes) = bytes else { return out };
    let xml = String::from_utf8_lossy(bytes);
    let mut rest = xml.as_ref();
    while let Some(pos) = rest.find("<w:style ") {
        rest = &rest[pos..];
        let Some(end) = rest.find("</w:style>") else { break };
        let chunk = &rest[..end];
        rest = &rest[end + 10..];
        let Some(gt) = chunk.find('>') else { continue };
        let Some(id) = xml_attr(&chunk[..gt], "w:styleId") else { continue };
        let mut st = StyleDefaults::default();
        let low = id.to_ascii_lowercase();
        let name_val = chunk
            .find("<w:name")
            .and_then(|i| chunk[i..].find('>').and_then(|g| xml_attr(&chunk[i..i + g], "w:val")))
            .unwrap_or("")
            .to_ascii_lowercase();
        st.heading_level = infer_heading_level(&low).or_else(|| infer_heading_level(&name_val));
        if let Some(jc) = find_tag_attr(chunk, "<w:jc", "w:val") {
            st.align = Some(parse_jc(jc));
        }
        if let Some(rpr) = slice_between(chunk, "<w:rPr", "</w:rPr>") {
            st.bold = has_docx_toggle(rpr, "w:b");
            st.italic = has_docx_toggle(rpr, "w:i");
            if let Some(sz) = find_tag_attr(rpr, "<w:sz", "w:val").and_then(|v| v.parse::<u16>().ok()) {
                st.font_size_x10 = sz.saturating_mul(5);
            }
            if let Some(col) = find_tag_attr(rpr, "<w:color", "w:val").and_then(parse_hex_rgb) {
                st.color_rgb = Some(col);
            }
        }
        out.insert(id.to_owned(), st);
    }
    out
}

pub(super) fn infer_heading_level(low: &str) -> Option<u8>
{
    if low == "title" || low == "heading1" || low == "heading 1" || low == "1" {
        Some(1)
    } else if low == "subtitle" || low == "heading2" || low == "heading 2" || low == "2" {
        Some(2)
    } else if low == "heading3" || low == "heading 3" || low == "3" {
        Some(3)
    } else if low.starts_with("heading") || low == "4" {
        Some(4)
    } else {
        None
    }
}

pub(super) fn parse_jc(val: &str) -> WorkspaceTextAlign
{
    match val.to_ascii_lowercase().as_str() {
        "center" => WorkspaceTextAlign::Center,
        "right" | "end" => WorkspaceTextAlign::Right,
        "both" | "distribute" => WorkspaceTextAlign::Justify,
        _ => WorkspaceTextAlign::Left,
    }
}

pub(super) fn named_highlight_rgb(name: &str) -> Option<u32>
{
    match name.to_ascii_lowercase().as_str() {
        "yellow" => Some(0xFEF08A),
        "green" => Some(0xBBF7D0),
        "cyan" => Some(0xA5F3FC),
        "magenta" => Some(0xF5D0FE),
        "blue" => Some(0xBFDBFE),
        "red" => Some(0xFECACA),
        "lightgray" => Some(0xE5E7EB),
        _ => None,
    }
}

pub(super) fn slice_between<'a>(haystack: &'a str, start_pat: &str, end_pat: &str) -> Option<&'a str>
{
    let s = haystack.find(start_pat)?;
    let e = haystack[s..].find(end_pat)?;
    Some(&haystack[s..s + e])
}

pub(super) fn find_tag_attr<'a>(xml: &'a str, tag_prefix: &str, attr: &str) -> Option<&'a str>
{
    let mut rest = xml;
    while let Some(pos) = rest.find(tag_prefix) {
        let after = rest.as_bytes().get(pos + tag_prefix.len()).copied();
        if matches!(after, Some(b' ' | b'>' | b'/')) {
            let slice = &rest[pos..];
            let gt = slice.find('>')?;
            return xml_attr(&slice[..gt], attr);
        }
        rest = &rest[pos + tag_prefix.len()..];
    }
    None
}
