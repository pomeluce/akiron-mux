//! Pure-Rust positioned OOXML PPTX structured slide parser (`#43`):
//! Preserves real 16:9 / 4:3 aspect ratio (`<p:sldSz>`), theme color scheme (`ppt/theme/theme1.xml`),
//! slide background colors, exact normalized shape/image/table coordinates `(x_bp, y_bp, w_bp, h_bp)`,
//! styled text runs (font size, bold, italic, color, alignment, bullet levels), embedded images
//! (`ppt/media/*`), styled slide tables, and presenter notes (`ppt/notesSlides/*`).

use std::collections::HashMap;

use akmux_protocol::*;
use base64::Engine;

use super::docx_styles::{find_tag_attr, slice_between};
use super::zip_office::{extract_plain_xml_text, find_closing_tag, find_exact_open_tag, media_mime_for_path, parse_hex_rgb, parse_rels_xml, read_zip_entries_filtered, xml_attr};

pub(super) fn parse_pptx_structured(bytes: &[u8]) -> Option<WorkspacePresentationDoc>
{
    let entries = read_zip_entries_filtered(bytes, true)?;
    let (sld_w, sld_h) = parse_slide_dimensions(entries.get("ppt/presentation.xml"));
    let theme = parse_theme_colors(entries.get("ppt/theme/theme1.xml"));

    let mut slide_entries: Vec<(u32, String, &Vec<u8>)> = entries
        .iter()
        .filter_map(|(name, data)| {
            let num: u32 = name.strip_prefix("ppt/slides/slide")?.strip_suffix(".xml")?.parse().ok()?;
            Some((num, name.clone(), data))
        })
        .collect();
    slide_entries.sort_by_key(|(n, _, _)| *n);
    if slide_entries.is_empty() {
        return None;
    }

    let mut media: Vec<WorkspaceDocMedia> = Vec::new();
    let mut media_by_zip_key: HashMap<String, String> = HashMap::new();
    let mut slides = Vec::new();

    for (num, _path, data) in slide_entries.into_iter().take(48) {
        let xml = String::from_utf8_lossy(data);
        let rels_key = format!("ppt/slides/_rels/slide{num}.xml.rels");
        let rels = parse_rels_xml(entries.get(&rels_key));
        let notes = parse_slide_notes(&entries, &rels, num);
        let bg_rgb = parse_slide_bg_color(&xml, &theme);

        let mut elements = Vec::new();
        // 1. Text & shape boxes (`<p:sp>`)
        let mut rest = xml.as_ref();
        while let Some(sp_s) = find_exact_open_tag(rest, 0, "<p:sp") {
            rest = &rest[sp_s..];
            let Some(sp_e) = find_closing_tag(rest, "<p:sp", "</p:sp>") else { break };
            let sp = &rest[..sp_e + 7];
            rest = &rest[sp_e + 7..];
            if let Some(el) = parse_shape_element(sp, sld_w, sld_h, &theme) {
                elements.push(el);
            }
        }

        // 2. Positioned images (`<p:pic>`)
        let mut rest = xml.as_ref();
        while let Some(pic_s) = find_exact_open_tag(rest, 0, "<p:pic") {
            rest = &rest[pic_s..];
            let Some(pic_e) = find_closing_tag(rest, "<p:pic", "</p:pic>") else { break };
            let pic = &rest[..pic_e + 8];
            rest = &rest[pic_e + 8..];
            if let Some(rid) = find_tag_attr(pic, "<a:blip", "r:embed") {
                if let Some(target) = rels.get(rid) {
                    let zip_key = resolve_ppt_media_key(target);
                    if let Some(mid) = register_slide_media(&zip_key, &entries, &mut media, &mut media_by_zip_key) {
                        let (x_bp, y_bp, w_bp, h_bp) = parse_xfrm_bp(pic, sld_w, sld_h).unwrap_or((1000, 1800, 8000, 6200));
                        elements.push(WorkspaceSlideElement::Image {
                            x_bp,
                            y_bp,
                            w_bp,
                            h_bp,
                            media_id: mid,
                        });
                    }
                }
            }
        }

        // 3. Positioned tables (`<p:graphicFrame>` containing `<a:tbl>`)
        let mut rest = xml.as_ref();
        while let Some(gf_s) = rest.find("<p:graphicFrame") {
            rest = &rest[gf_s..];
            let Some(gf_e) = rest.find("</p:graphicFrame>") else { break };
            let gf = &rest[..gf_e + 17];
            rest = &rest[gf_e + 17..];
            if let Some(tbl_xml) = slice_between(gf, "<a:tbl", "</a:tbl>") {
                let rows = parse_ppt_table_rows(tbl_xml, &theme);
                if !rows.is_empty() {
                    let (x_bp, y_bp, w_bp, h_bp) = parse_xfrm_bp(gf, sld_w, sld_h).unwrap_or((600, 2200, 8800, 6200));
                    elements.push(WorkspaceSlideElement::Table { x_bp, y_bp, w_bp, h_bp, rows });
                }
            }
        }

        slides.push(WorkspaceSlide {
            slide_number: num,
            bg_rgb,
            elements,
            notes,
        });
    }

    let (w_u, h_u) = if sld_w > 0 && sld_h > 0 {
        ((sld_w / 10_000).max(400) as u32, (sld_h / 10_000).max(300) as u32)
    } else {
        (1600, 900)
    };
    Some(WorkspacePresentationDoc {
        width_units: w_u,
        height_units: h_u,
        slides,
        media,
    })
}

