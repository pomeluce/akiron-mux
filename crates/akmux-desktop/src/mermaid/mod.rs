//! Pure-Rust offline Mermaid diagram to SVG renderer (`#2`, `#24`).
//!
//! Zero browser/Node/external-binary dependencies; renders `flowchart`/`graph`,
//! `sequenceDiagram`, `stateDiagram`, `classDiagram`, `erDiagram`, `pie`, and `mindmap`/`timeline`
//! into crisp, theme-aware SVG bytes suitable for GPUI `ImageFormat::Svg` (`resvg`).

mod diagrams;
mod flow_parse;
mod flowchart;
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
    pub grid_dot: &'static str,
    pub node_fill: &'static str,
    pub node_header_fill: &'static str,
    pub node_stroke: &'static str,
    pub shadow_fill: &'static str,
    pub shadow_opacity: &'static str,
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
}

impl SvgTheme
{
    pub(super) fn for_mode(dark: bool) -> Self
    {
        if dark {
            Self {
                bg: "#141519",
                grid_dot: "#262933",
                node_fill: "#1d2028",
                node_header_fill: "#252936",
                node_stroke: "#3a4052",
                shadow_fill: "#000000",
                shadow_opacity: "0.32",
                accent_fill: "#172544",
                accent_stroke: "#60a5fa",
                start_fill: "#102a22",
                start_stroke: "#34d399",
                decision_fill: "#2d2112",
                decision_stroke: "#fbbf24",
                cylinder_fill: "#231c38",
                cylinder_stroke: "#a78bfa",
                group_fill: "#181a21",
                group_stroke: "#333849",
                text: "#f3f4f6",
                muted: "#9ca3af",
                edge: "#6b7280",
                edge_accent: "#60a5fa",
                label_bg: "#1b1e26",
                label_stroke: "#353b4d",
                note_fill: "#2a2315",
                note_stroke: "#d97706",
            }
        } else {
            Self {
                bg: "#fafbfc",
                grid_dot: "#e2e6ee",
                node_fill: "#ffffff",
                node_header_fill: "#f3f6fb",
                node_stroke: "#d0d7e2",
                shadow_fill: "#0f172a",
                shadow_opacity: "0.06",
                accent_fill: "#eff6ff",
                accent_stroke: "#3b82f6",
                start_fill: "#ecfdf5",
                start_stroke: "#10b981",
                decision_fill: "#fffbeb",
                decision_stroke: "#d97706",
                cylinder_fill: "#f5f3ff",
                cylinder_stroke: "#7c3aed",
                group_fill: "#f3f5f8",
                group_stroke: "#cbd5e1",
                text: "#111827",
                muted: "#64748b",
                edge: "#64748b",
                edge_accent: "#2563eb",
                label_bg: "#ffffff",
                label_stroke: "#d9e0ea",
                note_fill: "#fef9e7",
                note_stroke: "#eab308",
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
    } else if lower.starts_with("mindmap") || lower.starts_with("timeline") {
        diagrams::render_outline_diagram(&cleaned, theme, if lower.starts_with("mindmap") { "Mindmap" } else { "Timeline" })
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

/// Estimates pixel width for UI text including CJK wide characters.
pub(super) fn measure_text_px(s: &str, font_size: f32) -> f32
{
    let scale = font_size / 13.0;
    s.chars().map(|c| if c.is_ascii() { 7.6 * scale } else { 13.4 * scale }).sum::<f32>()
}

pub(super) fn svg_header(width: f32, height: f32, theme: SvgTheme) -> String
{
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.0}" height="{h:.0}" viewBox="0 0 {w:.0} {h:.0}">
<defs>
  <pattern id="dot-grid" width="18" height="18" patternUnits="userSpaceOnUse">
    <circle cx="2" cy="2" r="0.9" fill="{dot}"/>
  </pattern>
  <marker id="arrow" viewBox="0 0 10 10" refX="8.5" refY="5" markerWidth="7.5" markerHeight="7.5" orient="auto-start-reverse">
    <path d="M 0.5 1.2 L 9.2 5 L 0.5 8.8 L 2.5 5 z" fill="{edge}"/>
  </marker>
  <marker id="arrow-accent" viewBox="0 0 10 10" refX="8.5" refY="5" markerWidth="7.5" markerHeight="7.5" orient="auto-start-reverse">
    <path d="M 0.5 1.2 L 9.2 5 L 0.5 8.8 L 2.5 5 z" fill="{edge_accent}"/>
  </marker>
  <marker id="arrow-open" viewBox="0 0 10 10" refX="8.5" refY="5" markerWidth="7.5" markerHeight="7.5" orient="auto-start-reverse">
    <path d="M 1.5 1.5 L 8.5 5 L 1.5 8.5" fill="none" stroke="{edge}" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>
  </marker>
</defs>
<rect width="100%" height="100%" rx="12" fill="{bg}"/>
<rect width="100%" height="100%" rx="12" fill="url(#dot-grid)" opacity="0.65"/>
<g font-family="-apple-system, BlinkMacSystemFont, Segoe UI, Noto Sans SC, sans-serif" font-size="13" fill="{text}">
"#,
        w = width.max(140.0),
        h = height.max(96.0),
        dot = theme.grid_dot,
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
    fn splits_markdown_and_renders_flowchart_sequence_and_pie_svg()
    {
        let md = "Before\n```mermaid\nflowchart LR\n  A([Start]) --> B{Check}\n  B -->|Yes| C[(DB)]\n  C --> D((Done))\n```\nAfter";
        let segs = split_markdown_mermaid_segments(md);
        assert_eq!(segs.len(), 3);
        let MarkdownSegment::Mermaid(code) = &segs[1] else { panic!("expected mermaid") };
        let svg = render_mermaid_to_svg(code, true).expect("flowchart svg");
        let xml = String::from_utf8(svg.svg_bytes).unwrap();
        assert!(xml.contains("dot-grid") && xml.contains("<ellipse") && xml.contains("Start") && xml.contains("Check") && xml.contains("Done"));

        let seq = "sequenceDiagram\n  Alice->>Bob: Hello\n  Bob-->>Alice: Hi!";
        let seq_svg = render_mermaid_to_svg(seq, false).expect("sequence svg");
        let seq_xml = String::from_utf8(seq_svg.svg_bytes).unwrap();
        assert!(seq_xml.contains("Alice") && seq_xml.contains("Bob") && seq_xml.contains("Hello") && seq_xml.contains("arrow-accent"));

        let pie = "pie title Pets\n  \"Dogs\" : 60\n  \"Cats\" : 40";
        let pie_svg = render_mermaid_to_svg(pie, false).expect("pie svg");
        assert!(String::from_utf8(pie_svg.svg_bytes).unwrap().contains("Dogs"));
    }
}
