//! Pure-Rust Mermaid `sequenceDiagram` parser and ChatGPT-style SVG renderer (`#24`, `#40`).
//!
//! Supports `participant`/`actor` aliases, `Note`, `alt`/`else`/`opt`/`loop`/`par`/`end`
//! interaction frames, self-messages, and adaptive column widths so labels never collide.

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
        span: (usize, usize),
        text: String,
    },
    BlockStart
    {
        kind: String,
        label: String,
    },
    BlockBranch
    {
        kind: String,
        label: String,
    },
    BlockEnd,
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
        if let Some((kw, rest)) = match_block_start(line) {
            events.push(SeqEvent::BlockStart {
                kind: kw.to_owned(),
                label: rest.to_owned(),
            });
            continue;
        }
        if let Some((kw, rest)) = match_block_branch(line) {
            events.push(SeqEvent::BlockBranch {
                kind: kw.to_owned(),
                label: rest.to_owned(),
            });
            continue;
        }
        if line == "end" {
            events.push(SeqEvent::BlockEnd);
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
    let box_h = 36.0f32;
    let box_widths: Vec<f32> = participants.iter().map(|p| (measure_text_px(&p.label, 13.0) + 32.0).clamp(88.0, 184.0)).collect();

    // Adaptive column gaps driven by adjacent message label widths
    let mut adj_gap = vec![164.0f32; participants.len().saturating_sub(1)];
    for ev in &events {
        if let SeqEvent::Message { from, to, text, .. } = ev {
            if from != to && from.abs_diff(*to) == 1 {
                let gap_idx = (*from).min(*to);
                let needed = measure_text_px(text, 11.5) + 46.0;
                adj_gap[gap_idx] = adj_gap[gap_idx].max(needed.min(280.0));
            }
        }
    }
    let mut xs = Vec::with_capacity(participants.len());
    for i in 0..participants.len() {
        if i == 0 {
            xs.push(pad_x + box_widths[0] * 0.5);
        } else {
            let min_by_boxes = (box_widths[i - 1] + box_widths[i]) * 0.5 + 36.0;
            xs.push(xs[i - 1] + adj_gap[i - 1].max(min_by_boxes));
        }
    }

    let top_y = pad_y;
    let lifeline_start = top_y + box_h;

    // Assign vertical Y coordinates per event so blocks and self-messages have generous rhythm
    let mut ev_ys = Vec::with_capacity(events.len());
    let mut cur_y = lifeline_start + 26.0;
    for ev in &events {
        ev_ys.push(cur_y);
        cur_y += match ev {
            SeqEvent::Message { from, to, .. } if from == to => 58.0,
            SeqEvent::Message { .. } => 46.0,
            SeqEvent::Note { .. } => 44.0,
            SeqEvent::BlockStart { .. } => 30.0,
            SeqEvent::BlockBranch { .. } => 26.0,
            SeqEvent::BlockEnd => 18.0,
        };
    }

    let lifeline_end = (cur_y + 12.0).max(lifeline_start + 64.0);
    let total_w = xs.last().copied().unwrap_or(120.0) + box_widths.last().copied().unwrap_or(88.0) * 0.5 + pad_x + 24.0;
    let total_h = lifeline_end + box_h + pad_y;
    let mut svg = svg_header(total_w, total_h, theme);

    // Layer 1: Interaction frames (`alt` / `opt` / `loop` / `par`)
    let frame_x = (xs[0] - box_widths[0] * 0.5 - 12.0).max(12.0);
    let frame_r = (xs.last().copied().unwrap_or(120.0) + box_widths.last().copied().unwrap_or(88.0) * 0.5 + 12.0).min(total_w - 12.0);
    struct SeqFrameEntry
    {
        start_idx: usize,
        kind: String,
        label: String,
        branches: Vec<(f32, String, String)>,
    }
    let mut stack: Vec<SeqFrameEntry> = Vec::new();
    for (ei, ev) in events.iter().enumerate() {
        match ev {
            SeqEvent::BlockStart { kind, label } => stack.push(SeqFrameEntry {
                start_idx: ei,
                kind: kind.clone(),
                label: label.clone(),
                branches: Vec::new(),
            }),
            SeqEvent::BlockBranch { kind, label } => {
                if let Some(top) = stack.last_mut() {
                    top.branches.push((ev_ys[ei], kind.clone(), label.clone()));
                }
            }
            SeqEvent::BlockEnd => {
                if let Some(SeqFrameEntry { start_idx, kind, label, branches }) = stack.pop() {
                    let y0 = ev_ys[start_idx] - 12.0;
                    let y1 = ev_ys[ei] + 4.0;
                    let fw = (frame_r - frame_x).max(80.0);
                    let fh = (y1 - y0).max(36.0);
                    let tab_w = measure_text_px(&kind, 11.0) + 18.0;
                    svg.push_str(&format!(
                        r#"<rect x="{frame_x:.1}" y="{y0:.1}" width="{fw:.1}" height="{fh:.1}" rx="8" fill="{ff}" stroke="{st}" stroke-width="1.1"/>
<rect x="{frame_x:.1}" y="{y0:.1}" width="{tab_w:.1}" height="20" rx="6" fill="{tf}" stroke="{st}" stroke-width="1"/>
<text x="{kx:.1}" y="{ky:.1}" font-size="11" font-weight="600" fill="{muted}">{kind}</text>
"#,
                        ff = theme.frame_fill,
                        tf = theme.frame_tab_fill,
                        st = theme.group_stroke,
                        kx = frame_x + 9.0,
                        ky = y0 + 13.5,
                        muted = theme.muted,
                        kind = escape_xml(&kind),
                    ));
                    if !label.is_empty() {
                        svg.push_str(&format!(
                            r#"<text x="{lx:.1}" y="{ly:.1}" font-size="11" fill="{muted}">[{lbl}]</text>"#,
                            lx = frame_x + tab_w + 8.0,
                            ly = y0 + 13.5,
                            muted = theme.muted,
                            lbl = escape_xml(&label),
                        ));
                    }
                    for (by, bkw, blbl) in branches {
                        let dy = by - 8.0;
                        svg.push_str(&format!(
                            r#"<line x1="{frame_x:.1}" y1="{dy:.1}" x2="{frame_r:.1}" y2="{dy:.1}" stroke="{st}" stroke-dasharray="4 4" stroke-width="1.1"/>
<text x="{tx:.1}" y="{ty:.1}" font-size="10.5" font-weight="500" fill="{muted}">{bkw}{sep}{blbl}</text>"#,
                            st = theme.group_stroke,
                            tx = frame_x + 10.0,
                            ty = dy + 13.0,
                            muted = theme.muted,
                            bkw = escape_xml(&bkw),
                            sep = if blbl.is_empty() { "" } else { " · " },
                            blbl = escape_xml(&blbl),
                        ));
                    }
                    svg.push('\n');
                }
            }
            _ => {}
        }
    }

    // Layer 2: Lifelines & Participant cards
    for (i, p) in participants.iter().enumerate() {
        let cx = xs[i];
        let bw = box_widths[i];
        let (fill, stroke) = if i == 0 {
            (theme.accent_fill, theme.accent_stroke)
        } else {
            (theme.node_fill, theme.node_stroke)
        };
        svg.push_str(&format!(
            r#"<line x1="{cx:.1}" y1="{lifeline_start:.1}" x2="{cx:.1}" y2="{lifeline_end:.1}" stroke="{st}" stroke-dasharray="4 4" stroke-width="1.2" opacity="0.85"/>"#,
            st = theme.node_stroke,
        ));
        svg.push('\n');
        for by in [top_y, lifeline_end] {
            let x = cx - bw * 0.5;
            svg.push_str(&format!(
                r#"<rect x="{x:.1}" y="{by:.1}" width="{bw:.1}" height="{box_h:.1}" rx="8" fill="{fill}" stroke="{stroke}" stroke-width="1.25"/>
<text x="{cx:.1}" y="{ty:.1}" text-anchor="middle" font-weight="600">{lbl}</text>
"#,
                ty = by + box_h * 0.5 + 4.6,
                lbl = escape_xml(&p.label),
            ));
        }
    }

    // Layer 3: Messages & Notes
    for (ei, ev) in events.iter().enumerate() {
        let y = ev_ys[ei];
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
                        r#"<path d="M {x1:.1} {y:.1} C {c1:.1} {y:.1}, {c1:.1} {y2:.1}, {x1:.1} {y2:.1}" fill="none" stroke="{stroke}" stroke-width="1.45" stroke-linecap="round"{dash} marker-end="{marker}"/>"#,
                        c1 = x1 + 44.0,
                        y2 = y + 22.0,
                    ));
                    if !text.is_empty() {
                        let lw = measure_text_px(text, 11.5) + 14.0;
                        svg.push_str(&format!(
                            r#"<rect x="{rx:.1}" y="{ry:.1}" width="{lw:.1}" height="19" rx="6" fill="{lbg}" stroke="{lstr}" stroke-width="1"/>
<text x="{tx:.1}" y="{ty:.1}" font-size="11.5">{lbl}</text>"#,
                            rx = x1 + 8.0,
                            ry = y - 22.0,
                            lbg = theme.label_bg,
                            lstr = theme.label_stroke,
                            tx = x1 + 15.0,
                            ty = y - 8.6,
                            lbl = escape_xml(text),
                        ));
                    }
                } else {
                    svg.push_str(&format!(
                        r#"<line x1="{x1:.1}" y1="{y:.1}" x2="{x2:.1}" y2="{y:.1}" stroke="{stroke}" stroke-width="1.45" stroke-linecap="round"{dash} marker-end="{marker}"/>"#,
                    ));
                    if !text.is_empty() {
                        let mx = (x1 + x2) * 0.5;
                        let lw = measure_text_px(text, 11.5) + 14.0;
                        svg.push_str(&format!(
                            r#"<rect x="{rx:.1}" y="{ry:.1}" width="{lw:.1}" height="19" rx="6" fill="{lbg}" stroke="{lstr}" stroke-width="1"/>
<text x="{mx:.1}" y="{ty:.1}" text-anchor="middle" font-size="11.5" font-weight="500">{lbl}</text>"#,
                            rx = mx - lw * 0.5,
                            ry = y - 23.0,
                            lbg = theme.label_bg,
                            lstr = theme.label_stroke,
                            ty = y - 9.6,
                            lbl = escape_xml(text),
                        ));
                    }
                }
                svg.push('\n');
            }
            SeqEvent::Note { span: (a, b), text } => {
                let nw = ((xs[*b] - xs[*a]) + 108.0).max(measure_text_px(text, 12.0) + 28.0);
                let cx = (xs[*a] + xs[*b]) * 0.5;
                let rx = cx - nw * 0.5;
                let ry = y - 14.0;
                svg.push_str(&format!(
                    r#"<rect x="{rx:.1}" y="{ry:.1}" width="{nw:.1}" height="28" rx="7" fill="{fill}" stroke="{stroke}" stroke-width="1.2"/>
<text x="{cx:.1}" y="{ty:.1}" text-anchor="middle" font-size="12" font-weight="500">{lbl}</text>
"#,
                    fill = theme.note_fill,
                    stroke = theme.note_stroke,
                    ty = y + 3.6,
                    lbl = escape_xml(text),
                ));
            }
            _ => {}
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

fn match_block_start(line: &str) -> Option<(&'static str, &str)>
{
    for kw in ["alt", "opt", "loop", "par", "critical", "break", "rect"] {
        if let Some(rest) = line.strip_prefix(kw) {
            if rest.is_empty() || rest.starts_with(' ') {
                return Some((kw, rest.trim()));
            }
        }
    }
    None
}

fn match_block_branch(line: &str) -> Option<(&'static str, &str)>
{
    for kw in ["else", "and", "option"] {
        if let Some(rest) = line.strip_prefix(kw) {
            if rest.is_empty() || rest.starts_with(' ') {
                return Some((kw, rest.trim()));
            }
        }
    }
    None
}
