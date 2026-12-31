//! Pure-Rust Mermaid `flowchart` / `graph` layered DAG layout and modern SVG renderer (`#24`).

use std::collections::{HashMap, HashSet, VecDeque};

use super::flow_parse::{parse_flowchart, Direction};
use super::{escape_xml, measure_text_px, svg_header, MermaidSvgResult, SvgTheme};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum NodeShape
{
    Rect,
    Rounded,
    Stadium,
    Diamond,
    Circle,
    Cylinder,
}

#[derive(Clone)]
pub(super) struct FlowNode
{
    pub id: String,
    pub label: String,
    pub shape: NodeShape,
    pub subgraph: Option<String>,
    pub table_header: bool,
}

#[derive(Clone)]
pub(super) struct FlowEdge
{
    pub from: String,
    pub to: String,
    pub label: Option<String>,
    pub dashed: bool,
    pub thick: bool,
    pub directed: bool,
}

pub(super) fn render_flowchart(src: &str, theme: SvgTheme) -> Option<MermaidSvgResult>
{
    let parsed = parse_flowchart(src)?;
    render_layered_with_dir(&parsed.nodes, &parsed.edges, parsed.dir, theme, "Flowchart")
}

pub(super) fn render_layered_graph(nodes: &[FlowNode], edges: &[FlowEdge], dir_lr: impl Into<Option<bool>>, theme: SvgTheme, kind_label: &'static str) -> Option<MermaidSvgResult>
{
    let horizontal = dir_lr.into().unwrap_or(false);
    let dir = if horizontal { Direction::Lr } else { Direction::Td };
    render_layered_with_dir(nodes, edges, dir, theme, kind_label)
}

fn render_layered_with_dir(nodes: &[FlowNode], edges: &[FlowEdge], dir: Direction, theme: SvgTheme, kind_label: &'static str) -> Option<MermaidSvgResult>
{
    let id_to_idx: HashMap<&str, usize> = nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i)).collect();
    let n = nodes.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut indeg = vec![0usize; n];
    for e in edges {
        if let (Some(&u), Some(&v)) = (id_to_idx.get(e.from.as_str()), id_to_idx.get(e.to.as_str())) {
            if u != v {
                adj[u].push(v);
                indeg[v] += 1;
            }
        }
    }

    let mut layer = vec![0usize; n];
    let mut q = VecDeque::new();
    let mut indeg_work = indeg.clone();
    for (i, &deg) in indeg_work.iter().enumerate() {
        if deg == 0 {
            q.push_back(i);
        }
    }
    let mut visited = HashSet::new();
    while let Some(u) = q.pop_front() {
        if !visited.insert(u) {
            continue;
        }
        for &v in &adj[u] {
            layer[v] = layer[v].max(layer[u] + 1);
            indeg_work[v] = indeg_work[v].saturating_sub(1);
            if indeg_work[v] == 0 {
                q.push_back(v);
            }
        }
    }
    for i in 0..n {
        if !visited.contains(&i) {
            let max_parent = edges
                .iter()
                .filter_map(|e| (e.to == nodes[i].id).then(|| id_to_idx.get(e.from.as_str()).copied()).flatten())
                .map(|p| layer[p] + 1)
                .max()
                .unwrap_or(0);
            layer[i] = max_parent.min(n.saturating_sub(1));
        }
    }

    let max_layer = layer.iter().copied().max().unwrap_or(0);
    let mut layers: Vec<Vec<usize>> = vec![Vec::new(); max_layer + 1];
    for (i, &lv) in layer.iter().enumerate() {
        layers[lv].push(i);
    }
    if matches!(dir, Direction::Bt | Direction::Rl) {
        layers.reverse();
    }

    let mut sizes: Vec<(f32, f32)> = Vec::with_capacity(n);
    for node in nodes {
        let lines: Vec<&str> = node.label.split("<br>").flat_map(|s| s.split("\\n")).collect();
        let text_w = lines.iter().map(|l| measure_text_px(l.trim(), 13.0)).fold(0.0f32, f32::max);
        let text_h = (lines.len().max(1) as f32) * 19.0;
        let (w, h) = match node.shape {
            NodeShape::Diamond => ((text_w + 64.0).max(106.0), (text_h + 44.0).max(66.0)),
            NodeShape::Circle => {
                let d = (text_w.max(text_h) + 32.0).clamp(50.0, 126.0);
                (d, d)
            }
            NodeShape::Cylinder => ((text_w + 42.0).clamp(92.0, 260.0), (text_h + 36.0).max(56.0)),
            _ if node.table_header && lines.len() > 1 => ((text_w + 42.0).clamp(112.0, 280.0), (text_h + 30.0).max(58.0)),
            _ => ((text_w + 40.0).clamp(86.0, 272.0), (text_h + 24.0).max(44.0)),
        };
        sizes.push((w, h));
    }

    let horizontal = matches!(dir, Direction::Lr | Direction::Rl);
    let pad = 34.0f32;
    let gap_main = if horizontal { 72.0f32 } else { 58.0f32 };
    let gap_cross = 30.0f32;

    let mut pos: Vec<(f32, f32)> = vec![(0.0, 0.0); n];
    let mut cursor_main = pad;
    let layer_cross_totals: Vec<f32> = layers
        .iter()
        .map(|grp| {
            let sum: f32 = grp.iter().map(|&i| if horizontal { sizes[i].1 } else { sizes[i].0 }).sum();
            sum + (grp.len().saturating_sub(1) as f32) * gap_cross
        })
        .collect();
    let max_cross = layer_cross_totals.iter().copied().fold(0.0f32, f32::max);

    for (li, grp) in layers.iter().enumerate() {
        let layer_depth = grp.iter().map(|&i| if horizontal { sizes[i].0 } else { sizes[i].1 }).fold(44.0f32, f32::max);
        let mut cursor_cross = pad + (max_cross - layer_cross_totals[li]) * 0.5;
        for &i in grp {
            let (w, h) = sizes[i];
            if horizontal {
                pos[i] = (cursor_main + (layer_depth - w) * 0.5, cursor_cross);
                cursor_cross += h + gap_cross;
            } else {
                pos[i] = (cursor_cross, cursor_main + (layer_depth - h) * 0.5);
                cursor_cross += w + gap_cross;
            }
        }
        cursor_main += layer_depth + gap_main;
    }

    let total_w = if horizontal { cursor_main - gap_main + pad } else { max_cross + pad * 2.0 };
    let total_h = if horizontal { max_cross + pad * 2.0 } else { cursor_main - gap_main + pad };
    let mut svg = svg_header(total_w, total_h, theme);

    draw_subgraphs(&mut svg, nodes, &pos, &sizes, theme);
    draw_edges(&mut svg, edges, &id_to_idx, &pos, &sizes, horizontal, theme);
    draw_nodes(&mut svg, nodes, &pos, &sizes, &indeg, theme);

    svg.push_str("</g></svg>");
    Some(MermaidSvgResult {
        svg_bytes: svg.into_bytes(),
        width: total_w,
        height: total_h,
        kind_label,
    })
}