fn parse_slide_dimensions(bytes: Option<&Vec<u8>>) -> (u64, u64)
{
    if let Some(b) = bytes {
        let xml = String::from_utf8_lossy(b);
        if let Some(pos) = xml.find("<p:sldSz") {
            if let Some(gt) = xml[pos..].find('>') {
                let tag = &xml[pos..pos + gt];
                let cx = xml_attr(tag, "cx").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
                let cy = xml_attr(tag, "cy").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
                if cx > 0 && cy > 0 {
                    return (cx, cy);
                }
            }
        }
    }
    // Standard 16:9 widescreen PowerPoint dimensions (12192000 x 6858000 EMUs)
    (12_192_000, 6_858_000)
}

fn parse_theme_colors(bytes: Option<&Vec<u8>>) -> HashMap<String, u32>
{
    let mut map = HashMap::from([
        ("dk1".into(), 0x1F2328),
        ("tx1".into(), 0x1F2328),
        ("lt1".into(), 0xFFFFFF),
        ("bg1".into(), 0xFFFFFF),
        ("dk2".into(), 0x44546A),
        ("tx2".into(), 0x44546A),
        ("lt2".into(), 0xE7E6E6),
        ("bg2".into(), 0xF3F4F6),
        ("accent1".into(), 0x2563EB),
        ("accent2".into(), 0xEA580C),
        ("accent3".into(), 0x64748B),
        ("accent4".into(), 0xD97706),
        ("accent5".into(), 0x0284C7),
        ("accent6".into(), 0x16A34A),
    ]);
    let Some(bytes) = bytes else { return map };
    let xml = String::from_utf8_lossy(bytes);
    let Some(scheme) = slice_between(&xml, "<a:clrScheme", "</a:clrScheme>") else {
        return map;
    };
    for key in ["dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6"] {
        let open = format!("<a:{key}>");
        let close = format!("</a:{key}>");
        if let Some(chunk) = slice_between(scheme, &open, &close) {
            if let Some(rgb) = find_tag_attr(chunk, "<a:srgbClr", "val")
                .or_else(|| find_tag_attr(chunk, "<a:sysClr", "lastClr"))
                .and_then(parse_hex_rgb)
            {
                map.insert(key.to_owned(), rgb);
                if key == "dk1" {
                    map.insert("tx1".into(), rgb);
                } else if key == "lt1" {
                    map.insert("bg1".into(), rgb);
                }
            }
        }
    }
    map
}

fn resolve_drawing_color(xml: &str, theme: &HashMap<String, u32>) -> Option<u32>
{
    if let Some(hex) = find_tag_attr(xml, "<a:srgbClr", "val").and_then(parse_hex_rgb) {
        return Some(hex);
    }
    if let Some(scheme) = find_tag_attr(xml, "<a:schemeClr", "val") {
        return theme.get(scheme).copied();
    }
    None
}

fn parse_slide_bg_color(xml: &str, theme: &HashMap<String, u32>) -> Option<u32>
{
    let bg = slice_between(xml, "<p:bg", "</p:bg>")?;
    let fill = slice_between(bg, "<a:solidFill", "</a:solidFill>").or_else(|| slice_between(bg, "<p:bgRef", "</p:bgRef>"))?;
    resolve_drawing_color(fill, theme)
}

fn parse_xfrm_bp(xml: &str, sld_w: u64, sld_h: u64) -> Option<(u16, u16, u16, u16)>
{
    let xfrm = slice_between(xml, "<a:xfrm", "</a:xfrm>").or_else(|| slice_between(xml, "<p:xfrm", "</p:xfrm>"))?;
    let x = find_tag_attr(xfrm, "<a:off", "x")?.parse::<i64>().ok()?.max(0) as u64;
    let y = find_tag_attr(xfrm, "<a:off", "y")?.parse::<i64>().ok()?.max(0) as u64;
    let cx = find_tag_attr(xfrm, "<a:ext", "cx")?.parse::<u64>().ok()?;
    let cy = find_tag_attr(xfrm, "<a:ext", "cy")?.parse::<u64>().ok()?;
    if cx == 0 || cy == 0 {
        return None;
    }
    let to_bp = |v: u64, dim: u64| ((v.saturating_mul(10_000)) / dim.max(1)).min(10_000) as u16;
    Some((to_bp(x, sld_w), to_bp(y, sld_h), to_bp(cx, sld_w).max(300), to_bp(cy, sld_h).max(250)))
}

