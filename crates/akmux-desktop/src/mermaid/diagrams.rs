//! Pure-Rust Mermaid renderers for `stateDiagram`, `classDiagram`, `erDiagram`, `pie`, and `mindmap`/`timeline` (`#24`).

use std::collections::HashMap;

use super::flowchart::{render_layered_graph, FlowEdge, FlowNode, NodeShape};
use super::{escape_xml, measure_text_px, svg_header, MermaidSvgResult, SvgTheme};

pub(super) fn render_state_diagram(src: &str, theme: SvgTheme) -> Option<MermaidSvgResult>
{
    let mut nodes: Vec<FlowNode> = Vec::new();
    let mut idx: HashMap<String, usize> = HashMap::new();
    let mut edges: Vec<FlowEdge> = Vec::new();
    let mut horizontal = false;

    for raw in src.lines().skip(1) {
        let line = raw.trim();
        if line.is_empty() || line == "{" || line == "}" {
            continue;
        }
        if line.eq_ignore_ascii_case("direction LR") {
            horizontal = true;
            continue;
        }
        if let Some((lhs, rhs_all)) = line.split_once("-->") {
            let from_raw = lhs.trim();
            let (to_raw, label) = rhs_all
                .split_once(':')
                .map(|(t, l)| (t.trim(), Some(l.trim().to_owned())))
                .unwrap_or((rhs_all.trim(), None));
            let from_id = if from_raw == "[*]" { "__start__" } else { from_raw };
            let to_id = if to_raw == "[*]" { "__end__" } else { to_raw };
            ensure_state_node(&mut nodes, &mut idx, from_id);
            ensure_state_node(&mut nodes, &mut idx, to_id);
            edges.push(FlowEdge {
                from: from_id.to_owned(),
                to: to_id.to_owned(),
                label,
                dashed: false,
                thick: false,
                directed: true,
            });
        } else if let Some((id, desc)) = line.split_once(':') {
            let id = id.trim();
            if !id.is_empty() && !id.contains(' ') {
                ensure_state_node(&mut nodes, &mut idx, id);
                if let Some(&i) = idx.get(id) {
                    nodes[i].label = format!("{id}\\n{}", desc.trim());
                }
            }
        }
    }
    if nodes.is_empty() {
        return None;
    }
    render_layered_graph(&nodes, &edges, horizontal, theme, "State")
}

fn ensure_state_node(nodes: &mut Vec<FlowNode>, idx: &mut HashMap<String, usize>, id: &str)
{
    if idx.contains_key(id) {
        return;
    }
    let (label, shape) = if id == "__start__" {
        ("Start".to_owned(), NodeShape::Circle)
    } else if id == "__end__" {
        ("End".to_owned(), NodeShape::Circle)
    } else {
        (id.to_owned(), NodeShape::Rounded)
    };
    idx.insert(id.to_owned(), nodes.len());
    nodes.push(FlowNode {
        id: id.to_owned(),
        label,
        shape,
        subgraph: None,
        table_header: false,
    });
}

pub(super) fn render_class_diagram(src: &str, theme: SvgTheme) -> Option<MermaidSvgResult>
{
    let mut nodes: Vec<FlowNode> = Vec::new();
    let mut idx: HashMap<String, usize> = HashMap::new();
    let mut edges: Vec<FlowEdge> = Vec::new();
    let mut cur_class: Option<String> = None;

    for raw in src.lines().skip(1) {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("class ") {
            let name = rest.trim_end_matches('{').split_whitespace().next().unwrap_or("");
            if !name.is_empty() {
                ensure_box_node(&mut nodes, &mut idx, name);
                if line.ends_with('{') {
                    cur_class = Some(name.to_owned());
                }
            }
            continue;
        }
        if line == "}" {
            cur_class = None;
            continue;
        }
        if let Some(ref cls) = cur_class {
            if let Some(&i) = idx.get(cls.as_str()) {
                nodes[i].label.push_str("\\n");
                nodes[i].label.push_str(line);
            }
            continue;
        }
        for op in ["<|--", "--|>", "*--", "--*", "o--", "--o", "..>", "-->", "--"] {
            if let Some((lhs, rhs_all)) = line.split_once(op) {
                let a = lhs.split_whitespace().next().unwrap_or("");
                let (rhs, lbl) = rhs_all.split_once(':').map(|(r, l)| (r, Some(l.trim().to_owned()))).unwrap_or((rhs_all, None));
                let b = rhs.split_whitespace().last().unwrap_or("");
                if !a.is_empty() && !b.is_empty() {
                    ensure_box_node(&mut nodes, &mut idx, a);
                    ensure_box_node(&mut nodes, &mut idx, b);
                    edges.push(FlowEdge {
                        from: a.to_owned(),
                        to: b.to_owned(),
                        label: lbl,
                        dashed: op.contains(".."),
                        thick: false,
                        directed: op != "--",
                    });
                }
                break;
            }
        }
    }
    if nodes.is_empty() {
        return None;
    }
    render_layered_graph(&nodes, &edges, false, theme, "Class")
}

