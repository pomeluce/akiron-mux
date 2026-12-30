//! Pure-Rust Mermaid `sequenceDiagram` parser and SVG renderer.

use std::collections::HashMap;

use super::{escape_xml, measure_text_px, svg_header, MermaidSvgResult, SvgTheme};

struct Participant
{
    label: String,
}

enum SeqEvent
{
    Message
    {
        from: usize,
        to: usize,
        text: String,
        dashed: bool,
        open_head: bool,
    },
    Note
    {
        span: (usize, usize), text: String
    },
}

pub(super) fn render_sequence(src: &str, theme: SvgTheme) -> Option<MermaidSvgResult>
{
    let mut participants: Vec<Participant> = Vec::new();
    let mut part_idx: HashMap<String, usize> = HashMap::new();
    let mut events: Vec<SeqEvent> = Vec::new();

    let ensure_part = |id: &str, label: Option<&str>, participants: &mut Vec<Participant>, part_idx: &mut HashMap<String, usize>| -> usize {
        if let Some(&i) = part_idx.get(id) {
            if let Some(l) = label {
                participants[i].label = l.to_owned();
            }
            i
        } else {
            let i = participants.len();
            part_idx.insert(id.to_owned(), i);
            participants.push(Participant {
                label: label.unwrap_or(id).to_owned(),
            });
            i
        }
    };

    for raw in src.lines().skip(1) {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("autonumber") || line.starts_with("activate ") || line.starts_with("deactivate ") {
            continue;
        }
        if let Some(rest) = line.strip_prefix("participant ").or_else(|| line.strip_prefix("actor ")) {
            if let Some((id, alias)) = rest.split_once(" as ") {
                ensure_part(id.trim(), Some(alias.trim()), &mut participants, &mut part_idx);
            } else {
                ensure_part(rest.trim(), None, &mut participants, &mut part_idx);
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("Note ").or_else(|| line.strip_prefix("note ")) {
            if let Some((loc, text)) = rest.split_once(':') {
                let loc_l = loc.trim();
                let target_str = loc_l
                    .strip_prefix("over ")
                    .or_else(|| loc_l.strip_prefix("right of "))
                    .or_else(|| loc_l.strip_prefix("left of "))
                    .unwrap_or(loc_l);
                let targets: Vec<&str> = target_str.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
                if let Some(&first) = targets.first() {
                    let a = ensure_part(first, None, &mut participants, &mut part_idx);
                    let b = targets.get(1).map(|&second| ensure_part(second, None, &mut participants, &mut part_idx)).unwrap_or(a);
                    events.push(SeqEvent::Note {
                        span: (a.min(b), a.max(b)),
                        text: text.trim().to_owned(),
                    });
                }
            }
            continue;
        }

        let arrows: &[(&str, bool, bool)] = &[
            ("-->>", true, false),
            ("->>", false, false),
            ("-->", true, true),
            ("->", false, true),
            ("--x", true, true),
            ("-x", false, true),
        ];
        for &(op, dashed, open_head) in arrows {
            if let Some(pos) = line.find(op) {
                let lhs = line[..pos].trim();
                let rhs_all = &line[pos + op.len()..];
                let (rhs, msg) = rhs_all.split_once(':').unwrap_or((rhs_all, ""));
                let rhs_id = rhs.trim().trim_start_matches(['+', '-']);
                let lhs_id = lhs.trim_end_matches(['+', '-']);
                if !lhs_id.is_empty() && !rhs_id.is_empty() {
                    let from = ensure_part(lhs_id, None, &mut participants, &mut part_idx);
                    let to = ensure_part(rhs_id, None, &mut participants, &mut part_idx);
                    events.push(SeqEvent::Message {
                        from,
                        to,
                        text: msg.trim().to_owned(),
                        dashed,
                        open_head,
                    });
                }
                break;
            }
        }
    }

    if participants.is_empty() {
        return None;
    }

    let pad_x = 32.0f32;
    let pad_y = 22.0f32;
    let box_h = 34.0f32;
    let col_gap = 156.0f32;
    let row_h = 44.0f32;

    let box_widths: Vec<f32> = participants.iter().map(|p| (measure_text_px(&p.label, 13.0) + 28.0).clamp(84.0, 170.0)).collect();
    let mut xs = Vec::with_capacity(participants.len());
    let mut cur_x = pad_x;
    for (i, &bw) in box_widths.iter().enumerate() {
        let cx = if i == 0 { cur_x + bw * 0.5 } else { cur_x };
        xs.push(cx);
        cur_x = cx + col_gap.max(bw + 36.0);
    }

    let total_w = xs.last().copied().unwrap_or(100.0) + box_widths.last().copied().unwrap_or(84.0) * 0.5 + pad_x;
    let top_y = pad_y;
    let lifeline_start = top_y + box_h;
    let lifeline_end = lifeline_start + 22.0 + (events.len().max(1) as f32) * row_h + 16.0;
    let total_h = lifeline_end + box_h + pad_y;

    let mut svg = svg_header(total_w, total_h, theme);

    // Lifelines & participant header/footer boxes
    for (i, p) in participants.iter().enumerate() {
        let cx = xs[i];
        let bw = box_widths[i];
        svg.push_str(&format!(
            r#"<line x1="{cx:.1}" y1="{lifeline_start:.1}" x2="{cx:.1}" y2="{lifeline_end:.1}" stroke="{stroke}" stroke-dasharray="4 4" stroke-width="1.2"/>"#,
            stroke = theme.node_stroke
        ));
        svg.push('\n');
        for by in [top_y, lifeline_end] {
            svg.push_str(&format!(
                r#"<rect x="{x:.1}" y="{by:.1}" width="{bw:.1}" height="{box_h:.1}" rx="6" fill="{fill}" stroke="{stroke}" stroke-width="1.4"/>
<text x="{cx:.1}" y="{ty:.1}" text-anchor="middle" font-weight="600">{lbl}</text>
"#,
                x = cx - bw * 0.5,
                fill = theme.node_fill,
                stroke = theme.node_stroke,
                ty = by + box_h * 0.5 + 4.5,
                lbl = escape_xml(&p.label),
            ));
        }
    }

    // Events
    for (ei, ev) in events.iter().enumerate() {
        let y = lifeline_start + 28.0 + (ei as f32) * row_h;
        match ev {
            SeqEvent::Message {
                from,
                to,
                text,
                dashed,
                open_head,
            } => {
                let x1 = xs[*from];
                let x2 = xs[*to];
                let dash = if *dashed { r#" stroke-dasharray="5 4""# } else { "" };
                let marker = if *open_head { "url(#arrow-open)" } else { "url(#arrow)" };
                if from == to {
                    svg.push_str(&format!(
                        r#"<path d="M {x1:.1} {y:.1} C {c1:.1} {y:.1}, {c1:.1} {y2:.1}, {x1:.1} {y2:.1}" fill="none" stroke="{edge}" stroke-width="1.5"{dash} marker-end="{marker}"/>"#,
                        c1 = x1 + 44.0,
                        y2 = y + 22.0,
                        edge = theme.edge
                    ));
                    svg.push_str(&format!(
                        r#"<text x="{tx:.1}" y="{ty:.1}" font-size="12">{lbl}</text>"#,
                        tx = x1 + 10.0,
                        ty = y - 6.0,
                        lbl = escape_xml(text),
                    ));
                } else {
                    svg.push_str(&format!(
                        r#"<line x1="{x1:.1}" y1="{y:.1}" x2="{x2:.1}" y2="{y:.1}" stroke="{edge}" stroke-width="1.5"{dash} marker-end="{marker}"/>"#,
                        edge = theme.edge
                    ));
                    let mx = (x1 + x2) * 0.5;
                    svg.push_str(&format!(
                        r#"<text x="{mx:.1}" y="{ty:.1}" text-anchor="middle" font-size="12">{lbl}</text>"#,
                        ty = y - 7.0,
                        lbl = escape_xml(text),
                    ));
                }
                svg.push('\n');
            }
            SeqEvent::Note { span: (a, b), text } => {
                let nw = ((xs[*b] - xs[*a]) + 110.0).max(measure_text_px(text, 12.0) + 22.0);
                let cx = (xs[*a] + xs[*b]) * 0.5;
                svg.push_str(&format!(
                    r#"<rect x="{x:.1}" y="{ry:.1}" width="{nw:.1}" height="24" rx="5" fill="{fill}" stroke="{stroke}" stroke-width="1.2"/>
<text x="{cx:.1}" y="{ty:.1}" text-anchor="middle" font-size="12">{lbl}</text>
"#,
                    x = cx - nw * 0.5,
                    ry = y - 14.0,
                    fill = theme.accent_fill,
                    stroke = theme.accent_stroke,
                    ty = y + 2.0,
                    lbl = escape_xml(text),
                ));
            }
        }
    }

    svg.push_str("</g></svg>");
    Some(MermaidSvgResult {
        svg_bytes: svg.into_bytes(),
        width: total_w,
        height: total_h,
        kind_label: "Sequence",
    })
}