fn draw_subgraphs(svg: &mut String, nodes: &[FlowNode], pos: &[(f32, f32)], sizes: &[(f32, f32)], theme: SvgTheme)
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
        let bx = (x1 - 18.0).max(8.0);
        let by = (y1 - 30.0).max(8.0);
        let bw = (x2 - x1 + 36.0).max(84.0);
        let bh = (y2 - y1 + 48.0).max(66.0);
        let pill_w = measure_text_px(title, 11.0) + 18.0;
        svg.push_str(&format!(
            r#"<rect x="{bx:.1}" y="{by:.1}" width="{bw:.1}" height="{bh:.1}" rx="12" fill="{fill}" stroke="{stroke}" stroke-dasharray="5 4" stroke-width="1.2"/>
<rect x="{px:.1}" y="{py:.1}" width="{pw:.1}" height="20" rx="6" fill="{lbg}" stroke="{lstr}" stroke-width="1"/>
<text x="{tx:.1}" y="{ty:.1}" font-size="11" font-weight="600" fill="{muted}">{title}</text>
"#,
            fill = theme.group_fill,
            stroke = theme.group_stroke,
            px = bx + 10.0,
            py = by + 7.0,
            pw = pill_w,
            lbg = theme.label_bg,
            lstr = theme.label_stroke,
            tx = bx + 19.0,
            ty = by + 20.5,
            muted = theme.muted,
            title = escape_xml(title),
        ));
    }
}

