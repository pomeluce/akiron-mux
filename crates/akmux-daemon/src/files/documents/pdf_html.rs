//! Lightweight pure-Rust HTML and PDF text preview extractors.

use std::io::Read;

use flate2::read::ZlibDecoder;

use super::{collapse_blank_lines, decode_xml_entities};

pub(super) fn extract_html(bytes: &[u8]) -> String
{
    let raw = String::from_utf8_lossy(bytes);
    let mut stripped = String::with_capacity(raw.len());
    let mut rest = raw.as_ref();
    while let Some(lt) = rest.find('<') {
        stripped.push_str(&decode_xml_entities(&rest[..lt]));
        rest = &rest[lt + 1..];
        let Some(gt) = rest.find('>') else { break };
        let tag = rest[..gt].trim().to_ascii_lowercase();
        let tag_name = tag.split_whitespace().next().unwrap_or("");
        if tag_name == "script" || tag_name == "style" {
            let close = format!("</{tag_name}>");
            if let Some(end) = rest.to_ascii_lowercase().find(&close) {
                rest = &rest[end + close.len()..];
                continue;
            }
        }
        if matches!(tag_name, "p" | "/p" | "div" | "/div" | "br" | "br/" | "li" | "h1" | "h2" | "h3" | "h4" | "/tr") {
            stripped.push('\n');
        }
        if tag_name == "h1" {
            stripped.push_str("# ");
        } else if tag_name == "h2" {
            stripped.push_str("## ");
        } else if tag_name == "h3" {
            stripped.push_str("### ");
        } else if tag_name == "li" {
            stripped.push_str("- ");
        }
        rest = &rest[gt + 1..];
    }
    stripped.push_str(&decode_xml_entities(rest));
    let cleaned = collapse_blank_lines(&stripped);
    if cleaned.is_empty() {
        "*(Empty HTML document)*".into()
    } else {
        cleaned
    }
}

/// Scans uncompressed and FlateDecode PDF content streams for literal strings in `Tj`/`TJ` operators.
pub(super) fn extract_pdf(bytes: &[u8]) -> String
{
    let mut segments = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = find_subslice(&bytes[pos..], b"stream") {
        let start_kw = pos + rel + 6;
        let stream_start = if bytes.get(start_kw..start_kw + 2) == Some(b"\r\n") {
            start_kw + 2
        } else if bytes.get(start_kw) == Some(&b'\n') {
            start_kw + 1
        } else {
            pos = start_kw;
            continue;
        };
        let Some(end_rel) = find_subslice(&bytes[stream_start..], b"endstream") else { break };
        let raw_stream = &bytes[stream_start..stream_start + end_rel];
        pos = stream_start + end_rel + 9;

        let mut decoded = Vec::new();
        let data: &[u8] = if ZlibDecoder::new(raw_stream).take(2 * 1024 * 1024).read_to_end(&mut decoded).is_ok() && !decoded.is_empty() {
            &decoded
        } else {
            raw_stream
        };
        extract_pdf_text_operators(data, &mut segments);
        if segments.len() >= 4000 {
            break;
        }
    }
    if segments.is_empty() {
        return format!(
            "PDF Document ({} bytes)\n\n*(No extractable plain text stream found — may be scanned/image-based or use CID font encoding. Use \"Open with System App\" to view rendered pages.)*",
            bytes.len()
        );
    }
    collapse_blank_lines(&segments.join("\n"))
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize>
{
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn extract_pdf_text_operators(stream: &[u8], out: &mut Vec<String>)
{
    let text = String::from_utf8_lossy(stream);
    if !text.contains("BT") && !text.contains("Tj") && !text.contains("TJ") {
        return;
    }
    let bytes = text.as_bytes();
    let mut i = 0usize;
    let mut cur_line = String::new();
    while i < bytes.len() {
        if bytes[i] == b'(' {
            i += 1;
            let mut depth = 1usize;
            let mut lit = String::new();
            while i < bytes.len() && depth > 0 {
                match bytes[i] {
                    b'\\' if i + 1 < bytes.len() => {
                        i += 1;
                        match bytes[i] {
                            b'n' => lit.push('\n'),
                            b'r' => lit.push('\r'),
                            b't' => lit.push('\t'),
                            other => lit.push(other as char),
                        }
                    }
                    b'(' => {
                        depth += 1;
                        lit.push('(');
                    }
                    b')' => {
                        depth -= 1;
                        if depth > 0 {
                            lit.push(')');
                        }
                    }
                    b => {
                        if b.is_ascii_graphic() || b == b' ' {
                            lit.push(b as char);
                        }
                    }
                }
                i += 1;
            }
            if !lit.trim().is_empty() {
                cur_line.push_str(&lit);
            }
        } else if bytes[i..].starts_with(b"T*") || bytes[i..].starts_with(b"ET") {
            if !cur_line.trim().is_empty() {
                out.push(cur_line.trim().to_owned());
                cur_line.clear();
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    if !cur_line.trim().is_empty() {
        out.push(cur_line.trim().to_owned());
    }
}
