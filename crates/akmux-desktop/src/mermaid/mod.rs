//! Pure-Rust offline Mermaid diagram to SVG renderer (`#2`, `#24`, `#40`).
//!
//! Renders `flowchart`/`graph`, `sequenceDiagram`, `stateDiagram`, `classDiagram`,
//! `erDiagram`, `pie`, and `mindmap`/`timeline` into crisp ChatGPT-style editorial SVG
//! suitable for GPUI `ImageFormat::Svg` (`resvg`) with zero external dependencies.

mod diagrams;
mod flow_draw;
mod flow_parse;
mod flowchart;
mod mindmap;
mod sequence;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkdownSegment
{
    Markdown(String),
    Mermaid(String),
}

#[derive(Clone, Debug)]
pub struct MermaidSvgResult
{
    pub svg_bytes: Vec<u8>,
    pub width: f32,
    pub height: f32,
    pub kind_label: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SvgTheme
{
    pub bg: &'static str,
    pub node_fill: &'static str,
    pub node_header_fill: &'static str,
    pub node_stroke: &'static str,
    pub accent_fill: &'static str,
    pub accent_stroke: &'static str,
    pub start_fill: &'static str,
    pub start_stroke: &'static str,
    pub decision_fill: &'static str,
    pub decision_stroke: &'static str,
    pub cylinder_fill: &'static str,
    pub cylinder_stroke: &'static str,
    pub group_fill: &'static str,
    pub group_stroke: &'static str,
    pub text: &'static str,
    pub muted: &'static str,
    pub edge: &'static str,
    pub edge_accent: &'static str,
    pub label_bg: &'static str,
    pub label_stroke: &'static str,
    pub note_fill: &'static str,
    pub note_stroke: &'static str,
    pub frame_fill: &'static str,
    pub frame_tab_fill: &'static str,
}

impl SvgTheme
{
    /// Clean ChatGPT / modern Mermaid editorial palette: flat calm canvas, soft semantic tints,
    /// delicate 1.25px strokes, and high-contrast legible typography (`#40`).
    pub(super) fn for_mode(dark: bool) -> Self
    {
        if dark {
            Self {
                bg: "#1B1C20",
                node_fill: "#25272E",
                node_header_fill: "#2D303A",
                node_stroke: "#3E4250",
                accent_fill: "#1E2B45",
                accent_stroke: "#5B8DEF",
                start_fill: "#163029",
                start_stroke: "#34C78F",
                decision_fill: "#312818",
                decision_stroke: "#EAB308",
                cylinder_fill: "#27213E",
                cylinder_stroke: "#9B87F5",
                group_fill: "#202229",
                group_stroke: "#353946",
                text: "#F3F4F6",
                muted: "#9CA3AF",
                edge: "#8B92A5",
                edge_accent: "#60A5FA",
                label_bg: "#1F2128",
                label_stroke: "#393D4B",
                note_fill: "#2E2818",
                note_stroke: "#CA8A04",
                frame_fill: "#1F2128",
                frame_tab_fill: "#2B2E38",
            }
        } else {
            Self {
                bg: "#FFFFFF",
                node_fill: "#F8FAFC",
                node_header_fill: "#F1F5F9",
                node_stroke: "#CBD5E1",
                accent_fill: "#EFF6FF",
                accent_stroke: "#60A5FA",
                start_fill: "#ECFDF5",
                start_stroke: "#34D399",
                decision_fill: "#FFFBEB",
                decision_stroke: "#F59E0B",
                cylinder_fill: "#F5F3FF",
                cylinder_stroke: "#A78BFA",
                group_fill: "#F8FAFC",
                group_stroke: "#DCE3EC",
                text: "#0F172A",
                muted: "#475569",
                edge: "#64748B",
                edge_accent: "#2563EB",
                label_bg: "#FFFFFF",
                label_stroke: "#E2E8F0",
                note_fill: "#FEFCE8",
                note_stroke: "#EAB308",
                frame_fill: "#F8FAFC",
                frame_tab_fill: "#EEF2F6",
            }
        }
    }
}

/// Splits Markdown text into alternating regular Markdown chunks and fenced `mermaid` blocks.
pub fn split_markdown_mermaid_segments(markdown: &str) -> Vec<MarkdownSegment>
{
    if !markdown.contains("```") && !markdown.contains("~~~") {
        return vec![MarkdownSegment::Markdown(markdown.to_owned())];
    }
    let mut segments = Vec::new();
    let mut md_buf = String::new();
    let mut mermaid_buf = String::new();
    let mut in_fence: Option<(char, usize, bool)> = None;

    for line in markdown.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if let Some((fch, flen, is_mermaid)) = in_fence {
            let is_closing = trimmed.chars().take_while(|&c| c == fch).count() >= flen && trimmed.trim().chars().all(|c| c == fch);
            if is_closing {
                in_fence = None;
                if is_mermaid {
                    let code = mermaid_buf.trim().to_owned();
                    mermaid_buf.clear();
                    if !code.is_empty() {
                        segments.push(MarkdownSegment::Mermaid(code));
                    }
                } else {
                    md_buf.push_str(line);
                }
            } else if is_mermaid {
                mermaid_buf.push_str(line);
            } else {
                md_buf.push_str(line);
            }
            continue;
        }

        let fence_ch = trimmed.chars().next().filter(|&c| c == '`' || c == '~');
        if let Some(ch) = fence_ch {
            let count = trimmed.chars().take_while(|&c| c == ch).count();
            if count >= 3 {
                let info = trimmed[count..].trim();
                let lang = info.split_whitespace().next().unwrap_or("");
                let is_mermaid = lang.eq_ignore_ascii_case("mermaid");
                in_fence = Some((ch, count, is_mermaid));
                if is_mermaid {
                    if !md_buf.trim().is_empty() {
                        segments.push(MarkdownSegment::Markdown(std::mem::take(&mut md_buf)));
                    } else {
                        md_buf.clear();
                    }
                } else {
                    md_buf.push_str(line);
                }
                continue;
            }
        }
        md_buf.push_str(line);
    }

