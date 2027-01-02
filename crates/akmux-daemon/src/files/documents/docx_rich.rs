//! Pure-Rust rich OOXML DOCX structured parser (`#43`):
//! Preserves real page breaks, landscape/portrait orientation, headers & footers, style inheritance,
//! run colors/highlights/sizes/bold/italic/underline/strikethrough/hyperlinks, paragraph alignment,
//! shading/left borders/indents/numbered lists, embedded images (`word/media/*`), and styled tables.

use std::collections::HashMap;

use akmux_protocol::*;
use base64::Engine;

use super::docx_styles::{
    extract_header_footer, find_tag_attr, infer_heading_level, named_highlight_rgb, parse_jc, parse_numbering_xml, parse_styles_xml, slice_between, StyleDefaults,
};
use super::zip_office::{
    docx_toggle_state, extract_plain_xml_text, find_closing_tag, find_exact_open_tag, has_docx_toggle, media_mime_for_path, parse_hex_rgb, parse_rels_xml,
    read_zip_entries_filtered, xml_attr,
};

struct DocxParseCtx
{
    styles: HashMap<String, StyleDefaults>,
    rels: HashMap<String, String>,
    num_is_ordered: HashMap<String, bool>,
    num_counters: HashMap<(String, usize), u32>,
    media: Vec<WorkspaceDocMedia>,
    media_map: HashMap<String, String>,
    entries: HashMap<String, Vec<u8>>,
}

