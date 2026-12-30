//! Pure-Rust Mermaid `flowchart` / `graph` parser and layered DAG SVG renderer.

use std::collections::{HashMap, HashSet, VecDeque};

use super::{escape_xml, measure_text_px, svg_header, MermaidSvgResult, SvgTheme};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction
{
    Td,
    Bt,
    Lr,
    Rl,
}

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
    let mut lines = src.lines().map(str::trim).filter(|l| !l.is_empty());
    let header = lines.next()?;
    let dir_tok = header.split_whitespace().nth(1).unwrap_or("TD").to_ascii_uppercase();
    let dir = match dir_tok.as_str() {
        "LR" => Direction::Lr,
        "RL" => Direction::Rl,
        "BT" => Direction::Bt,
        _ => Direction::Td,
    };

    let mut nodes: Vec<FlowNode> = Vec::new();
    let mut node_idx: HashMap<String, usize> = HashMap::new();
    let mut edges: Vec<FlowEdge> = Vec::new();
    let mut subgraph_stack: Vec<String> = Vec::new();

    for raw_line in lines {
        for stmt in raw_line.split(';') {
            let line = stmt.trim();
            if line.is_empty()
                || line.starts_with("classDef ")
                || line.starts_with("class ")
                || line.starts_with("style ")
                || line.starts_with("linkStyle ")
                || line.starts_with("click ")
            {
                continue;
            }
            if let Some(rest) = line.strip_prefix("subgraph ") {
                let title = rest.trim().trim_matches('"').to_owned();
                subgraph_stack.push(title);
                continue;
            }
            if line == "end" {
                subgraph_stack.pop();
                continue;
            }
            let cur_sub = subgraph_stack.last().cloned();
            if let Some((lhs, edge_label, dashed, thick, directed, rhs)) = split_flow_edge(line) {
                let left_nodes = parse_node_group(lhs);
                let right_nodes = parse_node_group(rhs);
                for (id, lbl, shp) in &left_nodes {
                    upsert_node(&mut nodes, &mut node_idx, id, lbl, *shp, cur_sub.clone());
                }
                for (id, lbl, shp) in &right_nodes {
                    upsert_node(&mut nodes, &mut node_idx, id, lbl, *shp, cur_sub.clone());
                }
                for (lid, _, _) in &left_nodes {
                    for (rid, _, _) in &right_nodes {
                        edges.push(FlowEdge {
                            from: lid.clone(),
                            to: rid.clone(),
                            label: edge_label.clone(),
                            dashed,
                            thick,
                            directed,
                        });
                    }
                }
            } else if let Some((id, lbl, shp)) = parse_node_token(line) {
                upsert_node(&mut nodes, &mut node_idx, &id, &lbl, shp, cur_sub);
            }
        }
    }

    if nodes.is_empty() {
        return None;
    }
    render_layered_with_dir(&nodes, &edges, dir, theme, "Flowchart")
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

    // Topological layer assignment (cycle-safe Kahn BFS)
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
    // Any nodes in a cycle get deterministic sequential layers.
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

    // Measure each node box
    let mut sizes: Vec<(f32, f32)> = Vec::with_capacity(n);
    for node in nodes {
        let lines: Vec<&str> = node.label.split("<br>").flat_map(|s| s.split("\\n")).collect();
        let text_w = lines.iter().map(|l| measure_text_px(l.trim(), 13.0)).fold(0.0f32, f32::max);
        let text_h = (lines.len().max(1) as f32) * 18.0;
        let (w, h) = match node.shape {
            NodeShape::Diamond => ((text_w + 54.0).max(90.0), (text_h + 36.0).max(58.0)),
            NodeShape::Circle => {
                let d = (text_w.max(text_h) + 28.0).clamp(44.0, 120.0);
                (d, d)
            }
            _ => ((text_w + 34.0).clamp(72.0, 260.0), (text_h + 22.0).max(40.0)),
        };
        sizes.push((w, h));
    }

    let horizontal = matches!(dir, Direction::Lr | Direction::Rl);
    let pad = 28.0f32;
    let gap_main = if horizontal { 64.0f32 } else { 52.0f32 };
    let gap_cross = 26.0f32;

    let mut pos: Vec<(f32, f32)> = vec![(0.0, 0.0); n];
    let mut cursor_main = pad;
    let mut max_cross = 0.0f32;

    // First pass: determine max cross dimension to center each layer
    let layer_cross_totals: Vec<f32> = layers
        .iter()
        .map(|grp| {
            let sum: f32 = grp.iter().map(|&i| if horizontal { sizes[i].1 } else { sizes[i].0 }).sum();
            sum + (grp.len().saturating_sub(1) as f32) * gap_cross
        })
        .collect();
    for &c in &layer_cross_totals {
        max_cross = max_cross.max(c);
    }

    for (li, grp) in layers.iter().enumerate() {
        let layer_depth = grp.iter().map(|&i| if horizontal { sizes[i].0 } else { sizes[i].1 }).fold(40.0f32, f32::max);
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

    // Draw subgraph frames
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
        let bx = (x1 - 14.0).max(4.0);
        let by = (y1 - 24.0).max(4.0);
        let bw = (x2 - x1 + 28.0).max(60.0);
        let bh = (y2 - y1 + 38.0).max(50.0);
        svg.push_str(&format!(
            r#"<rect x="{bx:.1}" y="{by:.1}" width="{bw:.1}" height="{bh:.1}" rx="8" fill="{fill}" stroke="{stroke}" stroke-dasharray="4 3" stroke-width="1"/>
<text x="{tx:.1}" y="{ty:.1}" font-size="11" font-weight="600" fill="{muted}">{title}</text>
"#,
            fill = theme.group_fill,
            stroke = theme.node_stroke,
            tx = bx + 10.0,
            ty = by + 15.0,
            muted = theme.muted,
            title = escape_xml(title),
        ));
    }

    // Draw edges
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
        let sw = if e.thick { "2.4" } else { "1.5" };
        let marker = if e.directed { r#" marker-end="url(#arrow)""# } else { "" };
        let mx = (sx + ex) * 0.5;
        let my = (sy + ey) * 0.5;
        let path_d = if horizontal {
            format!("M {sx:.1} {sy:.1} C {mx:.1} {sy:.1}, {mx:.1} {ey:.1}, {ex:.1} {ey:.1}")
        } else {
            format!("M {sx:.1} {sy:.1} C {sx:.1} {my:.1}, {ex:.1} {my:.1}, {ex:.1} {ey:.1}")
        };
        svg.push_str(&format!(
            r#"<path d="{path_d}" fill="none" stroke="{edge}" stroke-width="{sw}"{dash}{marker}/>"#,
            edge = theme.edge
        ));
        svg.push('\n');
        if let Some(lbl) = e.label.as_deref().filter(|s| !s.trim().is_empty()) {
            let lw = measure_text_px(lbl, 11.5) + 12.0;
            svg.push_str(&format!(
                r#"<rect x="{rx:.1}" y="{ry:.1}" width="{lw:.1}" height="18" rx="4" fill="{lbg}"/>
<text x="{mx:.1}" y="{ty:.1}" text-anchor="middle" font-size="11.5" fill="{muted}">{lbl}</text>
"#,
                rx = mx - lw * 0.5,
                ry = my - 10.0,
                lbg = theme.label_bg,
                ty = my + 3.0,
                muted = theme.muted,
                lbl = escape_xml(lbl),
            ));
        }
    }

    // Draw nodes
    for (i, node) in nodes.iter().enumerate() {
        let (x, y) = pos[i];
        let (w, h) = sizes[i];
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        match node.shape {
            NodeShape::Rect => svg.push_str(&format!(
                r#"<rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="{h:.1}" rx="4" fill="{f}" stroke="{s}" stroke-width="1.4"/>"#,
                f = theme.node_fill,
                s = theme.node_stroke
            )),
            NodeShape::Rounded => svg.push_str(&format!(
                r#"<rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="{h:.1}" rx="10" fill="{f}" stroke="{s}" stroke-width="1.4"/>"#,
                f = theme.node_fill,
                s = theme.node_stroke
            )),
            NodeShape::Stadium => svg.push_str(&format!(
                r#"<rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="{h:.1}" rx="{r:.1}" fill="{f}" stroke="{s}" stroke-width="1.4"/>"#,
                r = h * 0.5,
                f = theme.accent_fill,
                s = theme.accent_stroke
            )),
            NodeShape::Diamond => svg.push_str(&format!(
                r#"<polygon points="{cx:.1},{y:.1} {rx:.1},{cy:.1} {cx:.1},{by:.1} {x:.1},{cy:.1}" fill="{f}" stroke="{s}" stroke-width="1.4"/>"#,
                rx = x + w,
                by = y + h,
                f = theme.accent_fill,
                s = theme.accent_stroke
            )),
            NodeShape::Circle => svg.push_str(&format!(
                r#"<circle cx="{cx:.1}" cy="{cy:.1}" r="{r:.1}" fill="{f}" stroke="{s}" stroke-width="1.5"/>"#,
                r = w.min(h) * 0.5,
                f = theme.accent_fill,
                s = theme.accent_stroke
            )),
            NodeShape::Cylinder => svg.push_str(&format!(
                r#"<rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="{h:.1}" rx="12" fill="{f}" stroke="{s}" stroke-width="1.4"/>"#,
                f = theme.node_fill,
                s = theme.accent_stroke
            )),
        }
        svg.push('\n');
        let lines: Vec<&str> = node.label.split("<br>").flat_map(|s| s.split("\\n")).collect();
        let line_h = 17.0f32;
        let start_y = cy - ((lines.len().saturating_sub(1) as f32) * line_h * 0.5) + 4.5;
        for (li, l) in lines.iter().enumerate() {
            svg.push_str(&format!(
                r#"<text x="{cx:.1}" y="{ty:.1}" text-anchor="middle">{txt}</text>"#,
                ty = start_y + (li as f32) * line_h,
                txt = escape_xml(l.trim()),
            ));
            svg.push('\n');
        }
    }

    svg.push_str("</g></svg>");
    Some(MermaidSvgResult {
        svg_bytes: svg.into_bytes(),
        width: total_w,
        height: total_h,
        kind_label,
    })
}

