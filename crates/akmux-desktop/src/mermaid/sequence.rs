//! Pure-Rust Mermaid `sequenceDiagram` parser and modern SVG renderer (`#24`).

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

    let pad_x = 38.0f32;
    let pad_y = 26.0f32;
    let box_h = 38.0f32;
    let col_gap = 172.0f32;
    let row_h = 48.0f32;

    let box_widths: Vec<f32> = participants.iter().map(|p| (measure_text_px(&p.label, 13.0) + 34.0).clamp(92.0, 184.0)).collect();
    let mut xs = Vec::with_capacity(participants.len());
    let mut cur_x = pad_x;
    for (i, &bw) in box_widths.iter().enumerate() {
        let cx = if i == 0 { cur_x + bw * 0.5 } else { cur_x };
        xs.push(cx);
        cur_x = cx + col_gap.max(bw + 44.0);
    }

    let total_w = xs.last().copied().unwrap_or(120.0) + box_widths.last().copied().unwrap_or(92.0) * 0.5 + pad_x;
    let top_y = pad_y;
    let lifeline_start = top_y + box_h;
    let lifeline_end = lifeline_start + 26.0 + (events.len().max(1) as f32) * row_h + 18.0;
    let total_h = lifeline_end + box_h + pad_y;

    let accents = [theme.accent_stroke, theme.start_stroke, theme.cylinder_stroke, theme.decision_stroke];
    let mut svg = svg_header(total_w, total_h, theme);

    for (i, p) in participants.iter().enumerate() {
        let cx = xs[i];
        let bw = box_widths[i];
        let accent = accents[i % accents.len()];
        svg.push_str(&format!(
            r#"<line x1="{cx:.1}" y1="{lifeline_start:.1}" x2="{cx:.1}" y2="{lifeline_end:.1}" stroke="{stroke}" stroke-dasharray="5 5" stroke-width="1.3" opacity="0.8"/>"#,
            stroke = theme.node_stroke
        ));
        svg.push('\n');
        for by in [top_y, lifeline_end] {
            let x = cx - bw * 0.5;
            svg.push_str(&format!(
                r#"<rect x="{x:.1}" y="{sy:.1}" width="{bw:.1}" height="{box_h:.1}" rx="9" fill="{sh}" opacity="{op}"/>
<rect x="{x:.1}" y="{by:.1}" width="{bw:.1}" height="{box_h:.1}" rx="9" fill="{fill}" stroke="{stroke}" stroke-width="1.4"/>
<rect x="{ax:.1}" y="{by:.1}" width="{aw:.1}" height="3" rx="1.5" fill="{accent}"/>
<text x="{cx:.1}" y="{ty:.1}" text-anchor="middle" font-weight="600">{lbl}</text>
"#,
                sy = by + 2.2,
                sh = theme.shadow_fill,
                op = theme.shadow_opacity,
                fill = theme.node_fill,
                stroke = theme.node_stroke,
                ax = x + 10.0,
                aw = (bw - 20.0).max(20.0),
                ty = by + box_h * 0.5 + 5.0,
                lbl = escape_xml(&p.label),
            ));
        }
    }

    for (ei, ev) in events.iter().enumerate() {
        let y = lifeline_start + 32.0 + (ei as f32) * row_h;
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
                let (stroke, marker) = if *open_head {
                    (theme.edge, "url(#arrow-open)")
                } else if *dashed {
                    (theme.edge, "url(#arrow)")
                } else {
                    (theme.edge_accent, "url(#arrow-accent)")
                };
                if from == to {
                    svg.push_str(&format!(
                        r#"<path d="M {x1:.1} {y:.1} C {c1:.1} {y:.1}, {c1:.1} {y2:.1}, {x1:.1} {y2:.1}" fill="none" stroke="{stroke}" stroke-width="1.6" stroke-linecap="round"{dash} marker-end="{marker}"/>"#,
                        c1 = x1 + 48.0,
                        y2 = y + 22.0,
                    ));
                    if !text.is_empty() {
                        let lw = measure_text_px(text, 11.5) + 14.0;
                        svg.push_str(&format!(
                            r#"<rect x="{rx:.1}" y="{ry:.1}" width="{lw:.1}" height="19" rx="6" fill="{lbg}" stroke="{lstr}" stroke-width="1"/>
<text x="{tx:.1}" y="{ty:.1}" font-size="11.5">{lbl}</text>"#,
                            rx = x1 + 8.0,
                            ry = y - 21.0,
                            lbg = theme.label_bg,
                            lstr = theme.label_stroke,
                            tx = x1 + 15.0,
                            ty = y - 7.8,
                            lbl = escape_xml(text),
                        ));
                    }
                } else {
                    svg.push_str(&format!(
                        r#"<line x1="{x1:.1}" y1="{y:.1}" x2="{x2:.1}" y2="{y:.1}" stroke="{stroke}" stroke-width="1.6" stroke-linecap="round"{dash} marker-end="{marker}"/>"#,
                    ));
                    if !text.is_empty() {
                        let mx = (x1 + x2) * 0.5;
                        let lw = measure_text_px(text, 11.5) + 16.0;
                        svg.push_str(&format!(
                            r#"<rect x="{rx:.1}" y="{ry:.1}" width="{lw:.1}" height="19" rx="6" fill="{lbg}" stroke="{lstr}" stroke-width="1"/>
<text x="{mx:.1}" y="{ty:.1}" text-anchor="middle" font-size="11.5" font-weight="500">{lbl}</text>"#,
                            rx = mx - lw * 0.5,
                            ry = y - 23.0,
                            lbg = theme.label_bg,
                            lstr = theme.label_stroke,
                            ty = y - 9.8,
                            lbl = escape_xml(text),
                        ));
                    }
                }
                svg.push('\n');
            }
            SeqEvent::Note { span: (a, b), text } => {
                let nw = ((xs[*b] - xs[*a]) + 116.0).max(measure_text_px(text, 12.0) + 28.0);
                let cx = (xs[*a] + xs[*b]) * 0.5;
                let rx = cx - nw * 0.5;
                let ry = y - 15.0;
                svg.push_str(&format!(
                    r#"<rect x="{rx:.1}" y="{ry:.1}" width="{nw:.1}" height="28" rx="7" fill="{fill}" stroke="{stroke}" stroke-width="1.3"/>
<rect x="{rx:.1}" y="{ry:.1}" width="3.5" height="28" rx="1.5" fill="{stroke}"/>
<text x="{cx:.1}" y="{ty:.1}" text-anchor="middle" font-size="12" font-weight="500">{lbl}</text>
"#,
                    fill = theme.note_fill,
                    stroke = theme.note_stroke,
                    ty = y + 3.0,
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