pub(super) fn parse_docx_structured(bytes: &[u8]) -> Option<WorkspaceWordDoc>
{
    let entries = read_zip_entries_filtered(bytes, true)?;
    let doc_xml = String::from_utf8_lossy(entries.get("word/document.xml")?).into_owned();

    let landscape = doc_xml
        .find("<w:pgSz")
        .and_then(|i| doc_xml[i..].find('>').map(|g| &doc_xml[i..i + g]))
        .and_then(|tag| xml_attr(tag, "w:orient"))
        .is_some_and(|o| o.eq_ignore_ascii_case("landscape"));

    let header_text = extract_header_footer(&entries, "word/header");
    let footer_text = extract_header_footer(&entries, "word/footer");

    let mut ctx = DocxParseCtx {
        styles: parse_styles_xml(entries.get("word/styles.xml")),
        rels: parse_rels_xml(entries.get("word/_rels/document.xml.rels")),
        num_is_ordered: parse_numbering_xml(entries.get("word/numbering.xml")),
        num_counters: HashMap::new(),
        media: Vec::new(),
        media_map: HashMap::new(),
        entries,
    };

    let body_slice = doc_xml
        .find("<w:body")
        .and_then(|s| doc_xml[s..].find('>').map(|g| &doc_xml[s + g + 1..]))
        .and_then(|rest| rest.rfind("</w:body>").map(|e| &rest[..e]))
        .unwrap_or(&doc_xml);

    let mut pages: Vec<WorkspaceWordPage> = vec![WorkspaceWordPage {
        page_number: 1,
        blocks: Vec::new(),
    }];

    let mut rest = body_slice;
    while !rest.is_empty() {
        let next_p = find_exact_open_tag(rest, 0, "<w:p");
        let next_tbl = find_exact_open_tag(rest, 0, "<w:tbl");
        match (next_p, next_tbl) {
            (Some(p_pos), Some(t_pos)) if t_pos < p_pos => {
                rest = &rest[t_pos..];
                let Some(end) = find_closing_tag(rest, "<w:tbl", "</w:tbl>") else { break };
                if let Some(tbl) = parse_docx_table_rich(&rest[..end + 8], &mut ctx) {
                    pages.last_mut().unwrap().blocks.push(tbl);
                }
                rest = &rest[end + 8..];
            }
            (None, Some(t_pos)) => {
                rest = &rest[t_pos..];
                let Some(end) = find_closing_tag(rest, "<w:tbl", "</w:tbl>") else { break };
                if let Some(tbl) = parse_docx_table_rich(&rest[..end + 8], &mut ctx) {
                    pages.last_mut().unwrap().blocks.push(tbl);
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
                let p_xml = &rest[..end + 6];
                rest = &rest[end + 6..];

                let break_before = p_xml.contains("<w:pageBreakBefore");
                let break_inside = p_xml.contains("w:type=\"page\"") || p_xml.contains("w:type='page'");
                if break_before && !pages.last().unwrap().blocks.is_empty() && pages.len() < 32 {
                    let next_num = pages.len() as u32 + 1;
                    pages.push(WorkspaceWordPage {
                        page_number: next_num,
                        blocks: Vec::new(),
                    });
                }

                let emitted = parse_docx_paragraph_blocks(p_xml, &mut ctx);
                pages.last_mut().unwrap().blocks.extend(emitted);

                if break_inside && !pages.last().unwrap().blocks.is_empty() && pages.len() < 32 {
                    let next_num = pages.len() as u32 + 1;
                    pages.push(WorkspaceWordPage {
                        page_number: next_num,
                        blocks: Vec::new(),
                    });
                }
            }
            (None, None) => break,
        }
    }

    pages.retain(|p| !p.blocks.is_empty());
    for (idx, pg) in pages.iter_mut().enumerate() {
        pg.page_number = (idx + 1) as u32;
    }
    if pages.is_empty() {
        return None;
    }
    Some(WorkspaceWordDoc {
        landscape,
        header_text,
        footer_text,
        pages,
        media: ctx.media,
    })
}

fn parse_docx_paragraph_blocks(p_xml: &str, ctx: &mut DocxParseCtx) -> Vec<WorkspaceWordBlock>
{
    let mut blocks = Vec::new();
    let ppr = slice_between(p_xml, "<w:pPr", "</w:pPr>");
    let style_id = ppr.and_then(|p| find_tag_attr(p, "<w:pStyle", "w:val"));
    let st_def = style_id.and_then(|id| ctx.styles.get(id)).cloned().unwrap_or_default();

    let heading_level = st_def.heading_level.or_else(|| style_id.and_then(|id| infer_heading_level(&id.to_ascii_lowercase())));
    let align = ppr
        .and_then(|p| find_tag_attr(p, "<w:jc", "w:val"))
        .map(parse_jc)
        .or(st_def.align)
        .unwrap_or(WorkspaceTextAlign::Left);

    let bg_rgb = ppr.and_then(|p| find_tag_attr(p, "<w:shd", "w:fill")).and_then(parse_hex_rgb);
    let border_left_rgb = ppr.and_then(|p| {
        let pbdr = slice_between(p, "<w:pBdr", "</w:pBdr>")?;
        let left_tag = pbdr.find("<w:left")?;
        let gt = pbdr[left_tag..].find('>')?;
        let t = &pbdr[left_tag..left_tag + gt];
        if t.contains("w:val=\"none\"") || t.contains("w:val=\"nil\"") {
            return None;
        }
        xml_attr(t, "w:color").and_then(parse_hex_rgb).or(Some(0x3B82F6))
    });
    let is_hr = ppr
        .and_then(|p| slice_between(p, "<w:pBdr", "</w:pBdr>"))
        .and_then(|pbdr| find_exact_open_tag(pbdr, 0, "<w:bottom").and_then(|s| pbdr[s..].find('>').map(|g| &pbdr[s..s + g])))
        .is_some_and(|tag| !matches!(xml_attr(tag, "w:val"), Some(v) if v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("nil")));

    let mut indent_px = ppr
        .and_then(|p| find_tag_attr(p, "<w:ind", "w:left").or_else(|| find_tag_attr(p, "<w:ind", "w:start")))
        .and_then(|v| v.parse::<u32>().ok())
        .map(|twips| (twips / 20).min(120) as u16)
        .unwrap_or(0);

    let list_marker = ppr.and_then(|p| {
        if !p.contains("<w:numPr") {
            return None;
        }
        let ilvl = find_tag_attr(p, "<w:ilvl", "w:val").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0).min(4);
        let num_id = find_tag_attr(p, "<w:numId", "w:val").unwrap_or("0").to_owned();
        if indent_px == 0 {
            indent_px = ((ilvl + 1) * 18) as u16;
        }
        if ctx.num_is_ordered.get(&num_id).copied().unwrap_or(false) {
            let entry = ctx.num_counters.entry((num_id, ilvl)).or_insert(0);
            *entry += 1;
            Some(format!("{}.", *entry))
        } else {
            Some(match ilvl {
                0 => "•".into(),
                1 => "◦".into(),
                _ => "▪".into(),
            })
        }
    });

    let space_before_px = ppr
        .and_then(|p| find_tag_attr(p, "<w:spacing", "w:before"))
        .and_then(|v| v.parse::<u32>().ok())
        .map(|tw| (tw / 20).min(36) as u16)
        .unwrap_or(0);
    let space_after_px = ppr
        .and_then(|p| find_tag_attr(p, "<w:spacing", "w:after"))
        .and_then(|v| v.parse::<u32>().ok())
        .map(|tw| (tw / 20).min(28) as u16)
        .unwrap_or(0);

    let (runs, images) = extract_paragraph_runs_and_images(p_xml, &st_def, ctx, align);
    if !runs.is_empty() {
        blocks.push(WorkspaceWordBlock::Paragraph {
            align,
            heading_level,
            indent_px,
            list_marker,
            bg_rgb,
            border_left_rgb,
            space_before_px,
            space_after_px,
            runs,
        });
    } else if is_hr {
        blocks.push(WorkspaceWordBlock::HorizontalRule);
    }
    blocks.extend(images);
    blocks
}

