//! Pure-Rust Mermaid `flowchart` / `graph` Sugiyama layered DAG layout & ChatGPT-style SVG renderer (`#24`, `#40`).
//!
//! Features:
//! - Cycle-aware longest-path layering
//! - 4-pass barycenter crossing minimization with subgraph clustering
//! - Smooth Bezier edge routing with outer-channel back-edges & skip-edge bowing (no stabbing through boxes)
//! - Clean flat ChatGPT editorial styling with proportional line wrapping

use std::collections::{HashMap, VecDeque};

use super::flow_draw::{draw_edges, draw_nodes, draw_subgraphs};
use super::flow_parse::{parse_flowchart, Direction};
use super::{measure_text_px, svg_header, wrap_label_lines, MermaidSvgResult, SvgTheme};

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
    let mut pred: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut indeg = vec![0usize; n];
    for e in edges {
        if let (Some(&u), Some(&v)) = (id_to_idx.get(e.from.as_str()), id_to_idx.get(e.to.as_str())) {
            if u != v {
                adj[u].push(v);
                pred[v].push(u);
                indeg[v] += 1;
            }
        }
    }

    // Cycle-aware longest-path layering (DFS back-edge exclusion prevents cyclic collapse)
    let back_edges = detect_back_edges(n, &adj);
    let mut dag_adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut dag_indeg = vec![0usize; n];
    for u in 0..n {
        for &v in &adj[u] {
            if !back_edges.contains(&(u, v)) {
                dag_adj[u].push(v);
                dag_indeg[v] += 1;
            }
        }
    }
    let mut layer = vec![0usize; n];
    let mut q = VecDeque::new();
    for (i, &deg) in dag_indeg.iter().enumerate() {
        if deg == 0 {
            q.push_back(i);
        }
    }
    while let Some(u) = q.pop_front() {
        for &v in &dag_adj[u] {
            layer[v] = layer[v].max(layer[u] + 1);
            dag_indeg[v] = dag_indeg[v].saturating_sub(1);
            if dag_indeg[v] == 0 {
                q.push_back(v);
            }
        }
    }

    let max_layer = layer.iter().copied().max().unwrap_or(0);
    let mut layers: Vec<Vec<usize>> = vec![Vec::new(); max_layer + 1];
    for (i, &lv) in layer.iter().enumerate() {
        layers[lv].push(i);
    }

    // Barycenter crossing minimization (4 alternating sweeps) + subgraph clustering bias
    let mut order_in_layer = vec![0usize; n];
    let sync_order = |ls: &[Vec<usize>], ord: &mut [usize]| {
        for grp in ls {
            for (pos, &node_i) in grp.iter().enumerate() {
                ord[node_i] = pos;
            }
        }
    };
    sync_order(&layers, &mut order_in_layer);
    for _ in 0..2 {
        for lv in 1..layers.len() {
            layers[lv].sort_by(|&a, &b| {
                let ba = barycenter_score(&pred[a], &order_in_layer, a);
                let bb = barycenter_score(&pred[b], &order_in_layer, b);
                nodes[a].subgraph.cmp(&nodes[b].subgraph).then_with(|| ba.total_cmp(&bb))
            });
            sync_order(&layers, &mut order_in_layer);
        }
        for lv in (0..layers.len().saturating_sub(1)).rev() {
            layers[lv].sort_by(|&a, &b| {
                let ba = barycenter_score(&adj[a], &order_in_layer, a);
                let bb = barycenter_score(&adj[b], &order_in_layer, b);
                nodes[a].subgraph.cmp(&nodes[b].subgraph).then_with(|| ba.total_cmp(&bb))
            });
            sync_order(&layers, &mut order_in_layer);
        }
    }
    if matches!(dir, Direction::Bt | Direction::Rl) {
        layers.reverse();
    }

    let wrapped_lines: Vec<Vec<String>> = nodes
        .iter()
        .map(|node| {
            let max_w = if node.table_header { 240.0 } else { 196.0 };
            wrap_label_lines(&node.label, 13.0, max_w)
        })
        .collect();

    let mut sizes: Vec<(f32, f32)> = Vec::with_capacity(n);
    for (i, node) in nodes.iter().enumerate() {
        let lines = &wrapped_lines[i];
        let text_w = lines.iter().map(|l| measure_text_px(l, 13.0)).fold(0.0f32, f32::max);
        let text_h = (lines.len().max(1) as f32) * 18.5;
        let (w, h) = match node.shape {
            NodeShape::Diamond => ((text_w + 56.0).max(100.0), (text_h + 40.0).max(64.0)),
            NodeShape::Circle => {
                let d = (text_w.max(text_h) + 30.0).clamp(48.0, 118.0);
                (d, d)
            }
            NodeShape::Cylinder => ((text_w + 40.0).clamp(92.0, 244.0), (text_h + 34.0).max(56.0)),
            _ if node.table_header && lines.len() > 1 => ((text_w + 38.0).clamp(112.0, 272.0), (text_h + 32.0).max(58.0)),
            _ => ((text_w + 36.0).clamp(84.0, 248.0), (text_h + 22.0).max(42.0)),
        };
        sizes.push((w, h));
    }

    let horizontal = matches!(dir, Direction::Lr | Direction::Rl);
    let has_back = !back_edges.is_empty();
    let pad_x = 36.0f32;
    let pad_y = if has_back && horizontal { 52.0f32 } else { 36.0f32 };
    let pad_right = if has_back && !horizontal { 56.0f32 } else { 36.0f32 };
    let gap_main = if horizontal { 68.0f32 } else { 54.0f32 };
    let gap_cross = 28.0f32;

    let mut pos: Vec<(f32, f32)> = vec![(0.0, 0.0); n];
    let mut cursor_main = if horizontal { pad_x } else { pad_y };
    let layer_cross_totals: Vec<f32> = layers
        .iter()
        .map(|grp| {
            let sum: f32 = grp.iter().map(|&i| if horizontal { sizes[i].1 } else { sizes[i].0 }).sum();
            sum + (grp.len().saturating_sub(1) as f32) * gap_cross
        })
        .collect();
    let max_cross = layer_cross_totals.iter().copied().fold(0.0f32, f32::max);

    for (li, grp) in layers.iter().enumerate() {
        let layer_depth = grp.iter().map(|&i| if horizontal { sizes[i].0 } else { sizes[i].1 }).fold(42.0f32, f32::max);
        let base_cross = if horizontal { pad_y } else { pad_x };
        let mut cursor_cross = base_cross + (max_cross - layer_cross_totals[li]) * 0.5;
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

    let total_w = if horizontal { cursor_main - gap_main + pad_x } else { max_cross + pad_x + pad_right };
    let total_h = if horizontal { max_cross + pad_y * 2.0 } else { cursor_main - gap_main + pad_y };
    let mut svg = svg_header(total_w, total_h, theme);

    draw_subgraphs(&mut svg, nodes, &pos, &sizes, theme);
    draw_edges(&mut svg, edges, &id_to_idx, &pos, &sizes, &layer, &back_edges, dir, total_w, total_h, theme);
    draw_nodes(&mut svg, nodes, &wrapped_lines, &pos, &sizes, &indeg, theme);

    svg.push_str("</g></svg>");
    Some(MermaidSvgResult {
        svg_bytes: svg.into_bytes(),
        width: total_w,
        height: total_h,
        kind_label,
    })
}

fn detect_back_edges(n: usize, adj: &[Vec<usize>]) -> Vec<(usize, usize)>
{
    let mut color = vec![0u8; n]; // 0 = unvisited, 1 = visiting, 2 = done
    let mut back = Vec::new();
    fn dfs(u: usize, adj: &[Vec<usize>], color: &mut [u8], back: &mut Vec<(usize, usize)>)
    {
        color[u] = 1;
        for &v in &adj[u] {
            if color[v] == 1 {
                back.push((u, v));
            } else if color[v] == 0 {
                dfs(v, adj, color, back);
            }
        }
        color[u] = 2;
    }
    for i in 0..n {
        if color[i] == 0 {
            dfs(i, adj, &mut color, &mut back);
        }
    }
    back
}

fn barycenter_score(neighbors: &[usize], order_in_layer: &[usize], fallback: usize) -> f32
{
    if neighbors.is_empty() {
        return order_in_layer[fallback] as f32;
    }
    let sum: usize = neighbors.iter().map(|&nb| order_in_layer[nb]).sum();
    sum as f32 / neighbors.len() as f32
}
