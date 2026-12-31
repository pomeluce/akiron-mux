//! Pure-Rust Mermaid `flowchart` / `graph` syntax parser helpers.

use std::collections::HashMap;

use super::flowchart::{FlowEdge, FlowNode, NodeShape};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Direction
{
    Td,
    Bt,
    Lr,
    Rl,
}

pub(super) struct ParsedFlowchart
{
    pub dir: Direction,
    pub nodes: Vec<FlowNode>,
    pub edges: Vec<FlowEdge>,
}

pub(super) fn parse_flowchart(src: &str) -> Option<ParsedFlowchart>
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
    Some(ParsedFlowchart { dir, nodes, edges })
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
            table_header: false,
        });
    }
}

type FlowEdgeSplit<'a> = (&'a str, Option<String>, bool, bool, bool, &'a str);

fn split_flow_edge(line: &str) -> Option<FlowEdgeSplit<'_>>
{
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