fn extract_paragraph_runs_and_images(p_xml: &str, st_def: &StyleDefaults, ctx: &mut DocxParseCtx, align: WorkspaceTextAlign) -> (Vec<WorkspaceTextRun>, Vec<WorkspaceWordBlock>)
{
    let mut runs = Vec::new();
    let mut images = Vec::new();

    let mut link_spans: Vec<(usize, usize, String)> = Vec::new();
    let mut scan = 0usize;
    while let Some(rel) = p_xml[scan..].find("<w:hyperlink") {
        let start = scan + rel;
        let Some(gt) = p_xml[start..].find('>') else { break };
        let Some(end_rel) = p_xml[start..].find("</w:hyperlink>") else { break };
        if let Some(rid) = xml_attr(&p_xml[start..start + gt], "r:id") {
            if let Some(url) = ctx.rels.get(rid).cloned() {
                link_spans.push((start, start + end_rel, url));
            }
        }
        scan = start + end_rel + 14;
    }

    let mut pos = 0usize;
    while let Some(rs) = find_exact_open_tag(p_xml, pos, "<w:r") {
        let Some(gt_rel) = p_xml[rs..].find('>') else { break };
        if p_xml.as_bytes().get(rs + gt_rel.saturating_sub(1)) == Some(&b'/') {
            pos = rs + gt_rel + 1;
            continue;
        }
        let Some(re_rel) = p_xml[rs..].find("</w:r>") else { break };
        let run_xml = &p_xml[rs..rs + re_rel + 6];
        let link_url = link_spans.iter().find(|(s, e, _)| rs >= *s && rs <= *e).map(|(_, _, u)| u.clone());
        pos = rs + re_rel + 6;

        if run_xml.contains("<a:blip") {
            if let Some(rid) = find_tag_attr(run_xml, "<a:blip", "r:embed") {
                if let Some(media_id) = register_docx_media(rid, ctx) {
                    let (w_px, h_px) = parse_drawing_extent_px(run_xml);
                    images.push(WorkspaceWordBlock::Image {
                        media_id,
                        width_px: w_px,
                        height_px: h_px,
                        align,
                    });
                }
            }
        }

        let txt = extract_plain_xml_text(run_xml);
        if txt.is_empty() {
            continue;
        }
        let rpr = slice_between(run_xml, "<w:rPr", "</w:rPr>");
        let bold = rpr.and_then(|r| docx_toggle_state(r, "w:b")).unwrap_or(st_def.bold);
        let italic = rpr.and_then(|r| docx_toggle_state(r, "w:i")).unwrap_or(st_def.italic);
        let underline = rpr
            .and_then(|r| find_exact_open_tag(r, 0, "<w:u").and_then(|s| r[s..].find('>').map(|g| &r[s..s + g])))
            .is_some_and(|tag| !matches!(xml_attr(tag, "w:val"), Some(v) if v.eq_ignore_ascii_case("none")));
        let strikethrough = rpr.map(|r| has_docx_toggle(r, "w:strike")).unwrap_or(false);
        let code = rpr.is_some_and(|r| {
            let l = r.to_ascii_lowercase();
            l.contains("consolas") || l.contains("courier") || l.contains("menlo") || l.contains("mono")
        });
        let font_size_x10 = rpr
            .and_then(|r| find_tag_attr(r, "<w:sz", "w:val"))
            .and_then(|v| v.parse::<u16>().ok())
            .map(|hp| hp.saturating_mul(5))
            .unwrap_or(st_def.font_size_x10);
        let color_rgb = rpr.and_then(|r| find_tag_attr(r, "<w:color", "w:val")).and_then(parse_hex_rgb).or(st_def.color_rgb);
        let bg_rgb = rpr.and_then(|r| {
            find_tag_attr(r, "<w:highlight", "w:val")
                .and_then(named_highlight_rgb)
                .or_else(|| find_tag_attr(r, "<w:shd", "w:fill").and_then(parse_hex_rgb))
        });

        runs.push(WorkspaceTextRun {
            text: txt,
            bold,
            italic,
            underline: underline || link_url.is_some(),
            strikethrough,
            code,
            font_size_x10,
            color_rgb: color_rgb.or_else(|| link_url.as_ref().map(|_| 0x0969DA)),
            bg_rgb,
            link_url,
        });
    }
    (runs, images)
}