pub(super) fn render_er_diagram(src: &str, theme: SvgTheme) -> Option<MermaidSvgResult>
{
    let mut nodes: Vec<FlowNode> = Vec::new();
    let mut idx: HashMap<String, usize> = HashMap::new();
    let mut edges: Vec<FlowEdge> = Vec::new();
    let mut cur_entity: Option<String> = None;

    for raw in src.lines().skip(1) {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line == "}" {
            cur_entity = None;
            continue;
        }
        if let Some(name) = line.strip_suffix('{').map(str::trim).filter(|s| !s.is_empty() && !s.contains(' ')) {
            ensure_box_node(&mut nodes, &mut idx, name);
            cur_entity = Some(name.to_owned());
            continue;
        }
        if let Some(ref ent) = cur_entity {
            if let Some(&i) = idx.get(ent.as_str()) {
                nodes[i].label.push_str("\\n");
                nodes[i].label.push_str(line);
            }
            continue;
        }
        if let Some((rel, label)) = line.split_once(':') {
            let parts: Vec<&str> = rel.split_whitespace().collect();
            if parts.len() >= 3 {
                let a = parts[0];
                let b = parts[2];
                ensure_box_node(&mut nodes, &mut idx, a);
                ensure_box_node(&mut nodes, &mut idx, b);
                edges.push(FlowEdge {
                    from: a.to_owned(),
                    to: b.to_owned(),
                    label: Some(label.trim().trim_matches('"').to_owned()),
                    dashed: parts[1].contains(".."),
                    thick: false,
                    directed: true,
                });
            }
        }
    }
    if nodes.is_empty() {
        return None;
    }
    render_layered_graph(&nodes, &edges, true, theme, "ER Diagram")
}

fn ensure_box_node(nodes: &mut Vec<FlowNode>, idx: &mut HashMap<String, usize>, id: &str)
{
    if idx.contains_key(id) {
        return;
    }
    idx.insert(id.to_owned(), nodes.len());
    nodes.push(FlowNode {
        id: id.to_owned(),
        label: id.to_owned(),
        shape: NodeShape::Rect,
        subgraph: None,
        table_header: true,
    });
}

