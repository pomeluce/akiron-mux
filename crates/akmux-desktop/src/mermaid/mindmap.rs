//! Pure-Rust Mermaid `mindmap` (horizontal curved-branch tree) and `timeline` SVG renderers (`#24`, `#40`).

use std::collections::HashMap;

use super::{escape_xml, measure_text_px, svg_header, MermaidSvgResult, SvgTheme};

struct TreeNode
{
    label: String,
    depth: usize,
    children: Vec<usize>,
    w: f32,
    x: f32,
    y: f32,
    branch_color: usize,
}

/// True horizontal curved-branch tree layout for Mermaid `mindmap` (`#40`).
pub(super) fn render_mindmap(src: &str, theme: SvgTheme) -> Option<MermaidSvgResult>
{
    let raw_items: Vec<(usize, String)> = src
        .lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let spaces = l.chars().take_while(|c| c.is_whitespace()).count();
            let clean = clean_mindmap_label(l.trim());
            (spaces, clean)
        })
        .filter(|(_, s)| !s.is_empty())
        .collect();
    if raw_items.is_empty() {
        return None;
    }

    let mut nodes: Vec<TreeNode> = Vec::with_capacity(raw_items.len());
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for (spaces, label) in raw_items {
        while stack.last().is_some_and(|&(sp, _)| sp >= spaces) {
            stack.pop();
        }
        let depth = stack.len();
        let idx = nodes.len();
        let w = (measure_text_px(&label, if depth == 0 { 13.5 } else { 12.5 }) + 28.0).clamp(64.0, 220.0);
        let branch_color = if depth == 1 {
            nodes.first().map(|r| r.children.len()).unwrap_or(0)
        } else if let Some(&(_, parent_idx)) = stack.last() {
            nodes[parent_idx].branch_color
        } else {
            0
        };
        nodes.push(TreeNode {
            label,
            depth,
            children: Vec::new(),
            w,
            x: 0.0,
            y: 0.0,
            branch_color,
        });
        if let Some(&(_, parent_idx)) = stack.last() {
            nodes[parent_idx].children.push(idx);
        }
        stack.push((spaces, idx));
    }

    let max_depth = nodes.iter().map(|n| n.depth).max().unwrap_or(0);
    let mut col_w = vec![0.0f32; max_depth + 1];
    for node in &nodes {
        col_w[node.depth] = col_w[node.depth].max(node.w);
    }
    let mut col_x = vec![28.0f32; max_depth + 1];
    for d in 1..=max_depth {
        col_x[d] = col_x[d - 1] + col_w[d - 1] + 46.0;
    }

    let mut next_leaf_y = 28.0f32;
    fn place_y(idx: usize, nodes: &mut [TreeNode], next_leaf_y: &mut f32) -> f32
    {
        let children = nodes[idx].children.clone();
        if children.is_empty() {
            let y = *next_leaf_y;
            *next_leaf_y += 42.0;
            nodes[idx].y = y;
            y
        } else {
            let mut first_y = f32::MAX;
            let mut last_y = f32::MIN;
            for c in children {
                let cy = place_y(c, nodes, next_leaf_y);
                first_y = first_y.min(cy);
                last_y = last_y.max(cy);
            }
            let mid = (first_y + last_y) * 0.5;
            nodes[idx].y = mid;
            mid
        }
    }
    for root_idx in 0..nodes.len() {
        if nodes[root_idx].depth == 0 {
            place_y(root_idx, &mut nodes, &mut next_leaf_y);
        }
    }
    for node in &mut nodes {
        node.x = col_x[node.depth];
    }

    let total_w = nodes.iter().map(|n| n.x + n.w).fold(260.0f32, f32::max) + 32.0;
    let total_h = (next_leaf_y + 18.0).max(120.0);
    let mut svg = svg_header(total_w, total_h, theme);
    let branch_strokes = [theme.accent_stroke, theme.start_stroke, theme.cylinder_stroke, theme.decision_stroke];

    for parent in &nodes {
        let px = parent.x + parent.w;
        let py = parent.y + 15.0;
        for &cid in &parent.children {
            let child = &nodes[cid];
            let cx = child.x;
            let cy = child.y + 15.0;
            let mx = (px + cx) * 0.5;
            let stroke = branch_strokes[child.branch_color % branch_strokes.len()];
            svg.push_str(&format!(
                r#"<path d="M {px:.1} {py:.1} C {mx:.1} {py:.1}, {mx:.1} {cy:.1}, {cx:.1} {cy:.1}" fill="none" stroke="{stroke}" stroke-width="1.5" stroke-linecap="round" opacity="0.85"/>"#,
            ));
            svg.push('\n');
        }
    }

    for node in &nodes {
        let h = if node.depth == 0 { 34.0 } else { 30.0 };
        let rx = if node.depth == 0 { 17.0 } else { 8.0 };
        let fill = if node.depth == 0 { theme.accent_fill } else { theme.node_fill };
        let stroke = if node.depth == 0 {
            theme.accent_stroke
        } else {
            branch_strokes[node.branch_color % branch_strokes.len()]
        };
        let weight = if node.depth <= 1 { r#" font-weight="600""# } else { r#" font-weight="500""# };
        svg.push_str(&format!(
            r#"<rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="{h:.1}" rx="{rx:.1}" fill="{fill}" stroke="{stroke}" stroke-width="1.3"/>
<text x="{tx:.1}" y="{ty:.1}" text-anchor="middle" font-size="{fs}"{weight}>{lbl}</text>
"#,
            x = node.x,
            y = node.y,
            w = node.w,
            tx = node.x + node.w * 0.5,
            ty = node.y + h * 0.5 + 4.4,
            fs = if node.depth == 0 { "13.5" } else { "12.5" },
            lbl = escape_xml(&node.label),
        ));
    }
    svg.push_str("</g></svg>");
    Some(MermaidSvgResult {
        svg_bytes: svg.into_bytes(),
        width: total_w,
        height: total_h,
        kind_label: "Mindmap",
    })
}

