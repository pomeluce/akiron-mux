//! Pure Markdown file-link normalizer & workspace link target parser (`#1`, `#9`, `P0-4`).
//!
//! Ensures file links in Agent conversations (e.g. `[lsp.lua](file:///home/marcus/.../lsp.lua)`,
//! backtick-wrapped `` `[lsp.lua](file:///...)` ``, path-labeled `[lua/plugins/lsp.lua](file:///...)`,
//! escaped `\[lsp.lua\](file:///...)`, spaces/parens in `file://` URIs, or bare `file:///...`)
//! consistently render as clickable filenames and resolve cleanly to the Right Sidebar → Files tab.

mod target;

pub use target::{parse_clicked_link_target, percent_decode_uri, ParsedLinkTarget};

use target::{format_file_md_link, is_file_link_destination};

/// Normalizes Markdown file links outside fenced code blocks so file references always render
/// cleanly as clickable filenames without raw `[name](file://...)` leakage (`#1`).
pub fn normalize_markdown_file_links(markdown: &str) -> String
{
    let mut out = String::with_capacity(markdown.len() + 32);
    let mut active_fence: Option<(char, usize)> = None;
    let mut prev_was_setext_eq = false;
    let lines: Vec<&str> = markdown.split('\n').collect();

    for (idx, raw_line) in lines.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let trimmed = line.trim_start();

        if let Some((fence_ch, fence_len)) = active_fence {
            out.push_str(line);
            if is_closing_fence(trimmed, fence_ch, fence_len) {
                active_fence = None;
            }
            prev_was_setext_eq = false;
            continue;
        }

        if let Some(fence) = detect_opening_fence(line) {
            active_fence = Some(fence);
            out.push_str(line);
            prev_was_setext_eq = false;
            continue;
        }

        // Guard against `wooorm/markdown-rs#275` setext-heading panic (`===` immediately followed by `---`)
        // which otherwise forces `gpui-base` to fall back to unparsed plain text.
        let is_setext_dash = trimmed.len() >= 3 && trimmed.bytes().all(|b| b == b'-');
        if prev_was_setext_eq && is_setext_dash {
            out.push('\n');
        }
        prev_was_setext_eq = trimmed.len() >= 3 && trimmed.bytes().all(|b| b == b'=');

        let is_table_row = trimmed.starts_with('|');
        out.push_str(&normalize_line_file_links(line, is_table_row));
    }

    out
}

fn detect_opening_fence(line: &str) -> Option<(char, usize)>
{
    let lead_spaces = line.bytes().take_while(|&b| b == b' ').count();
    if lead_spaces > 3 {
        return None;
    }
    let rest = &line[lead_spaces..];
    let first = rest.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = rest.chars().take_while(|&c| c == first).count();
    if count < 3 {
        return None;
    }
    if first == '`' && rest[count..].contains('`') {
        return None;
    }
    Some((first, count))
}

fn is_closing_fence(trimmed: &str, ch: char, min_len: usize) -> bool
{
    let count = trimmed.chars().take_while(|&c| c == ch).count();
    count >= min_len && trimmed[count..].trim().is_empty()
}