fn register_docx_media(rid: &str, ctx: &mut DocxParseCtx) -> Option<String>
{
    if let Some(existing) = ctx.media_map.get(rid) {
        return Some(existing.clone());
    }
    let rel_target = ctx.rels.get(rid)?;
    let norm = rel_target.trim_start_matches('/').trim_start_matches("./");
    let zip_key = if norm.starts_with("word/") { norm.to_owned() } else { format!("word/{norm}") };
    let data = ctx.entries.get(&zip_key)?;
    if data.is_empty() || ctx.media.len() >= 24 {
        return None;
    }
    let media_id = format!("m-{}", ctx.media.len() + 1);
    ctx.media.push(WorkspaceDocMedia {
        id: media_id.clone(),
        mime_type: media_mime_for_path(&zip_key).into(),
        base64_data: base64::engine::general_purpose::STANDARD.encode(data),
    });
    ctx.media_map.insert(rid.to_owned(), media_id.clone());
    Some(media_id)
}

fn parse_drawing_extent_px(xml: &str) -> (u16, u16)
{
    if let Some(pos) = xml.find("<wp:extent").or_else(|| xml.find("<a:ext ")) {
        if let Some(gt) = xml[pos..].find('>') {
            let tag = &xml[pos..pos + gt];
            let cx = xml_attr(tag, "cx").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
            let cy = xml_attr(tag, "cy").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
            if cx > 0 && cy > 0 {
                let w = (cx / 9525).clamp(48, 680) as u16;
                let h = (cy / 9525).clamp(32, 680) as u16;
                return (w, h);
            }
        }
    }
    (420, 260)
}