fn parse_shape_element(sp: &str, sld_w: u64, sld_h: u64, theme: &HashMap<String, u32>) -> Option<WorkspaceSlideElement>
{
    let is_title = sp.contains("type=\"title\"") || sp.contains("type=\"ctrTitle\"");
    let is_subtitle = sp.contains("type=\"subTitle\"");
    let sppr = slice_between(sp, "<p:spPr", "</p:spPr>");
    let bg_rgb = sppr
        .and_then(|s| slice_between(s, "<a:solidFill", "</a:solidFill>"))
        .and_then(|f| resolve_drawing_color(f, theme));
    let border_rgb = sppr
        .and_then(|s| slice_between(s, "<a:ln", "</a:ln>"))
        .and_then(|l| slice_between(l, "<a:solidFill", "</a:solidFill>"))
        .and_then(|f| resolve_drawing_color(f, theme));

    let mut paragraphs = Vec::new();
    let mut pr = sp;
    while let Some(ps) = find_exact_open_tag(pr, 0, "<a:p") {
        pr = &pr[ps..];
        let Some(pe) = pr.find("</a:p>") else { break };
        let p_xml = &pr[..pe + 6];
        pr = &pr[pe + 6..];

        let ppr = slice_between(p_xml, "<a:pPr", "</a:pPr>").or_else(|| {
            let s = p_xml.find("<a:pPr")?;
            let g = p_xml[s..].find('>')?;
            Some(&p_xml[s..s + g + 1])
        });
        let ppr_open = ppr.map(open_tag_slice);
        let align = match ppr_open.and_then(|p| xml_attr(p, "algn")).unwrap_or("") {
            "ctr" => WorkspaceTextAlign::Center,
            "r" => WorkspaceTextAlign::Right,
            "just" => WorkspaceTextAlign::Justify,
            _ if is_title && sp.contains("ctrTitle") => WorkspaceTextAlign::Center,
            _ => WorkspaceTextAlign::Left,
        };
        let level = ppr_open.and_then(|p| xml_attr(p, "lvl")).and_then(|v| v.parse::<u8>().ok()).unwrap_or(0).min(4);
        let no_bullet = ppr.is_some_and(|p| p.contains("<a:buNone"));
        let has_bullet = !is_title && !is_subtitle && !no_bullet && (ppr.is_some_and(|p| p.contains("<a:buChar") || p.contains("<a:buAutoNum")) || level > 0);

        let runs = parse_drawing_runs(p_xml, is_title, theme);
        if !runs.is_empty() {
            paragraphs.push(WorkspaceSlideParagraph {
                align,
                bullet: has_bullet,
                level,
                runs,
            });
        }
    }

    if paragraphs.is_empty() && bg_rgb.is_none() {
        return None;
    }
    let fallback_pos = if is_title {
        (600, 650, 8800, 1500)
    } else if is_subtitle {
        (600, 2300, 8800, 1200)
    } else {
        (600, 2400, 8800, 6400)
    };
    let (x_bp, y_bp, w_bp, h_bp) = parse_xfrm_bp(sp, sld_w, sld_h).unwrap_or(fallback_pos);

    Some(WorkspaceSlideElement::TextBox {
        x_bp,
        y_bp,
        w_bp,
        h_bp,
        bg_rgb,
        border_rgb,
        is_title,
        paragraphs,
    })
}

