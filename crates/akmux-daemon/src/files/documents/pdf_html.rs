//! Pure-Rust structured HTML and Unicode/ToUnicode-CMap PDF text preview extractors (`#3`, `#13`, `#28`).

use std::collections::HashMap;
use std::io::Read;

use flate2::read::ZlibDecoder;

use super::zip_office::format_markdown_table;
use super::{collapse_blank_lines, decode_xml_entities};

/// Converts HTML into structured Markdown (headings, lists, tables, inline emphasis, code, links).
pub(super) fn extract_html(bytes: &[u8]) -> String
{
    let raw = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw.as_ref();
    let mut in_pre = false;
    let mut in_table = false;
    let mut table_rows: Vec<Vec<String>> = Vec::new();
    let mut cur_row: Vec<String> = Vec::new();
    let mut cur_cell = String::new();
    let mut in_cell = false;

    while let Some(lt) = rest.find('<') {
        let text_chunk = decode_xml_entities(&rest[..lt]);
        if in_cell {
            cur_cell.push_str(&text_chunk);
        } else {
            out.push_str(&text_chunk);
        }
        rest = &rest[lt + 1..];
        let Some(gt) = rest.find('>') else { break };
        let tag_raw = rest[..gt].trim();
        let lower = tag_raw.to_ascii_lowercase();
        let tag_name = lower.split_whitespace().next().unwrap_or("").trim_end_matches('/');
        rest = &rest[gt + 1..];

        if matches!(tag_name, "script" | "style" | "noscript" | "svg" | "head") {
            let close = format!("</{tag_name}>");
            if let Some(end) = rest.to_ascii_lowercase().find(&close) {
                rest = &rest[end + close.len()..];
            }
            continue;
        }
        match tag_name {
            "table" => {
                in_table = true;
                table_rows.clear();
            }
            "/table" => {
                if in_cell {
                    cur_row.push(std::mem::take(&mut cur_cell));
                    in_cell = false;
                }
                if !cur_row.is_empty() {
                    table_rows.push(std::mem::take(&mut cur_row));
                }
                if !table_rows.is_empty() {
                    out.push_str("\n\n");
                    out.push_str(&format_markdown_table(&table_rows, 20, 200));
                    out.push('\n');
                }
                in_table = false;
            }
            "tr" if in_table => cur_row.clear(),
            "/tr" if in_table => {
                if in_cell {
                    cur_row.push(std::mem::take(&mut cur_cell));
                    in_cell = false;
                }
                if !cur_row.is_empty() {
                    table_rows.push(std::mem::take(&mut cur_row));
                }
            }
            "td" | "th" if in_table => {
                if in_cell {
                    cur_row.push(std::mem::take(&mut cur_cell));
                }
                in_cell = true;
            }
            "/td" | "/th" if in_table => {
                if in_cell {
                    cur_row.push(std::mem::take(&mut cur_cell));
                    in_cell = false;
                }
            }
            _ if in_cell => {
                if tag_name == "br" {
                    cur_cell.push(' ');
                }
            }
            "h1" => out.push_str("\n\n# "),
            "h2" => out.push_str("\n\n## "),
            "h3" => out.push_str("\n\n### "),
            "h4" => out.push_str("\n\n#### "),
            "/h1" | "/h2" | "/h3" | "/h4" | "p" | "/p" | "div" | "/div" | "section" | "/section" | "article" | "/article" => out.push('\n'),
            "br" => out.push('\n'),
            "hr" => out.push_str("\n\n---\n\n"),
            "li" => out.push_str("\n- "),
            "blockquote" => out.push_str("\n\n> "),
            "strong" | "b" | "/strong" | "/b" => out.push_str("**"),
            "em" | "i" | "/em" | "/i" => out.push('*'),
            "pre" => {
                in_pre = true;
                out.push_str("\n\n```\n");
            }
            "/pre" => {
                in_pre = false;
                out.push_str("\n```\n\n");
            }
            "code" | "/code" if !in_pre => out.push('`'),
            _ => {}
        }
    }
    if !in_cell {
        out.push_str(&decode_xml_entities(rest));
    }
    let cleaned = collapse_blank_lines(&out);
    if cleaned.is_empty() {
        "*(Empty HTML document)*".into()
    } else {
        cleaned
    }
}

