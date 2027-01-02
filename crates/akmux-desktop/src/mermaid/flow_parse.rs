//! Pure-Rust Mermaid `flowchart` / `graph` syntax parser with chained edge & subgraph title support (`#40`).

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

struct EdgeOpMatch
{
    start: usize,
    end: usize,
    dashed: bool,
    thick: bool,
    directed: bool,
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
        for stmt in split_statements_outside_quotes(raw_line) {
            let line = stmt.trim();
            if line.is_empty()
                || line.starts_with("classDef ")
                || line.starts_with("class ")
                || line.starts_with("style ")
                || line.starts_with("linkStyle ")
                || line.starts_with("click ")
                || line.starts_with("direction ")
            {
                continue;
            }
            if let Some(rest) = line.strip_prefix("subgraph ") {
                subgraph_stack.push(clean_subgraph_title(rest));
                continue;
            }
            if line == "end" {
                subgraph_stack.pop();
                continue;
            }
            let cur_sub = subgraph_stack.last().cloned();
            let segments = split_chained_flow_edges(line);
            if !segments.is_empty() {
                for (lhs, edge_label, dashed, thick, directed, rhs) in segments {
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

/// Splits `;`-delimited Mermaid statements without splitting inside quoted strings or node brackets (`L4`).
fn split_statements_outside_quotes(line: &str) -> Vec<&str>
{
    let mut parts = Vec::new();
    let bytes = line.as_bytes();
    let mut in_quotes = false;
    let mut bracket_depth = 0usize;
    let mut start = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'"' {
            in_quotes = !in_quotes;
        } else if !in_quotes {
            match b {
                b'[' | b'(' | b'{' => bracket_depth += 1,
                b']' | b')' | b'}' => bracket_depth = bracket_depth.saturating_sub(1),
                b';' if bracket_depth == 0 => {
                    parts.push(&line[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
    }
    if start <= line.len() {
        parts.push(&line[start..]);
    }
    parts
}

fn clean_subgraph_title(raw: &str) -> String
{
    let trimmed = raw.trim();
    if let (Some(lb), Some(rb)) = (trimmed.find('['), trimmed.rfind(']')) {
        if rb > lb + 1 {
            return trimmed[lb + 1..rb].trim().trim_matches('"').to_owned();
        }
    }
    trimmed.trim_matches('"').to_owned()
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

/// Finds the earliest edge operator outside quoted/bracketed node labels.
fn find_next_edge_op(s: &str, from: usize) -> Option<EdgeOpMatch>
{
    let bytes = s.as_bytes();
    let mut i = from;
    let mut in_quotes = false;
    let mut bracket_depth = 0usize;
    let ops: &[(&[u8], bool, bool, bool)] = &[
        (b"-.->", true, false, true),
        (b"==>", false, true, true),
        (b"-->", false, false, true),
        (b"---", false, false, false),
        (b"->", false, false, true),
    ];
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            in_quotes = !in_quotes;
            i += 1;
            continue;
        }
        if !in_quotes {
            match b {
                b'[' | b'(' | b'{' => bracket_depth += 1,
                b']' | b')' | b'}' => bracket_depth = bracket_depth.saturating_sub(1),
                _ => {}
            }
            if bracket_depth == 0 {
                for &(tok, dashed, thick, directed) in ops {
                    if bytes[i..].starts_with(tok) {
                        return Some(EdgeOpMatch {
                            start: i,
                            end: i + tok.len(),
                            dashed,
                            thick,
                            directed,
                        });
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// Parses single or chained flow edges (`A --> B -->|Yes| C`) into individual `(lhs, label, ..., rhs)` tuples (`#40`).
fn split_chained_flow_edges(line: &str) -> Vec<FlowEdgeSplit<'_>>
{
    let mut ops = Vec::new();
    let mut cursor = 0usize;
    while let Some(m) = find_next_edge_op(line, cursor) {
        cursor = m.end;
        ops.push(m);
    }
    if ops.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::with_capacity(ops.len());
    for idx in 0..ops.len() {
        let op = &ops[idx];
        let raw_lhs = if idx == 0 { &line[..op.start] } else { &line[ops[idx - 1].end..op.start] };
        let raw_rhs = if idx + 1 < ops.len() { &line[op.end..ops[idx + 1].start] } else { &line[op.end..] };

        let mut lhs = strip_leading_pipe_label(raw_lhs.trim()).1;
        let (mut label, rhs) = strip_leading_pipe_label(raw_rhs.trim());
        // Strip trailing `-- label` from rhs if next edge uses inline `A -- text --> B` syntax
        let rhs_clean = if idx + 1 < ops.len() {
            if let Some(dp) = rhs.rfind(" -- ") {
                rhs[..dp].trim()
            } else {
                rhs
            }
        } else {
            rhs
        };
        if label.is_none() {
            if let Some(dp) = lhs.rfind(" -- ") {
                let candidate = lhs[dp + 4..].trim();
                if !candidate.is_empty() {
                    label = Some(candidate.trim_matches('"').to_owned());
                    lhs = lhs[..dp].trim();
                }
            }
        }
        if !lhs.is_empty() && !rhs_clean.is_empty() {
            out.push((lhs, label, op.dashed, op.thick, op.directed, rhs_clean));
        }
    }
    out
}

fn strip_leading_pipe_label(s: &str) -> (Option<String>, &str)
{
    if let Some(rest) = s.strip_prefix('|') {
        if let Some(end) = rest.find('|') {
            return (Some(rest[..end].trim().trim_matches('"').to_owned()), rest[end + 1..].trim());
        }
    }
    (None, s)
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