pub(super) fn render_pie_chart(src: &str, theme: SvgTheme) -> Option<MermaidSvgResult>
{
    let mut title = String::new();
    let mut slices: Vec<(String, f64)> = Vec::new();
    for raw in src.lines() {
        let line = raw.trim();
        if line.to_ascii_lowercase().starts_with("pie") {
            if let Some(t) = line.split_once("title ").map(|(_, r)| r.trim()) {
                title = t.to_owned();
            }
            continue;
        }
        if let Some(t) = line.strip_prefix("title ") {
            title = t.trim().to_owned();
            continue;
        }
        if let Some((lhs, rhs)) = line.split_once(':') {
            let label = lhs.trim().trim_matches('"').to_owned();
            if let Ok(val) = rhs.trim().parse::<f64>() {
                if val > 0.0 {
                    slices.push((label, val));
                }
            }
        }
    }
    let total: f64 = slices.iter().map(|(_, v)| *v).sum();
    if slices.is_empty() || total <= 0.0 {
        return None;
    }

    let palette = ["#3b82f6", "#10b981", "#8b5cf6", "#f59e0b", "#ec4899", "#06b6d4", "#f97316", "#84cc16"];
    let r = 84.0f64;
    let inner_r = 44.0f64;
    let cx = 122.0f64;
    let top_off = if title.is_empty() { 28.0 } else { 50.0 };
    let cy = top_off + r;
    let legend_x = 240.0f32;
    let legend_w = slices
        .iter()
        .map(|(l, v)| measure_text_px(&format!("{l}  {:.0}%", v * 100.0 / total), 12.5) + 42.0)
        .fold(160.0f32, f32::max);
    let total_w = legend_x + legend_w + 26.0;
    let total_h = (cy as f32 + r as f32 + 28.0).max(top_off as f32 + (slices.len() as f32) * 28.0 + 30.0);

    let mut svg = svg_header(total_w, total_h, theme);
    if !title.is_empty() {
        svg.push_str(&format!(
            r#"<text x="{tx:.1}" y="30" text-anchor="middle" font-size="14.5" font-weight="600">{t}</text>"#,
            tx = total_w * 0.5,
            t = escape_xml(&title)
        ));
        svg.push('\n');
    }

    let mut angle = -std::f64::consts::FRAC_PI_2;
    for (i, (label, val)) in slices.iter().enumerate() {
        let color = palette[i % palette.len()];
        let frac = val / total;
        let sweep = frac * std::f64::consts::TAU;
        if slices.len() == 1 {
            svg.push_str(&format!(r#"<circle cx="{cx:.1}" cy="{cy:.1}" r="{r:.1}" fill="{color}"/>"#));
        } else {
            let x1 = cx + r * angle.cos();
            let y1 = cy + r * angle.sin();
            let end = angle + sweep;
            let x2 = cx + r * end.cos();
            let y2 = cy + r * end.sin();
            let large = if sweep > std::f64::consts::PI { 1 } else { 0 };
            svg.push_str(&format!(
                r#"<path d="M {cx:.1} {cy:.1} L {x1:.1} {y1:.1} A {r:.1} {r:.1} 0 {large} 1 {x2:.1} {y2:.1} Z" fill="{color}" stroke="{bg}" stroke-width="2.2" stroke-linejoin="round"/>"#,
                bg = theme.bg
            ));
            angle = end;
        }
        let ly = top_off as f32 + 16.0 + (i as f32) * 28.0;
        svg.push_str(&format!(
            r#"<rect x="{lx:.1}" y="{ry:.1}" width="{lw:.1}" height="22" rx="7" fill="{nf}" stroke="{ns}" stroke-width="1"/>
<circle cx="{dcx:.1}" cy="{dcy:.1}" r="4.5" fill="{color}"/>
<text x="{tx:.1}" y="{ty:.1}" font-size="12" font-weight="500">{lbl}</text>
<text x="{px:.1}" y="{ty:.1}" text-anchor="end" font-size="11.5" font-weight="600" fill="{muted}">{pct:.0}%</text>
"#,
            lx = legend_x,
            ry = ly - 15.0,
            lw = legend_w,
            nf = theme.node_fill,
            ns = theme.node_stroke,
            dcx = legend_x + 13.0,
            dcy = ly - 4.0,
            tx = legend_x + 25.0,
            ty = ly,
            px = legend_x + legend_w - 10.0,
            muted = theme.muted,
            lbl = escape_xml(label),
            pct = frac * 100.0,
        ));
    }
    // Modern Donut cutout with clean total indicator
    svg.push_str(&format!(
        r#"<circle cx="{cx:.1}" cy="{cy:.1}" r="{inner_r:.1}" fill="{bg}"/>
<text x="{cx:.1}" y="{t1:.1}" text-anchor="middle" font-size="15" font-weight="700">{cnt}</text>
<text x="{cx:.1}" y="{t2:.1}" text-anchor="middle" font-size="10.5" fill="{muted}">items</text>
"#,
        bg = theme.bg,
        t1 = cy + 2.0,
        t2 = cy + 16.0,
        cnt = slices.len(),
        muted = theme.muted,
    ));
    svg.push_str("</g></svg>");
    Some(MermaidSvgResult {
        svg_bytes: svg.into_bytes(),
        width: total_w,
        height: total_h,
        kind_label: "Pie",
    })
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
    let row_h = 36.0f32;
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
                    r#"<path d="M {px:.1} {py:.1} C {c1x:.1} {cy:.1}, {c1x:.1} {cy:.1}, {x:.1} {cy:.1}" fill="none" stroke="{edge}" stroke-width="1.4" stroke-linecap="round"/>"#,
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
            r#"<rect x="{x:.1}" y="{sy:.1}" width="{bw:.1}" height="28" rx="8" fill="{sh}" opacity="{op}"/>
<rect x="{x:.1}" y="{y:.1}" width="{bw:.1}" height="28" rx="8" fill="{fill}" stroke="{stroke}" stroke-width="1.4"/>
<text x="{tx:.1}" y="{ty:.1}" font-size="12.5"{weight}>{lbl}</text>
"#,
            sy = y + 2.0,
            sh = theme.shadow_fill,
            op = theme.shadow_opacity,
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