/// Scans uncompressed & FlateDecode PDF streams, parses `ToUnicode` CMaps (enabling CJK/CID fonts!),
/// and decodes both literal `(...)` and hex `<...>` strings in `Tj`/`TJ` text operators (`#28`).
pub(super) fn extract_pdf(bytes: &[u8]) -> String
{
    const MAX_TOTAL_STREAM_BYTES: usize = 32 * 1024 * 1024;
    let mut streams: Vec<Vec<u8>> = Vec::new();
    let mut total_stream_bytes = 0usize;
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

        let remaining = MAX_TOTAL_STREAM_BYTES.saturating_sub(total_stream_bytes);
        if remaining == 0 {
            break;
        }
        let stream_cap = remaining.min(2 * 1024 * 1024);
        let mut decoded = Vec::new();
        if ZlibDecoder::new(raw_stream).take(stream_cap as u64).read_to_end(&mut decoded).is_ok() && !decoded.is_empty() {
            total_stream_bytes += decoded.len();
            streams.push(decoded);
        } else {
            let take_len = raw_stream.len().min(stream_cap);
            total_stream_bytes += take_len;
            streams.push(raw_stream[..take_len].to_vec());
        }
        if streams.len() >= 256 {
            break;
        }
    }

    // Pass 1: collect all ToUnicode CMap mappings across the document for CJK / CID-font decoding.
    let mut cmap: HashMap<u32, String> = HashMap::new();
    for data in &streams {
        let text = String::from_utf8_lossy(data);
        if text.contains("beginbfchar") || text.contains("beginbfrange") {
            parse_tounicode_cmap(&text, &mut cmap);
        }
    }

    // Pass 2: extract readable text from content streams.
    let mut pages = Vec::new();
    let mut total_lines = 0usize;
    for data in &streams {
        let mut page_lines = Vec::new();
        extract_pdf_text_operators(data, &cmap, &mut page_lines);
        if !page_lines.is_empty() {
            total_lines += page_lines.len();
            pages.push(page_lines.join("\n"));
            if total_lines >= 4000 {
                break;
            }
        }
    }

    if pages.is_empty() {
        return format!(
            "PDF Document ({} bytes)\n\n*(No extractable text layer found — this PDF may be scanned/image-based. Click \"Browser\" or \"Open\" above for high-fidelity page viewing.)*",
            bytes.len()
        );
    }
    collapse_blank_lines(&pages.join("\n\n---\n\n"))
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize>
{
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn parse_tounicode_cmap(text: &str, cmap: &mut HashMap<u32, String>)
{
    let mut rest = text;
    while let Some(s) = rest.find("beginbfchar") {
        rest = &rest[s + 11..];
        let Some(e) = rest.find("endbfchar") else { break };
        let tokens = collect_hex_tokens(&rest[..e]);
        for pair in tokens.as_chunks::<2>().0 {
            if let Ok(code) = u32::from_str_radix(&pair[0], 16) {
                if let Some(decoded) = decode_utf16be_hex(&pair[1]) {
                    cmap.insert(code, decoded);
                }
            }
        }
        rest = &rest[e + 9..];
    }

    let mut rest = text;
    while let Some(s) = rest.find("beginbfrange") {
        rest = &rest[s + 12..];
        let Some(e) = rest.find("endbfrange") else { break };
        for line in rest[..e].lines() {
            let tokens = collect_hex_tokens(line);
            if tokens.len() < 3 {
                continue;
            }
            let (Ok(start), Ok(end_code)) = (u32::from_str_radix(&tokens[0], 16), u32::from_str_radix(&tokens[1], 16)) else {
                continue;
            };
            let span = end_code.saturating_sub(start).min(1024);
            if line.contains('[') {
                for (offset, dst) in tokens.iter().skip(2).take((span + 1) as usize).enumerate() {
                    if let (Some(code), Some(decoded)) = (start.checked_add(offset as u32), decode_utf16be_hex(dst)) {
                        cmap.insert(code, decoded);
                    }
                }
            } else if let Ok(base_dst) = u32::from_str_radix(&tokens[2], 16) {
                for offset in 0..=span {
                    if let (Some(code), Some(ch)) = (start.checked_add(offset), base_dst.checked_add(offset).and_then(char::from_u32)) {
                        cmap.insert(code, ch.to_string());
                    }
                }
            }
        }
        rest = &rest[e + 10..];
    }
}

fn collect_hex_tokens(s: &str) -> Vec<String>
{
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(a) = rest.find('<') {
        rest = &rest[a + 1..];
        if rest.starts_with('<') {
            rest = &rest[1..];
            continue;
        }
        let Some(b) = rest.find('>') else { break };
        let hex: String = rest[..b].chars().filter(|c| c.is_ascii_hexdigit()).collect();
        if !hex.is_empty() {
            out.push(hex);
        }
        rest = &rest[b + 1..];
    }
    out
}

fn decode_utf16be_hex(hex: &str) -> Option<String>
{
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    let chars: Vec<char> = hex.chars().collect();
    for pair in chars.as_chunks::<2>().0 {
        let s: String = pair.iter().collect();
        bytes.push(u8::from_str_radix(&s, 16).ok()?);
    }
    if bytes.is_empty() {
        return None;
    }
    if bytes.len() == 1 {
        return char::from_u32(u32::from(bytes[0])).map(|c| c.to_string());
    }
    let slice = if bytes.starts_with(&[0xFE, 0xFF]) { &bytes[2..] } else { &bytes[..] };
    let units: Vec<u16> = slice.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
    let s = String::from_utf16_lossy(&units);
    (!s.is_empty()).then_some(s)
}

fn decode_pdf_hex_string(hex: &str, cmap: &HashMap<u32, String>) -> String
{
    let clean: String = hex.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if clean.len() < 2 {
        return String::new();
    }
    if clean.to_ascii_uppercase().starts_with("FEFF") {
        return decode_utf16be_hex(&clean).unwrap_or_default();
    }
    if !cmap.is_empty() && clean.len().is_multiple_of(4) {
        let mut out = String::new();
        let mut matched = 0usize;
        let total = clean.len() / 4;
        for i in (0..clean.len()).step_by(4) {
            if let Ok(code) = u32::from_str_radix(&clean[i..i + 4], 16) {
                if let Some(mapped) = cmap.get(&code) {
                    out.push_str(mapped);
                    matched += 1;
                }
            }
        }
        if matched > 0 && matched * 2 >= total {
            return out;
        }
    }
    let mut out = String::new();
    for i in (0..clean.len() - 1).step_by(2) {
        if let Ok(b) = u8::from_str_radix(&clean[i..i + 2], 16) {
            if let Some(mapped) = cmap.get(&u32::from(b)) {
                out.push_str(mapped);
            } else if b.is_ascii_graphic() || b == b' ' {
                out.push(b as char);
            }
        }
    }
    out
}

fn extract_pdf_text_operators(stream: &[u8], cmap: &HashMap<u32, String>, out: &mut Vec<String>)
{
    let text = String::from_utf8_lossy(stream);
    if !text.contains("BT") && !text.contains("Tj") && !text.contains("TJ") {
        return;
    }
    let bytes = text.as_bytes();
    let mut i = 0usize;
    let mut cur_line = String::new();
    let mut in_text_obj = false;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"BT") && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            in_text_obj = true;
            i += 2;
            continue;
        }
        if bytes[i..].starts_with(b"ET") && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            if !cur_line.trim().is_empty() {
                out.push(cur_line.trim().to_owned());
                cur_line.clear();
            }
            in_text_obj = false;
            i += 2;
            continue;
        }
        if !in_text_obj {
            i += 1;
            continue;
        }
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
                            b'0'..=b'7' => {
                                let mut oct = (bytes[i] - b'0') as u32;
                                for _ in 0..2 {
                                    if i + 1 < bytes.len() && (b'0'..=b'7').contains(&bytes[i + 1]) {
                                        i += 1;
                                        oct = oct * 8 + (bytes[i] - b'0') as u32;
                                    } else {
                                        break;
                                    }
                                }
                                if let Some(ch) = char::from_u32(oct).filter(|c| !c.is_control() || *c == ' ') {
                                    lit.push(ch);
                                }
                            }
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
            cur_line.push_str(&lit);
        } else if bytes[i] == b'<' && bytes.get(i + 1) != Some(&b'<') {
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i] != b'>' {
                i += 1;
            }
            let hex_slice = &text[start..i.min(text.len())];
            let decoded = decode_pdf_hex_string(hex_slice, cmap);
            cur_line.push_str(&decoded);
            if i < bytes.len() {
                i += 1;
            }
        } else if bytes[i..].starts_with(b"T*") || bytes[i..].starts_with(b"Td") || bytes[i..].starts_with(b"TD") {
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