    if let Some((_, _, true)) = in_fence {
        md_buf.push_str("```mermaid\n");
        md_buf.push_str(&mermaid_buf);
    }
    if !md_buf.is_empty() || segments.is_empty() {
        segments.push(MarkdownSegment::Markdown(md_buf));
    }
    segments
}

/// Renders Mermaid diagram source to SVG bytes. Returns `None` if unrecognized or empty.
pub fn render_mermaid_to_svg(source: &str, dark: bool) -> Option<MermaidSvgResult>
{
    let cleaned = strip_mermaid_frontmatter_and_comments(source);
    let first_line = cleaned.lines().map(str::trim).find(|l| !l.is_empty())?;
    let lower = first_line.to_ascii_lowercase();
    let theme = SvgTheme::for_mode(dark);

    if lower.starts_with("flowchart") || lower.starts_with("graph") {
        flowchart::render_flowchart(&cleaned, theme)
    } else if lower.starts_with("sequencediagram") {
        sequence::render_sequence(&cleaned, theme)
    } else if lower.starts_with("statediagram") {
        diagrams::render_state_diagram(&cleaned, theme)
    } else if lower.starts_with("classdiagram") {
        diagrams::render_class_diagram(&cleaned, theme)
    } else if lower.starts_with("erdiagram") {
        diagrams::render_er_diagram(&cleaned, theme)
    } else if lower.starts_with("pie") {
        diagrams::render_pie_chart(&cleaned, theme)
    } else if lower.starts_with("mindmap") {
        mindmap::render_mindmap(&cleaned, theme)
    } else if lower.starts_with("timeline") {
        mindmap::render_outline_diagram(&cleaned, theme, "Timeline")
    } else {
        None
    }
}