fn upsert_node(nodes: &mut Vec<FlowNode>, idx: &mut HashMap<String, usize>, id: &str, label: &str, shape: NodeShape, subgraph: Option<String>)
{
    if let Some(&i) = idx.get(id) {
        if label != id {
            nodes[i].label = label.to_owned();
            nodes[i].shape = shape;
        }
        if nodes[i].subgraph.is_none() {
            nodes[i].subgraph = subgraph;
        }
    } else {
        let i = nodes.len();
        idx.insert(id.to_owned(), i);
        nodes.push(FlowNode {
            id: id.to_owned(),
            label: label.to_owned(),
            shape,
            subgraph,
        });
    }
}

type FlowEdgeSplit<'a> = (&'a str, Option<String>, bool, bool, bool, &'a str);

fn split_flow_edge(line: &str) -> Option<FlowEdgeSplit<'_>>
{
    // Support `A -->|label| B`, `A -.->|label| B`, `A ==>|label| B`, `A -- label --> B`, `A --> B`, `A --- B`
    let ops: &[(&str, bool, bool, bool)] = &[
        ("-.->", true, false, true),
        ("==>", false, true, true),
        ("-->", false, false, true),
        ("---", false, false, false),
        ("->", false, false, true),
    ];
    for &(op, dashed, thick, directed) in ops {
        if let Some(pos) = line.find(op) {
            let mut lhs = line[..pos].trim();
            let mut rhs = line[pos + op.len()..].trim();
            let mut label: Option<String> = None;
            if let Some(rest) = rhs.strip_prefix('|') {
                if let Some(end) = rest.find('|') {
                    label = Some(rest[..end].trim().trim_matches('"').to_owned());
                    rhs = rest[end + 1..].trim();
                }
            } else if op == "-->" {
                if let Some(dash_pos) = lhs.rfind(" -- ") {
                    let candidate = lhs[dash_pos + 4..].trim();
                    if !candidate.is_empty() {
                        label = Some(candidate.trim_matches('"').to_owned());
                        lhs = lhs[..dash_pos].trim();
                    }
                }
            }
            if !lhs.is_empty() && !rhs.is_empty() {
                return Some((lhs, label, dashed, thick, directed, rhs));
            }
        }
    }
    None
}