fn parse_docx_table_rich(tbl_xml: &str, ctx: &mut DocxParseCtx) -> Option<WorkspaceWordBlock>
{
    let mut col_raw: Vec<u32> = Vec::new();
    if let Some(grid) = slice_between(tbl_xml, "<w:tblGrid", "</w:tblGrid>") {
        let mut r = grid;
        while let Some(pos) = r.find("<w:gridCol") {
            r = &r[pos..];
            let Some(gt) = r.find('>') else { break };
            if let Some(w) = xml_attr(&r[..gt], "w:w").and_then(|v| v.parse::<u32>().ok()) {
                col_raw.push(w.max(200));
            }
            r = &r[gt + 1..];
        }
    }
    let total_w: u32 = col_raw.iter().sum::<u32>().max(1);
    let col_weights: Vec<u16> = col_raw.iter().map(|w| ((u64::from(*w) * 1000) / u64::from(total_w)).clamp(40, 1000) as u16).collect();

    let mut rows = Vec::new();
    let mut rest = tbl_xml;
    while let Some(rs) = find_exact_open_tag(rest, 0, "<w:tr") {
        rest = &rest[rs..];
        let Some(gt) = rest.find('>') else { break };
        if rest.as_bytes().get(gt.saturating_sub(1)) == Some(&b'/') {
            rest = &rest[gt + 1..];
            continue;
        }
        let Some(re) = find_closing_tag(rest, "<w:tr", "</w:tr>") else { break };
        let row_xml = &rest[..re];
        rest = &rest[re + 7..];
        let is_header = rows.is_empty() || row_xml.contains("<w:tblHeader");

        let mut cells = Vec::new();
        let mut cr = row_xml;
        while let Some(cs) = find_exact_open_tag(cr, 0, "<w:tc") {
            cr = &cr[cs..];
            let Some(cgt) = cr.find('>') else { break };
            if cr.as_bytes().get(cgt.saturating_sub(1)) == Some(&b'/') {
                cr = &cr[cgt + 1..];
                continue;
            }
            let Some(ce) = find_closing_tag(cr, "<w:tc", "</w:tc>") else { break };
            let tc_xml = &cr[..ce];
            cr = &cr[ce + 7..];
            let tcpr = slice_between(tc_xml, "<w:tcPr", "</w:tcPr>");
            let col_span = tcpr
                .and_then(|t| find_tag_attr(t, "<w:gridSpan", "w:val"))
                .and_then(|v| v.parse::<u16>().ok())
                .unwrap_or(1)
                .clamp(1, 16);
            let bg_rgb = tcpr.and_then(|t| find_tag_attr(t, "<w:shd", "w:fill")).and_then(parse_hex_rgb);

            let mut paragraphs = Vec::new();
            let mut align = WorkspaceTextAlign::Left;
            let mut pr = tc_xml;
            while let Some(ps) = find_exact_open_tag(pr, 0, "<w:p") {
                pr = &pr[ps..];
                let Some(pgt) = pr.find('>') else { break };
                if pr.as_bytes().get(pgt.saturating_sub(1)) == Some(&b'/') {
                    pr = &pr[pgt + 1..];
                    continue;
                }
                let Some(pe) = pr.find("</w:p>") else { break };
                let p_chunk = &pr[..pe + 6];
                pr = &pr[pe + 6..];
                if let Some(jc) = find_tag_attr(p_chunk, "<w:jc", "w:val") {
                    align = parse_jc(jc);
                }
                let (runs, _) = extract_paragraph_runs_and_images(p_chunk, &StyleDefaults::default(), ctx, align);
                if !runs.is_empty() {
                    paragraphs.push(runs);
                }
            }
            cells.push(WorkspaceWordTableCell {
                col_span,
                bg_rgb,
                align,
                is_header,
                paragraphs,
            });
        }
        if !cells.is_empty() {
            rows.push(WorkspaceWordTableRow { is_header, cells });
        }
        if rows.len() >= 180 {
            break;
        }
    }
    (!rows.is_empty()).then_some(WorkspaceWordBlock::Table { rows, col_weights })
}