fn parse_drawing_runs(p_xml: &str, is_title: bool, theme: &HashMap<String, u32>) -> Vec<WorkspaceTextRun>
{
    let mut runs = Vec::new();
    let mut rr = p_xml;
    while let Some(rs) = find_exact_open_tag(rr, 0, "<a:r") {
        rr = &rr[rs..];
        let Some(re) = rr.find("</a:r>") else { break };
        let run = &rr[..re + 6];
        rr = &rr[re + 6..];
        let text = extract_plain_xml_text(run);
        if text.is_empty() {
            continue;
        }
        let rpr = slice_between(run, "<a:rPr", "</a:rPr>").or_else(|| {
            let s = run.find("<a:rPr")?;
            let g = run[s..].find('>')?;
            Some(&run[s..s + g + 1])
        });
        let rpr_open = rpr.map(open_tag_slice);
        let bold = rpr_open
            .and_then(|r| xml_attr(r, "b"))
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(is_title);
        let italic = rpr_open.and_then(|r| xml_attr(r, "i")).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        let underline = rpr_open.and_then(|r| xml_attr(r, "u")).is_some_and(|v| v != "none");
        let strikethrough = rpr_open.and_then(|r| xml_attr(r, "strike")).is_some_and(|v| v != "noStrike");
        // DrawingML `sz` is hundredths of a point (e.g. `2400` = 24.0pt -> `240` in pt×10).
        let font_size_x10 = rpr_open
            .and_then(|r| xml_attr(r, "sz"))
            .and_then(|v| v.parse::<u32>().ok())
            .map(|c| (c / 10).clamp(80, 720) as u16)
            .unwrap_or(if is_title { 280 } else { 150 });
        let color_rgb = rpr
            .and_then(|r| slice_between(r, "<a:solidFill", "</a:solidFill>"))
            .and_then(|f| resolve_drawing_color(f, theme));
        runs.push(WorkspaceTextRun {
            text,
            bold,
            italic,
            underline,
            strikethrough,
            code: false,
            font_size_x10,
            color_rgb,
            bg_rgb: None,
            link_url: None,
        });
    }
    runs
}

fn parse_ppt_table_rows(tbl_xml: &str, theme: &HashMap<String, u32>) -> Vec<WorkspaceWordTableRow>
{
    let mut rows = Vec::new();
    let mut rr = tbl_xml;
    while let Some(rs) = rr.find("<a:tr") {
        rr = &rr[rs..];
        let Some(re) = rr.find("</a:tr>") else { break };
        let r_xml = &rr[..re];
        rr = &rr[re + 7..];
        let is_header = rows.is_empty();
        let mut cells = Vec::new();
        let mut cr = r_xml;
        while let Some(cs) = cr.find("<a:tc") {
            cr = &cr[cs..];
            let Some(ce) = cr.find("</a:tc>") else { break };
            let tc = &cr[..ce];
            cr = &cr[ce + 7..];
            let bg_rgb = slice_between(tc, "<a:tcPr", "</a:tcPr>")
                .and_then(|p| slice_between(p, "<a:solidFill", "</a:solidFill>"))
                .and_then(|f| resolve_drawing_color(f, theme));
            let runs = parse_drawing_runs(tc, is_header, theme);
            let paragraphs = if runs.is_empty() { Vec::new() } else { vec![runs] };
            cells.push(WorkspaceWordTableCell {
                col_span: 1,
                bg_rgb,
                align: WorkspaceTextAlign::Left,
                is_header,
                paragraphs,
            });
        }
        if !cells.is_empty() {
            rows.push(WorkspaceWordTableRow { is_header, cells });
        }
    }
    rows
}

fn open_tag_slice(elem: &str) -> &str
{
    elem.find('>').map(|g| &elem[..g]).unwrap_or(elem)
}

fn resolve_ppt_media_key(target: &str) -> String
{
    let clean = target.trim_start_matches("../").trim_start_matches('/');
    if clean.starts_with("ppt/") {
        clean.to_owned()
    } else {
        format!("ppt/{clean}")
    }
}

fn register_slide_media(zip_key: &str, entries: &HashMap<String, Vec<u8>>, media: &mut Vec<WorkspaceDocMedia>, cache: &mut HashMap<String, String>) -> Option<String>
{
    if let Some(id) = cache.get(zip_key) {
        return Some(id.clone());
    }
    let data = entries.get(zip_key)?;
    if data.is_empty() || media.len() >= 32 {
        return None;
    }
    let id = format!("sm-{}", media.len() + 1);
    media.push(WorkspaceDocMedia {
        id: id.clone(),
        mime_type: media_mime_for_path(zip_key).into(),
        base64_data: base64::engine::general_purpose::STANDARD.encode(data),
    });
    cache.insert(zip_key.to_owned(), id.clone());
    Some(id)
}

fn parse_slide_notes(entries: &HashMap<String, Vec<u8>>, rels: &HashMap<String, String>, num: u32) -> Option<String>
{
    let target_key = rels
        .values()
        .find(|v| v.contains("notesSlides/"))
        .map(|v| resolve_ppt_media_key(v))
        .unwrap_or_else(|| format!("ppt/notesSlides/notesSlide{num}.xml"));
    let data = entries.get(&target_key)?;
    let xml = String::from_utf8_lossy(data);
    let txt = extract_plain_xml_text(&xml).split_whitespace().collect::<Vec<_>>().join(" ");
    (!txt.is_empty()).then_some(txt)
}