fn parse_node_group(raw: &str) -> Vec<(String, String, NodeShape)>
{
    raw.split('&').filter_map(|part| parse_node_token(part.trim())).collect()
}

fn parse_node_token(raw: &str) -> Option<(String, String, NodeShape)>
{
    let s = raw.trim().split(":::").next()?.trim();
    if s.is_empty() {
        return None;
    }
    let patterns: &[(&str, &str, NodeShape)] = &[
        ("((", "))", NodeShape::Circle),
        ("([", "])", NodeShape::Stadium),
        ("[(", ")]", NodeShape::Cylinder),
        ("{{", "}}", NodeShape::Diamond),
        ("[", "]", NodeShape::Rect),
        ("(", ")", NodeShape::Rounded),
        ("{", "}", NodeShape::Diamond),
    ];
    for &(open, close, shape) in patterns {
        if let Some(open_pos) = s.find(open) {
            let id = s[..open_pos].trim();
            let rest = &s[open_pos + open.len()..];
            if let Some(close_pos) = rest.rfind(close) {
                let lbl = rest[..close_pos].trim().trim_matches('"');
                if !id.is_empty() {
                    return Some((id.to_owned(), if lbl.is_empty() { id.to_owned() } else { lbl.to_owned() }, shape));
                }
            }
        }
    }
    let id = s.split_whitespace().next()?;
    Some((id.to_owned(), id.to_owned(), NodeShape::Rect))
}