fn strip_mermaid_frontmatter_and_comments(src: &str) -> String
{
    let mut lines = src.lines().peekable();
    if lines.peek().is_some_and(|l| l.trim() == "---") {
        lines.next();
        for l in lines.by_ref() {
            if l.trim() == "---" {
                break;
            }
        }
    }
    lines.filter(|l| !l.trim().starts_with("%%")).collect::<Vec<_>>().join("\n")
}

pub(super) fn escape_xml(s: &str) -> String
{
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Proportional character width estimator for clean SVG box sizing across Latin and CJK scripts (`#40`).
pub(super) fn measure_text_px(s: &str, font_size: f32) -> f32
{
    let scale = font_size / 13.0;
    s.chars()
        .map(|c| {
            let w = if !c.is_ascii() {
                13.2
            } else if matches!(c, 'i' | 'l' | 'I' | 'j' | 't' | 'f' | 'r' | '1' | '.' | ',' | ':' | ';' | '!' | '|' | '\'' | ' ') {
                4.2
            } else if matches!(c, 'W' | 'M' | 'm' | 'w' | '@' | '%' | 'G' | 'O' | 'Q') {
                9.4
            } else if c.is_ascii_uppercase() {
                8.2
            } else {
                6.9
            };
            w * scale
        })
        .sum::<f32>()
}

/// Splits explicit `<br>`/`\n` breaks and soft-wraps overly long lines so diagram nodes stay compact (`#40`).
pub(super) fn wrap_label_lines(label: &str, font_size: f32, max_px: f32) -> Vec<String>
{
    let normalized = label.replace("<br/>", "\n").replace("<br />", "\n").replace("<br>", "\n").replace("\\n", "\n");
    let mut out = Vec::new();
    for raw in normalized.split('\n') {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if measure_text_px(trimmed, font_size) <= max_px {
            out.push(trimmed.to_owned());
            continue;
        }
        let mut cur = String::new();
        for ch in trimmed.chars() {
            cur.push(ch);
            if measure_text_px(&cur, font_size) >= max_px {
                if let Some(sp) = cur.rfind(' ').filter(|&idx| idx > cur.len() / 2) {
                    let head = cur[..sp].trim_end().to_owned();
                    let tail = cur[sp + 1..].to_owned();
                    if !head.is_empty() {
                        out.push(head);
                    }
                    cur = tail;
                } else {
                    out.push(std::mem::take(&mut cur));
                }
            }
        }
        if !cur.trim().is_empty() {
            out.push(cur.trim().to_owned());
        }
    }
    if out.is_empty() {
        out.push(label.trim().to_owned());
    }
    out
}

pub(super) fn svg_header(width: f32, height: f32, theme: SvgTheme) -> String
{
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.0}" height="{h:.0}" viewBox="0 0 {w:.0} {h:.0}">
<defs>
  <marker id="arrow" viewBox="0 0 10 10" refX="8.5" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto-start-reverse">
    <path d="M 1 1.5 L 8.8 5 L 1 8.5 L 2.8 5 z" fill="{edge}"/>
  </marker>
  <marker id="arrow-accent" viewBox="0 0 10 10" refX="8.5" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto-start-reverse">
    <path d="M 1 1.5 L 8.8 5 L 1 8.5 L 2.8 5 z" fill="{edge_accent}"/>
  </marker>
  <marker id="arrow-open" viewBox="0 0 10 10" refX="8.5" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto-start-reverse">
    <path d="M 1.5 1.8 L 8.5 5 L 1.5 8.2" fill="none" stroke="{edge}" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>
  </marker>
</defs>
<rect width="100%" height="100%" rx="12" fill="{bg}"/>
<g font-family="Inter, -apple-system, BlinkMacSystemFont, Segoe UI, Noto Sans SC, sans-serif" font-size="13" fill="{text}">
"#,
        w = width.max(140.0),
        h = height.max(96.0),
        edge = theme.edge,
        edge_accent = theme.edge_accent,
        bg = theme.bg,
        text = theme.text,
    )
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn splits_markdown_and_renders_chatgpt_style_mermaid_diagrams()
    {
        let md = "Before\n```mermaid\nflowchart LR\n  A([Start]) --> B{Check} -->|Yes| C[(DB)] --> D((Done))\n  C --> A\n```\nAfter";
        let segs = split_markdown_mermaid_segments(md);
        assert_eq!(segs.len(), 3);
        let MarkdownSegment::Mermaid(code) = &segs[1] else { panic!("expected mermaid") };
        let svg = render_mermaid_to_svg(code, true).expect("flowchart svg");
        let xml = String::from_utf8(svg.svg_bytes).unwrap();
        assert!(!xml.contains("dot-grid"));
        assert!(xml.contains("<ellipse") && xml.contains("Start") && xml.contains("Check") && xml.contains("DB") && xml.contains("Done"));

        let seq = "sequenceDiagram\n  Alice->>Bob: Request\n  alt Success\n    Bob-->>Alice: 200 OK\n  else Error\n    Bob-->>Alice: 500 Err\n  end";
        let seq_svg = render_mermaid_to_svg(seq, false).expect("sequence svg");
        let seq_xml = String::from_utf8(seq_svg.svg_bytes).unwrap();
        assert!(seq_xml.contains("Alice") && seq_xml.contains("Bob") && seq_xml.contains("alt") && seq_xml.contains("200 OK"));

        let mm = "mindmap\n  root((Product))\n    Design\n      UI\n    Engineering\n      Rust";
        let mm_svg = render_mermaid_to_svg(mm, false).expect("mindmap svg");
        let mm_xml = String::from_utf8(mm_svg.svg_bytes).unwrap();
        assert!(mm_xml.contains("Product") && mm_xml.contains("Engineering") && mm_xml.contains("Rust"));

        let pie = "pie title Pets\n  \"Dogs\" : 60\n  \"Cats\" : 40";
        let pie_svg = render_mermaid_to_svg(pie, false).expect("pie svg");
        assert!(String::from_utf8(pie_svg.svg_bytes).unwrap().contains("Dogs"));
    }

    #[test]
    fn renders_rl_bt_flowcharts_quoted_semicolons_and_multi_root_mindmap()
    {
        // Quoted semicolon inside node label must not truncate the edge (`L4`).
        let semi = "flowchart LR\n  A[\"Alpha; Beta\"] --> B[\"Gamma\"]";
        let semi_svg = render_mermaid_to_svg(semi, false).expect("quoted semicolon");
        let semi_xml = String::from_utf8(semi_svg.svg_bytes).unwrap();
        assert!(semi_xml.contains("Alpha; Beta") && semi_xml.contains("Gamma") && semi_xml.contains("<path"));

        // RL and BT forward edges must NOT route as back-edge outer return loops (`L4`).
        let rl = "flowchart RL\n  Start --> End";
        let rl_svg = render_mermaid_to_svg(rl, false).expect("RL flowchart");
        let rl_xml = String::from_utf8(rl_svg.svg_bytes).unwrap();
        assert!(rl_xml.contains("Start") && rl_xml.contains("End") && rl_xml.contains("<path"));

        let bt = "flowchart BT\n  Bottom --> Top";
        let bt_svg = render_mermaid_to_svg(bt, true).expect("BT flowchart");
        let bt_xml = String::from_utf8(bt_svg.svg_bytes).unwrap();
        assert!(bt_xml.contains("Bottom") && bt_xml.contains("Top"));

        // Multi-root mindmap lays out all depth-0 roots without overlapping at y=0 (`L4`).
        let multi = "mindmap\n  RootA\n    ChildA\n  RootB\n    ChildB";
        let multi_svg = render_mermaid_to_svg(multi, false).expect("multi-root mindmap");
        let multi_xml = String::from_utf8(multi_svg.svg_bytes).unwrap();
        assert!(multi_xml.contains("RootA") && multi_xml.contains("RootB") && multi_xml.contains("ChildB"));
        assert!(!multi_xml.contains("y=\"0.0\""));
    }
}
