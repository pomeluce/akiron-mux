//! Pure-Rust rich structured parsers for RTF, ODT, and HTML into `WorkspaceWordDoc` (`#43`).

use std::collections::HashMap;

use akmux_protocol::*;
use base64::Engine;

use super::decode_xml_entities;
use super::zip_office::{media_mime_for_path, read_zip_entries_filtered, xml_attr};

/// Parses RTF (`\b`, `\i`, `\ul`, `\strike`, `\fs`, `\cf`, `\colortbl`, `\qc`/`\qr`, `\par`, `\page`, `\uN`)
/// into styled `WorkspaceWordDoc` pages (`#43`).
pub(super) fn parse_rtf_structured(bytes: &[u8]) -> Option<WorkspaceWordDoc>
{
    let raw = String::from_utf8_lossy(bytes);
    if !raw.trim_start().starts_with("{\\rtf") {
        return None;
    }
    let color_table = parse_rtf_color_table(&raw);

    #[derive(Clone, Copy)]
    struct RtfState
    {
        bold: bool,
        italic: bool,
        underline: bool,
        strike: bool,
        fs_x10: u16,
        color_idx: usize,
        align: WorkspaceTextAlign,
        skip_group: bool,
    }

    let mut state = RtfState {
        bold: false,
        italic: false,
        underline: false,
        strike: false,
        fs_x10: 110,
        color_idx: 0,
        align: WorkspaceTextAlign::Left,
        skip_group: false,
    };
    let mut stack: Vec<RtfState> = Vec::new();
    let mut pages: Vec<WorkspaceWordPage> = vec![WorkspaceWordPage {
        page_number: 1,
        blocks: Vec::new(),
    }];
    let mut cur_runs: Vec<WorkspaceTextRun> = Vec::new();
    let mut cur_text = String::new();

    let flush_run = |text: &mut String, runs: &mut Vec<WorkspaceTextRun>, st: &RtfState, colors: &[Option<u32>]| {
        if text.is_empty() {
            return;
        }
        let t = std::mem::take(text);
        runs.push(WorkspaceTextRun {
            text: t,
            bold: st.bold,
            italic: st.italic,
            underline: st.underline,
            strikethrough: st.strike,
            code: false,
            font_size_x10: st.fs_x10,
            color_rgb: colors.get(st.color_idx).copied().flatten(),
            bg_rgb: None,
            link_url: None,
        });
    };

    let flush_para = |text: &mut String, runs: &mut Vec<WorkspaceTextRun>, pages: &mut [WorkspaceWordPage], st: &RtfState, colors: &[Option<u32>]| {
        flush_run(text, runs, st, colors);
        if runs.is_empty() {
            return;
        }
        let r = std::mem::take(runs);
        if r.iter().all(|x| x.text.trim().is_empty()) {
            return;
        }
        pages.last_mut().unwrap().blocks.push(WorkspaceWordBlock::Paragraph {
            align: st.align,
            heading_level: None,
            indent_px: 0,
            list_marker: None,
            bg_rgb: None,
            border_left_rgb: None,
            space_before_px: 0,
            space_after_px: 6,
            runs: r,
        });
    };

    let bs = raw.as_bytes();
    let mut i = 0usize;
    while i < bs.len() {
        match bs[i] {
            b'{' => {
                flush_run(&mut cur_text, &mut cur_runs, &state, &color_table);
                stack.push(state);
                i += 1;
            }
            b'}' => {
                flush_run(&mut cur_text, &mut cur_runs, &state, &color_table);
                if let Some(prev) = stack.pop() {
                    state = prev;
                }
                i += 1;
            }
            b'\\' => {
                i += 1;
                if i >= bs.len() {
                    break;
                }
                let ch = bs[i];
                if ch == b'*' {
                    state.skip_group = true;
                    i += 1;
                    continue;
                }
                if matches!(ch, b'\\' | b'{' | b'}') {
                    if !state.skip_group {
                        cur_text.push(ch as char);
                    }
                    i += 1;
                    continue;
                }
                if ch == b'\'' {
                    if i + 2 < bs.len() && bs[i + 1].is_ascii_hexdigit() && bs[i + 2].is_ascii_hexdigit() {
                        if let Ok(byte) = u8::from_str_radix(&raw[i + 1..i + 3], 16) {
                            if !state.skip_group && (byte >= 0x20 || byte == b'\t') {
                                cur_text.push(byte as char);
                            }
                        }
                        i += 3;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if ch == b'~' {
                    if !state.skip_group {
                        cur_text.push(' ');
                    }
                    i += 1;
                    continue;
                }
                let ws = i;
                while i < bs.len() && bs[i].is_ascii_alphabetic() {
                    i += 1;
                }
                let word = &raw[ws..i];
                let ns = i;
                if i < bs.len() && bs[i] == b'-' {
                    i += 1;
                }
                while i < bs.len() && bs[i].is_ascii_digit() {
                    i += 1;
                }
                let param = (i > ns).then(|| raw[ns..i].parse::<i32>().ok()).flatten();
                if i < bs.len() && bs[i] == b' ' {
                    i += 1;
                }

                if matches!(word, "fonttbl" | "colortbl" | "stylesheet" | "info" | "pict" | "header" | "footer") {
                    state.skip_group = true;
                    continue;
                }
                if state.skip_group {
                    continue;
                }
                match word {
                    "b" => {
                        flush_run(&mut cur_text, &mut cur_runs, &state, &color_table);
                        state.bold = param != Some(0);
                    }
                    "i" => {
                        flush_run(&mut cur_text, &mut cur_runs, &state, &color_table);
                        state.italic = param != Some(0);
                    }
                    "ul" => {
                        flush_run(&mut cur_text, &mut cur_runs, &state, &color_table);
                        state.underline = param != Some(0);
                    }
                    "ulnone" => {
                        flush_run(&mut cur_text, &mut cur_runs, &state, &color_table);
                        state.underline = false;
                    }
                    "strike" => {
                        flush_run(&mut cur_text, &mut cur_runs, &state, &color_table);
                        state.strike = param != Some(0);
                    }
                    "fs" => {
                        flush_run(&mut cur_text, &mut cur_runs, &state, &color_table);
                        if let Some(hp) = param.filter(|&p| p > 0) {
                            state.fs_x10 = (hp as u16).saturating_mul(5).clamp(80, 480);
                        }
                    }
                    "cf" => {
                        flush_run(&mut cur_text, &mut cur_runs, &state, &color_table);
                        state.color_idx = param.unwrap_or(0).max(0) as usize;
                    }
                    "qc" => state.align = WorkspaceTextAlign::Center,
                    "qr" => state.align = WorkspaceTextAlign::Right,
                    "ql" => state.align = WorkspaceTextAlign::Left,
                    "qj" => state.align = WorkspaceTextAlign::Justify,
                    "pard" => state.align = WorkspaceTextAlign::Left,
                    "plain" => {
                        flush_run(&mut cur_text, &mut cur_runs, &state, &color_table);
                        state.bold = false;
                        state.italic = false;
                        state.underline = false;
                        state.strike = false;
                        state.color_idx = 0;
                    }
                    "par" | "line" => flush_para(&mut cur_text, &mut cur_runs, &mut pages, &state, &color_table),
                    "page" => {
                        flush_para(&mut cur_text, &mut cur_runs, &mut pages, &state, &color_table);
                        if !pages.last().unwrap().blocks.is_empty() && pages.len() < 32 {
                            let next = pages.len() as u32 + 1;
                            pages.push(WorkspaceWordPage {
                                page_number: next,
                                blocks: Vec::new(),
                            });
                        }
                    }
                    "tab" => cur_text.push('\t'),
                    "u" => {
                        if let Some(code) = param {
                            let u16_val = if code < 0 { (code + 65536) as u32 } else { code as u32 };
                            if let Some(c) = char::from_u32(u16_val) {
                                cur_text.push(c);
                            }
                            if i < bs.len() && bs[i] == b'?' {
                                i += 1;
                            }
                        }
                    }
                    _ => {}
                }
            }
            b'\r' | b'\n' => i += 1,
            _ => {
                let ch = raw[i..].chars().next().unwrap_or(' ');
                if !state.skip_group {
                    cur_text.push(ch);
                }
                i += ch.len_utf8();
            }
        }
    }
    flush_para(&mut cur_text, &mut cur_runs, &mut pages, &state, &color_table);
    pages.retain(|p| !p.blocks.is_empty());
    (!pages.is_empty()).then_some(WorkspaceWordDoc {
        landscape: false,
        header_text: None,
        footer_text: None,
        pages,
        media: Vec::new(),
    })
}

fn parse_rtf_color_table(raw: &str) -> Vec<Option<u32>>
{
    let mut table = vec![None];
    let Some(s) = raw.find("{\\colortbl") else { return table };
    let Some(e) = raw[s..].find('}') else { return table };
    for entry in raw[s + 10..s + e].split(';') {
        let r = extract_rtf_num(entry, "\\red");
        let g = extract_rtf_num(entry, "\\green");
        let b = extract_rtf_num(entry, "\\blue");
        if let (Some(rv), Some(gv), Some(bv)) = (r, g, b) {
            table.push(Some(((rv as u32) << 16) | ((gv as u32) << 8) | (bv as u32)));
        } else if !entry.trim().is_empty() {
            table.push(None);
        }
    }
    table
}

fn extract_rtf_num(s: &str, key: &str) -> Option<u8>
{
    let pos = s.find(key)?;
    let digits: String = s[pos + key.len()..].chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u8>().ok()
}

/// Parses OpenDocument Text (`.odt`) headings, paragraphs, and embedded `Pictures/*` images (`#43`).
pub(super) fn parse_odt_structured(bytes: &[u8]) -> Option<WorkspaceWordDoc>
{
    let entries = read_zip_entries_filtered(bytes, true)?;
    let xml = String::from_utf8_lossy(entries.get("content.xml")?);
    let mut blocks = Vec::new();
    let mut media = Vec::new();
    let mut media_map: HashMap<String, String> = HashMap::new();

    let mut rest = xml.as_ref();
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt + 1..];
        let Some(gt) = rest.find('>') else { break };
        let tag = rest[..gt].trim();
        rest = &rest[gt + 1..];

        if is_exact_tag_name(tag, "text:h") && !tag.ends_with('/') {
            let lvl = xml_attr(tag, "text:outline-level").and_then(|v| v.parse::<u8>().ok()).unwrap_or(2).clamp(1, 4);
            if let Some(end) = rest.find("</text:h>") {
                let txt = decode_xml_entities(&strip_xml_tags(&rest[..end])).trim().to_owned();
                rest = &rest[end + 9..];
                if !txt.is_empty() {
                    blocks.push(WorkspaceWordBlock::Paragraph {
                        align: WorkspaceTextAlign::Left,
                        heading_level: Some(lvl),
                        indent_px: 0,
                        list_marker: None,
                        bg_rgb: None,
                        border_left_rgb: None,
                        space_before_px: 8,
                        space_after_px: 6,
                        runs: vec![WorkspaceTextRun {
                            text: txt,
                            bold: true,
                            ..Default::default()
                        }],
                    });
                }
            }
        } else if is_exact_tag_name(tag, "text:p") && !tag.ends_with('/') {
            if let Some(end) = rest.find("</text:p>") {
                let inner = &rest[..end];
                rest = &rest[end + 9..];
                if let Some(href_pos) = inner.find("xlink:href=\"Pictures/") {
                    let tail = &inner[href_pos + 12..];
                    if let Some(q) = tail.find('"') {
                        let pic_key = &tail[..q];
                        let media_id = if let Some(existing) = media_map.get(pic_key) {
                            Some(existing.clone())
                        } else if media.len() < 24 {
                            entries.get(pic_key).filter(|b| !b.is_empty()).map(|pic_bytes| {
                                let mid = format!("odt-m-{}", media.len() + 1);
                                media.push(WorkspaceDocMedia {
                                    id: mid.clone(),
                                    mime_type: media_mime_for_path(pic_key).into(),
                                    base64_data: base64::engine::general_purpose::STANDARD.encode(pic_bytes),
                                });
                                media_map.insert(pic_key.to_owned(), mid.clone());
                                mid
                            })
                        } else {
                            None
                        };
                        if let Some(mid) = media_id {
                            blocks.push(WorkspaceWordBlock::Image {
                                media_id: mid,
                                width_px: 480,
                                height_px: 300,
                                align: WorkspaceTextAlign::Center,
                            });
                        }
                    }
                }
                let txt = decode_xml_entities(&strip_xml_tags(inner)).trim().to_owned();
                if !txt.is_empty() {
                    blocks.push(WorkspaceWordBlock::Paragraph {
                        align: WorkspaceTextAlign::Left,
                        heading_level: None,
                        indent_px: 0,
                        list_marker: None,
                        bg_rgb: None,
                        border_left_rgb: None,
                        space_before_px: 0,
                        space_after_px: 6,
                        runs: vec![WorkspaceTextRun { text: txt, ..Default::default() }],
                    });
                }
            }
        }
    }

    (!blocks.is_empty()).then_some(WorkspaceWordDoc {
        landscape: false,
        header_text: None,
        footer_text: None,
        pages: vec![WorkspaceWordPage { page_number: 1, blocks }],
        media,
    })
}

fn is_exact_tag_name(tag: &str, name: &str) -> bool
{
    if let Some(rest) = tag.strip_prefix(name) {
        rest.is_empty() || rest.starts_with(|c: char| c.is_ascii_whitespace() || c == '/')
    } else {
        false
    }
}

fn strip_xml_tags(xml: &str) -> String
{
    let mut out = String::new();
    let mut in_tag = false;
    for ch in xml.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}