fn draw_edges(svg: &mut String, edges: &[FlowEdge], id_to_idx: &HashMap<&str, usize>, pos: &[(f32, f32)], sizes: &[(f32, f32)], horizontal: bool, theme: SvgTheme)
{
    for e in edges {
        let (Some(&u), Some(&v)) = (id_to_idx.get(e.from.as_str()), id_to_idx.get(e.to.as_str())) else {
            continue;
        };
        let (ux, uy) = pos[u];
        let (uw, uh) = sizes[u];
        let (vx, vy) = pos[v];
        let (vw, vh) = sizes[v];
        let (sx, sy, ex, ey) = if horizontal {
            if ux <= vx {
                (ux + uw, uy + uh * 0.5, vx, vy + vh * 0.5)
            } else {
                (ux, uy + uh * 0.5, vx + vw, vy + vh * 0.5)
            }
        } else if uy <= vy {
            (ux + uw * 0.5, uy + uh, vx + vw * 0.5, vy)
        } else {
            (ux + uw * 0.5, uy, vx + vw * 0.5, vy + vh)
        };
        let dash = if e.dashed { r#" stroke-dasharray="5 4""# } else { "" };
        let sw = if e.thick { "2.4" } else { "1.6" };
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
        let mx = (sx + ex) * 0.5;
        let my = (sy + ey) * 0.5;
        let path_d = if horizontal {
            format!("M {sx:.1} {sy:.1} C {mx:.1} {sy:.1}, {mx:.1} {ey:.1}, {ex:.1} {ey:.1}")
        } else {
            format!("M {sx:.1} {sy:.1} C {sx:.1} {my:.1}, {ex:.1} {my:.1}, {ex:.1} {ey:.1}")
        };
        svg.push_str(&format!(
            r#"<path d="{path_d}" fill="none" stroke="{stroke}" stroke-width="{sw}" stroke-linecap="round"{dash}{marker}/>"#,
        ));
        svg.push('\n');
        if let Some(lbl) = e.label.as_deref().filter(|s| !s.trim().is_empty()) {
            let lw = measure_text_px(lbl, 11.0) + 16.0;
            svg.push_str(&format!(
                r#"<rect x="{rx:.1}" y="{ry:.1}" width="{lw:.1}" height="20" rx="10" fill="{lbg}" stroke="{lstr}" stroke-width="1"/>
<text x="{mx:.1}" y="{ty:.1}" text-anchor="middle" font-size="11" font-weight="500" fill="{muted}">{lbl}</text>
"#,
                rx = mx - lw * 0.5,
                ry = my - 10.5,
                lbg = theme.label_bg,
                lstr = theme.label_stroke,
                ty = my + 3.2,
                muted = theme.muted,
                lbl = escape_xml(lbl),
            ));
        }
    }
}

fn draw_nodes(svg: &mut String, nodes: &[FlowNode], pos: &[(f32, f32)], sizes: &[(f32, f32)], indeg: &[usize], theme: SvgTheme)
{
    for (i, node) in nodes.iter().enumerate() {
        let (x, y) = pos[i];
        let (w, h) = sizes[i];
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let is_entry = indeg[i] == 0 && !node.table_header;
        let lines: Vec<&str> = node.label.split("<br>").flat_map(|s| s.split("\\n")).collect();

        match node.shape {
            NodeShape::Rect | NodeShape::Rounded => {
                let rx = if node.shape == NodeShape::Rounded { "12" } else { "8" };
                let (fill, stroke) = if is_entry {
                    (theme.accent_fill, theme.accent_stroke)
                } else {
                    (theme.node_fill, theme.node_stroke)
                };
                svg.push_str(&format!(
                    r#"<rect x="{x:.1}" y="{sy:.1}" width="{w:.1}" height="{h:.1}" rx="{rx}" fill="{sh}" opacity="{op}"/>
<rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="{h:.1}" rx="{rx}" fill="{fill}" stroke="{stroke}" stroke-width="1.5"/>"#,
                    sy = y + 2.5,
                    sh = theme.shadow_fill,
                    op = theme.shadow_opacity,
                ));
                if node.table_header && lines.len() > 1 {
                    let hdr_h = 28.0f32;
                    svg.push_str(&format!(
                        r#"<path d="M {x:.1} {y_bot:.1} L {x:.1} {y_r:.1} Q {x:.1} {y:.1} {x_r:.1} {y:.1} L {xr2:.1} {y:.1} Q {x2:.1} {y:.1} {x2:.1} {y_r:.1} L {x2:.1} {y_bot:.1} Z" fill="{hf}"/>
<line x1="{x:.1}" y1="{y_bot:.1}" x2="{x2:.1}" y2="{y_bot:.1}" stroke="{stroke}" stroke-width="1.1"/>"#,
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
                    r#"<rect x="{x:.1}" y="{sy:.1}" width="{w:.1}" height="{h:.1}" rx="{r:.1}" fill="{sh}" opacity="{op}"/>
<rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="{h:.1}" rx="{r:.1}" fill="{f}" stroke="{s}" stroke-width="1.6"/>"#,
                    sy = y + 2.5,
                    sh = theme.shadow_fill,
                    op = theme.shadow_opacity,
                    f = theme.start_fill,
                    s = theme.start_stroke,
                ));
            }
            NodeShape::Diamond => {
                let rx = x + w;
                let by = y + h;
                svg.push_str(&format!(
                    r#"<polygon points="{cx:.1},{sy:.1} {rx:.1},{scy:.1} {cx:.1},{sby:.1} {x:.1},{scy:.1}" fill="{sh}" opacity="{op}"/>
<polygon points="{cx:.1},{y:.1} {rx:.1},{cy:.1} {cx:.1},{by:.1} {x:.1},{cy:.1}" fill="{f}" stroke="{s}" stroke-width="1.6" stroke-linejoin="round"/>"#,
                    sy = y + 2.5,
                    scy = cy + 2.5,
                    sby = by + 2.5,
                    sh = theme.shadow_fill,
                    op = theme.shadow_opacity,
                    f = theme.decision_fill,
                    s = theme.decision_stroke,
                ));
            }
            NodeShape::Circle => {
                let r = w.min(h) * 0.5;
                svg.push_str(&format!(
                    r#"<circle cx="{cx:.1}" cy="{scy:.1}" r="{r:.1}" fill="{sh}" opacity="{op}"/>
<circle cx="{cx:.1}" cy="{cy:.1}" r="{r:.1}" fill="{f}" stroke="{s}" stroke-width="1.6"/>"#,
                    scy = cy + 2.5,
                    sh = theme.shadow_fill,
                    op = theme.shadow_opacity,
                    f = theme.start_fill,
                    s = theme.start_stroke,
                ));
            }
            NodeShape::Cylinder => {
                let ry = 7.5f32;
                let rx = w * 0.5;
                let top_cy = y + ry;
                let bot_cy = y + h - ry;
                let x2 = x + w;
                svg.push_str(&format!(
                    r#"<path d="M {x:.1} {tcy:.1} L {x:.1} {bcy:.1} A {rx:.1} {ry:.1} 0 0 0 {x2:.1} {bcy:.1} L {x2:.1} {tcy:.1} Z" fill="{f}" stroke="{s}" stroke-width="1.5"/>
<ellipse cx="{cx:.1}" cy="{tcy:.1}" rx="{rx:.1}" ry="{ry:.1}" fill="{f}" stroke="{s}" stroke-width="1.5"/>"#,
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
                txt = escape_xml(lines[0].trim()),
            ));
            svg.push('\n');
            for (li, l) in lines.iter().skip(1).enumerate() {
                svg.push_str(&format!(
                    r#"<text x="{tx:.1}" y="{ty:.1}" font-size="12" fill="{muted}">{txt}</text>"#,
                    tx = x + 12.0,
                    ty = y + 44.0 + (li as f32) * line_h,
                    muted = theme.muted,
                    txt = escape_xml(l.trim()),
                ));
                svg.push('\n');
            }
        } else {
            let y_adj = if node.shape == NodeShape::Cylinder { 3.5 } else { 0.0 };
            let start_y = cy + y_adj - ((lines.len().saturating_sub(1) as f32) * line_h * 0.5) + 4.5;
            let weight = if is_entry || matches!(node.shape, NodeShape::Stadium | NodeShape::Circle) {
                r#" font-weight="600""#
            } else {
                r#" font-weight="500""#
            };
            for (li, l) in lines.iter().enumerate() {
                svg.push_str(&format!(
                    r#"<text x="{cx:.1}" y="{ty:.1}" text-anchor="middle"{weight}>{txt}</text>"#,
                    ty = start_y + (li as f32) * line_h,
                    txt = escape_xml(l.trim()),
                ));
                svg.push('\n');
            }
        }
    }
}
