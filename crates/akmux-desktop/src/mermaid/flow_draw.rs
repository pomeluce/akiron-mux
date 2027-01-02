//! SVG drawing primitives for layered Mermaid graphs: subgraphs, Bezier/outer-rail edges, and shapes (`#40`).

use std::collections::HashMap;

use super::flow_parse::Direction;
use super::flowchart::{FlowEdge, FlowNode, NodeShape};
use super::{escape_xml, measure_text_px, SvgTheme};

pub(super) fn draw_subgraphs(svg: &mut String, nodes: &[FlowNode], pos: &[(f32, f32)], sizes: &[(f32, f32)], theme: SvgTheme)
{
    let mut sub_bounds: HashMap<&str, (f32, f32, f32, f32)> = HashMap::new();
    for (i, node) in nodes.iter().enumerate() {
        if let Some(sub) = node.subgraph.as_deref() {
            let (x, y) = pos[i];
            let (w, h) = sizes[i];
            sub_bounds
                .entry(sub)
                .and_modify(|b| {
                    b.0 = b.0.min(x);
                    b.1 = b.1.min(y);
                    b.2 = b.2.max(x + w);
                    b.3 = b.3.max(y + h);
                })
                .or_insert((x, y, x + w, y + h));
        }
    }
    for (title, (x1, y1, x2, y2)) in sub_bounds {
        let bx = (x1 - 16.0).max(8.0);
        let by = (y1 - 30.0).max(8.0);
        let bw = (x2 - x1 + 32.0).max(84.0);
        let bh = (y2 - y1 + 44.0).max(66.0);
        svg.push_str(&format!(
            r#"<rect x="{bx:.1}" y="{by:.1}" width="{bw:.1}" height="{bh:.1}" rx="12" fill="{fill}" stroke="{stroke}" stroke-width="1.2"/>
<text x="{tx:.1}" y="{ty:.1}" font-size="11.5" font-weight="600" fill="{muted}">{title}</text>
"#,
            fill = theme.group_fill,
            stroke = theme.group_stroke,
            tx = bx + 12.0,
            ty = by + 18.5,
            muted = theme.muted,
            title = escape_xml(title),
        ));
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_edges(
    svg: &mut String,
    edges: &[FlowEdge],
    id_to_idx: &HashMap<&str, usize>,
    pos: &[(f32, f32)],
    sizes: &[(f32, f32)],
    layer: &[usize],
    back_edges: &[(usize, usize)],
    dir: Direction,
    total_w: f32,
    total_h: f32,
    theme: SvgTheme,
)
{
    let horizontal = matches!(dir, Direction::Lr | Direction::Rl);
    let reversed = matches!(dir, Direction::Rl | Direction::Bt);
    let mut back_idx = 0usize;
    for e in edges {
        let (Some(&u), Some(&v)) = (id_to_idx.get(e.from.as_str()), id_to_idx.get(e.to.as_str())) else {
            continue;
        };
        let (ux, uy) = pos[u];
        let (uw, uh) = sizes[u];
        let (vx, vy) = pos[v];
        let (vw, vh) = sizes[v];
        let dash = if e.dashed { r#" stroke-dasharray="5 4""# } else { "" };
        let sw = if e.thick { "2.2" } else { "1.4" };
        let stroke = if e.thick { theme.edge_accent } else { theme.edge };
        let marker = if e.directed {
            if e.thick {
                r#" marker-end="url(#arrow-accent)""#
            } else {
                r#" marker-end="url(#arrow)""#
            }
        } else {
            ""
        };

        let is_self = u == v;
        let is_back = !is_self && back_edges.contains(&(u, v));
        let layer_span = layer[u].abs_diff(layer[v]);

        let (path_d, lx, ly) = if is_self {
            let sx = ux + uw;
            let sy = uy + uh * 0.35;
            let ex = ux + uw;
            let ey = uy + uh * 0.72;
            let cx = sx + 34.0;
            (format!("M {sx:.1} {sy:.1} C {cx:.1} {sy:.1}, {cx:.1} {ey:.1}, {ex:.1} {ey:.1}"), cx - 4.0, (sy + ey) * 0.5)
        } else if is_back {
            back_idx += 1;
            let lane = 18.0 + (back_idx as f32) * 12.0;
            if horizontal {
                let sx = ux + uw * 0.5;
                let sy = uy + uh;
                let ex = vx + vw * 0.5;
                let ey = vy + vh;
                let rail_y = (total_h - lane).max(sy.max(ey) + 22.0);
                (
                    format!("M {sx:.1} {sy:.1} C {sx:.1} {rail_y:.1}, {ex:.1} {rail_y:.1}, {ex:.1} {ey:.1}"),
                    (sx + ex) * 0.5,
                    (sy + ey) * 0.125 + rail_y * 0.75,
                )
            } else {
                let sx = ux + uw;
                let sy = uy + uh * 0.5;
                let ex = vx + vw;
                let ey = vy + vh * 0.5;
                let rail_x = (total_w - lane).max(sx.max(ex) + 24.0);
                (
                    format!("M {sx:.1} {sy:.1} C {rail_x:.1} {sy:.1}, {rail_x:.1} {ey:.1}, {ex:.1} {ey:.1}"),
                    (sx + ex) * 0.125 + rail_x * 0.75,
                    (sy + ey) * 0.5,
                )
            }
        } else if horizontal {
            let (sx, sy, ex, ey) = if reversed {
                (ux, uy + uh * 0.5, vx + vw, vy + vh * 0.5)
            } else {
                (ux + uw, uy + uh * 0.5, vx, vy + vh * 0.5)
            };
            let dx = (ex - sx) * 0.45;
            let bow = if layer_span > 1 && (sy - ey).abs() < 26.0 { -28.0 } else { 0.0 };
            let c1x = sx + dx;
            let c2x = ex - dx;
            let c1y = sy + bow;
            let c2y = ey + bow;
            let mid_x = 0.125 * sx + 0.375 * c1x + 0.375 * c2x + 0.125 * ex;
            let mid_y = 0.125 * sy + 0.375 * c1y + 0.375 * c2y + 0.125 * ey;
            (format!("M {sx:.1} {sy:.1} C {c1x:.1} {c1y:.1}, {c2x:.1} {c2y:.1}, {ex:.1} {ey:.1}"), mid_x, mid_y)
        } else {
            let (sx, sy, ex, ey) = if reversed {
                (ux + uw * 0.5, uy, vx + vw * 0.5, vy + vh)
            } else {
                (ux + uw * 0.5, uy + uh, vx + vw * 0.5, vy)
            };
            let dy = (ey - sy) * 0.45;
            let bow = if layer_span > 1 && (sx - ex).abs() < 26.0 { 32.0 } else { 0.0 };
            let c1x = sx + bow;
            let c2x = ex + bow;
            let c1y = sy + dy;
            let c2y = ey - dy;
            let mid_x = 0.125 * sx + 0.375 * c1x + 0.375 * c2x + 0.125 * ex;
            let mid_y = 0.125 * sy + 0.375 * c1y + 0.375 * c2y + 0.125 * ey;
            (format!("M {sx:.1} {sy:.1} C {c1x:.1} {c1y:.1}, {c2x:.1} {c2y:.1}, {ex:.1} {ey:.1}"), mid_x, mid_y)
        };

        svg.push_str(&format!(
            r#"<path d="{path_d}" fill="none" stroke="{stroke}" stroke-width="{sw}" stroke-linecap="round"{dash}{marker}/>"#,
        ));
        svg.push('\n');
        if let Some(lbl) = e.label.as_deref().filter(|s| !s.trim().is_empty()) {
            let lw = measure_text_px(lbl, 11.0) + 14.0;
            svg.push_str(&format!(
                r#"<rect x="{rx:.1}" y="{ry:.1}" width="{lw:.1}" height="19" rx="9.5" fill="{lbg}" stroke="{lstr}" stroke-width="1"/>
<text x="{lx:.1}" y="{ty:.1}" text-anchor="middle" font-size="11" font-weight="500" fill="{muted}">{lbl}</text>
"#,
                rx = lx - lw * 0.5,
                ry = ly - 10.0,
                lbg = theme.label_bg,
                lstr = theme.label_stroke,
                ty = ly + 3.4,
                muted = theme.muted,
                lbl = escape_xml(lbl),
            ));
        }
    }
}

pub(super) fn draw_nodes(svg: &mut String, nodes: &[FlowNode], wrapped_lines: &[Vec<String>], pos: &[(f32, f32)], sizes: &[(f32, f32)], indeg: &[usize], theme: SvgTheme)
{
    for (i, node) in nodes.iter().enumerate() {
        let (x, y) = pos[i];
        let (w, h) = sizes[i];
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let is_entry = indeg[i] == 0 && !node.table_header;
        let lines = &wrapped_lines[i];

        match node.shape {
            NodeShape::Rect | NodeShape::Rounded => {
                let rx = if node.shape == NodeShape::Rounded { "10" } else { "8" };
                let (fill, stroke) = if is_entry {
                    (theme.accent_fill, theme.accent_stroke)
                } else {
                    (theme.node_fill, theme.node_stroke)
                };
                svg.push_str(&format!(
                    r#"<rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="{h:.1}" rx="{rx}" fill="{fill}" stroke="{stroke}" stroke-width="1.25"/>"#,
                ));
                if node.table_header && lines.len() > 1 {
                    let hdr_h = 28.0f32;
                    svg.push_str(&format!(
                        r#"<path d="M {x:.1} {y_bot:.1} L {x:.1} {y_r:.1} Q {x:.1} {y:.1} {x_r:.1} {y:.1} L {xr2:.1} {y:.1} Q {x2:.1} {y:.1} {x2:.1} {y_r:.1} L {x2:.1} {y_bot:.1} Z" fill="{hf}"/>
<line x1="{x:.1}" y1="{y_bot:.1}" x2="{x2:.1}" y2="{y_bot:.1}" stroke="{stroke}" stroke-width="1"/>"#,
                        y_bot = y + hdr_h,
                        y_r = y + 8.0,
                        x_r = x + 8.0,
                        xr2 = x + w - 8.0,
                        x2 = x + w,
                        hf = theme.node_header_fill,
                    ));
                }
            }
            NodeShape::Stadium => {
                let r = h * 0.5;
                svg.push_str(&format!(
                    r#"<rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="{h:.1}" rx="{r:.1}" fill="{f}" stroke="{s}" stroke-width="1.3"/>"#,
                    f = theme.start_fill,
                    s = theme.start_stroke,
                ));
            }
            NodeShape::Diamond => {
                let rx = x + w;
                let by = y + h;
                svg.push_str(&format!(
                    r#"<polygon points="{cx:.1},{y:.1} {rx:.1},{cy:.1} {cx:.1},{by:.1} {x:.1},{cy:.1}" fill="{f}" stroke="{s}" stroke-width="1.3" stroke-linejoin="round"/>"#,
                    f = theme.decision_fill,
                    s = theme.decision_stroke,
                ));
            }
            NodeShape::Circle => {
                let r = w.min(h) * 0.5;
                svg.push_str(&format!(
                    r#"<circle cx="{cx:.1}" cy="{cy:.1}" r="{r:.1}" fill="{f}" stroke="{s}" stroke-width="1.3"/>"#,
                    f = theme.start_fill,
                    s = theme.start_stroke,
                ));
            }
            NodeShape::Cylinder => {
                let ry = 7.0f32;
                let rx = w * 0.5;
                let top_cy = y + ry;
                let bot_cy = y + h - ry;
                let x2 = x + w;
                svg.push_str(&format!(
                    r#"<path d="M {x:.1} {tcy:.1} L {x:.1} {bcy:.1} A {rx:.1} {ry:.1} 0 0 0 {x2:.1} {bcy:.1} L {x2:.1} {tcy:.1} Z" fill="{f}" stroke="{s}" stroke-width="1.3"/>
<ellipse cx="{cx:.1}" cy="{tcy:.1}" rx="{rx:.1}" ry="{ry:.1}" fill="{f}" stroke="{s}" stroke-width="1.3"/>"#,
                    tcy = top_cy,
                    bcy = bot_cy,
                    f = theme.cylinder_fill,
                    s = theme.cylinder_stroke,
                ));
            }
        }
        svg.push('\n');

        let line_h = 18.0f32;
        if node.table_header && lines.len() > 1 {
            svg.push_str(&format!(
                r#"<text x="{cx:.1}" y="{ty:.1}" text-anchor="middle" font-weight="600">{txt}</text>"#,
                ty = y + 18.5,
                txt = escape_xml(&lines[0]),
            ));
            svg.push('\n');
            for (li, l) in lines.iter().skip(1).enumerate() {
                svg.push_str(&format!(
                    r#"<text x="{tx:.1}" y="{ty:.1}" font-size="12" fill="{muted}">{txt}</text>"#,
                    tx = x + 12.0,
                    ty = y + 44.0 + (li as f32) * line_h,
                    muted = theme.muted,
                    txt = escape_xml(l),
                ));
                svg.push('\n');
            }
        } else {
            let y_adj = if node.shape == NodeShape::Cylinder { 3.5 } else { 0.0 };
            let start_y = cy + y_adj - ((lines.len().saturating_sub(1) as f32) * line_h * 0.5) + 4.4;
            let weight = if is_entry || matches!(node.shape, NodeShape::Stadium | NodeShape::Circle) {
                r#" font-weight="600""#
            } else {
                r#" font-weight="500""#
            };
            for (li, l) in lines.iter().enumerate() {
                svg.push_str(&format!(
                    r#"<text x="{cx:.1}" y="{ty:.1}" text-anchor="middle"{weight}>{txt}</text>"#,
                    ty = start_y + (li as f32) * line_h,
                    txt = escape_xml(l),
                ));
                svg.push('\n');
            }
        }
    }
}