fn normalize_line_file_links(line: &str, is_table_row: bool) -> String
{
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len + 16);
    let mut i = 0usize;

    while i < len {
        // 1. Inline code span: unwrap ONLY when the entire span is a single file link
        //    e.g. `` `[lsp.lua](file:///home/.../lsp.lua)` ``; otherwise copy verbatim.
        if bytes[i] == b'`' {
            let ticks = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            if let Some(close_rel) = find_closing_ticks(&line[i + ticks..], ticks) {
                let inner = &line[i + ticks..i + ticks + close_rel];
                let inner_trim = inner.trim();
                if let Some((label, dest, consumed)) = parse_md_link_at(inner_trim, 0) {
                    if consumed == inner_trim.len() && is_file_link_destination(&dest) {
                        out.push_str(&format_file_md_link(&label, &dest));
                        i += ticks + close_rel + ticks;
                        continue;
                    }
                }
                let span_end = i + ticks + close_rel + ticks;
                out.push_str(&line[i..span_end]);
                i = span_end;
                continue;
            }
        }

        // 2. Replace HTML `<br>` / `<br/>` / `<br />` cleanly when raw HTML parsing is disabled.
        if bytes[i] == b'<' {
            if let Some(br_len) = match_html_br(&line[i..]) {
                out.push_str(if is_table_row { " / " } else { "  \n" });
                i += br_len;
                continue;
            }
        }

        // 3. Escaped file link `\[label\](file://...)`
        if line[i..].starts_with(r"\[") {
            if let Some((label, dest, consumed)) = parse_escaped_md_link_at(line, i) {
                if is_file_link_destination(&dest) {
                    out.push_str(&format_file_md_link(&label, &dest));
                    i += consumed;
                    continue;
                }
            }
        }

        // 4. Standard Markdown link `[label](dest)` — normalize path labels & encode file:// URLs
        if bytes[i] == b'[' && (i == 0 || bytes[i - 1] != b'!') {
            if let Some((label, dest, consumed)) = parse_md_link_at(line, i) {
                if is_file_link_destination(&dest) {
                    out.push_str(&format_file_md_link(&label, &dest));
                    i += consumed;
                    continue;
                }
            }
        }

        // 5. Bare `file://...` URI outside Markdown links -> `[basename](file://...)`
        if line[i..].starts_with("file://") {
            let end = scan_bare_file_uri_end(line, i);
            let raw_uri = &line[i..end];
            if raw_uri.len() > "file://".len() {
                out.push_str(&format_file_md_link("", raw_uri));
                i = end;
                continue;
            }
        }

        let ch = line[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn find_closing_ticks(rest: &str, ticks: usize) -> Option<usize>
{
    let b = rest.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'`' {
            let run = b[i..].iter().take_while(|&&c| c == b'`').count();
            if run == ticks {
                return Some(i);
            }
            i += run;
        } else {
            i += 1;
        }
    }
    None
}

fn match_html_br(s: &str) -> Option<usize>
{
    let lower_prefix: String = s.chars().take(8).map(|c| c.to_ascii_lowercase()).collect();
    if !lower_prefix.starts_with("<br") {
        return None;
    }
    let rest = &s[3..];
    let ws = rest.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
    let after_ws = &rest[ws..];
    if after_ws.starts_with('>') {
        Some(3 + ws + 1)
    } else if after_ws.starts_with("/>") {
        Some(3 + ws + 2)
    } else {
        None
    }
}

fn parse_escaped_md_link_at(s: &str, start: usize) -> Option<(String, String, usize)>
{
    let rest = s.get(start..)?;
    if !rest.starts_with(r"\[") {
        return None;
    }
    let close_rel = rest[2..].find(r"\](")?;
    let label = rest[2..2 + close_rel].to_owned();
    let dest_start = 2 + close_rel + 3;
    let (dest, dest_end_rel) = scan_link_destination(rest, dest_start)?;
    Some((label, dest, dest_end_rel))
}

fn parse_md_link_at(s: &str, start: usize) -> Option<(String, String, usize)>
{
    let rest = s.get(start..)?;
    if !rest.starts_with('[') {
        return None;
    }
    let bytes = rest.as_bytes();
    let mut i = 1usize;
    let mut bracket_depth = 1usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() => i += 2,
            b'[' => {
                bracket_depth += 1;
                i += 1;
            }
            b']' => {
                bracket_depth -= 1;
                if bracket_depth == 0 {
                    break;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    if bracket_depth != 0 || i + 1 >= bytes.len() || bytes[i + 1] != b'(' {
        return None;
    }
    let label = rest[1..i].to_owned();
    let (dest, consumed) = scan_link_destination(rest, i + 2)?;
    Some((label, dest, consumed))
}

fn scan_link_destination(rest: &str, dest_start: usize) -> Option<(String, usize)>
{
    let after = rest.get(dest_start..)?;
    if let Some(inner) = after.strip_prefix('<') {
        let end_gt = inner.find('>')?;
        let after_gt = &inner[end_gt + 1..];
        let close_paren = after_gt.find(')')?;
        if !after_gt[..close_paren].trim().is_empty() {
            return None;
        }
        let dest = inner[..end_gt].trim().to_owned();
        return Some((dest, dest_start + 1 + end_gt + 1 + close_paren + 1));
    }

    let bytes = rest.as_bytes();
    let mut i = dest_start;
    let mut paren_depth = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() => i += 2,
            b'(' => {
                paren_depth += 1;
                i += 1;
            }
            b')' => {
                if paren_depth == 0 {
                    let dest = rest[dest_start..i].trim().to_owned();
                    return (!dest.is_empty()).then_some((dest, i + 1));
                }
                paren_depth -= 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

fn scan_bare_file_uri_end(line: &str, start: usize) -> usize
{
    let mut end = start;
    for (rel, ch) in line[start..].char_indices() {
        if ch.is_whitespace() || matches!(ch, ')' | ']' | '}' | '>' | ',' | ';' | '"' | '\'' | '`' | '，' | '。' | '）' | '】' | '；' | '：' | '、') {
            break;
        }
        end = start + rel + ch.len_utf8();
    }
    while end > start && matches!(line.as_bytes()[end - 1], b'.' | b':' | b'!' | b'?') {
        end -= 1;
    }
    end
}