fn clean_mindmap_label(raw: &str) -> String
{
    let s = raw.trim();
    for (open, close) in [("((", "))"), ("([", "])"), ("(", ")"), ("[", "]"), ("{{", "}}")] {
        if let (Some(a), Some(b)) = (s.find(open), s.rfind(close)) {
            if b > a + open.len() {
                return s[a + open.len()..b].trim().trim_matches('"').to_owned();
            }
        }
    }
    s.trim_matches('"').to_owned()
}

pub(super) fn render_outline_diagram(src: &str, theme: SvgTheme, kind_label: &'static str) -> Option<MermaidSvgResult>
{
    let items: Vec<(usize, String)> = src
        .lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let indent = l.chars().take_while(|c| c.is_whitespace()).count() / 2;
            let txt = l.trim().trim_matches(|c| matches!(c, '(' | ')' | '[' | ']' | '"')).to_owned();
            (indent.min(6), txt)
        })
        .collect();
    if items.is_empty() {
        return None;
    }
    let row_h = 38.0f32;
    let total_w = items
        .iter()
        .map(|(ind, t)| 32.0 + (*ind as f32) * 28.0 + measure_text_px(t, 13.0) + 38.0)
        .fold(280.0f32, f32::max);
    let total_h = 32.0 + (items.len() as f32) * row_h + 16.0;
    let mut svg = svg_header(total_w, total_h, theme);
    let level_strokes = [theme.accent_stroke, theme.start_stroke, theme.cylinder_stroke, theme.decision_stroke];
    let mut last_at_depth: HashMap<usize, (f32, f32)> = HashMap::new();

    for (i, (indent, text)) in items.iter().enumerate() {
        let x = 24.0 + (*indent as f32) * 28.0;
        let y = 20.0 + (i as f32) * row_h;
        let cy = y + 14.0;
        if *indent > 0 {
            if let Some(&(px, py)) = last_at_depth.get(&(indent - 1)) {
                let c1x = px + 6.0;
                svg.push_str(&format!(
                    r#"<path d="M {px:.1} {py:.1} C {c1x:.1} {cy:.1}, {c1x:.1} {cy:.1}, {x:.1} {cy:.1}" fill="none" stroke="{edge}" stroke-width="1.35" stroke-linecap="round"/>"#,
                    edge = theme.edge,
                ));
                svg.push('\n');
            }
        }
        let bw = measure_text_px(text, 12.5) + 26.0;
        let fill = if *indent == 0 { theme.accent_fill } else { theme.node_fill };
        let stroke = level_strokes[*indent % level_strokes.len()];
        let weight = if *indent == 0 { r#" font-weight="600""# } else { r#" font-weight="500""# };
        svg.push_str(&format!(
            r#"<rect x="{x:.1}" y="{y:.1}" width="{bw:.1}" height="28" rx="8" fill="{fill}" stroke="{stroke}" stroke-width="1.25"/>
<text x="{tx:.1}" y="{ty:.1}" font-size="12.5"{weight}>{lbl}</text>
"#,
            tx = x + 13.0,
            ty = y + 18.2,
            lbl = escape_xml(text),
        ));
        last_at_depth.insert(*indent, (x + 12.0, y + 28.0));
    }
    svg.push_str("</g></svg>");
    Some(MermaidSvgResult {
        svg_bytes: svg.into_bytes(),
        width: total_w,
        height: total_h,
        kind_label,
    })
}
