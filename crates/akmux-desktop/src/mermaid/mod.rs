//! Pure-Rust offline Mermaid diagram to SVG renderer (`#2`).
//!
//! Zero browser/Node/external-binary dependencies; renders `flowchart`/`graph`,
//! `sequenceDiagram`, `stateDiagram`, `classDiagram`, `erDiagram`, `pie`, and `mindmap`
//! into theme-aware SVG bytes suitable for GPUI `ImageFormat::Svg` (`resvg`).

mod diagrams;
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
    pub node_fill: &'static str,
    pub node_stroke: &'static str,
    pub accent_fill: &'static str,
    pub accent_stroke: &'static str,
    pub group_fill: &'static str,
    pub text: &'static str,
    pub muted: &'static str,
    pub edge: &'static str,
    pub label_bg: &'static str,
}

impl SvgTheme
{
    pub(super) fn for_mode(dark: bool) -> Self
    {
        if dark {
            Self {
                bg: "#18181b",
                node_fill: "#27272a",
                node_stroke: "#52525b",
                accent_fill: "#1e3a5f",
                accent_stroke: "#60a5fa",
                group_fill: "#202024",
                text: "#f4f4f5",
                muted: "#a1a1aa",
                edge: "#a1a1aa",
                label_bg: "#18181b",
            }
        } else {
            Self {
                bg: "#ffffff",
                node_fill: "#f4f4f5",
                node_stroke: "#a1a1aa",
                accent_fill: "#eff6ff",
                accent_stroke: "#2563eb",
                group_fill: "#fafafa",
                text: "#18181b",
                muted: "#52525b",
                edge: "#52525b",
                label_bg: "#ffffff",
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
    let mut in_fence: Option<(char, usize, bool)> = None; // (fence_char, fence_len, is_mermaid)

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
        // Unclosed streaming mermaid block — render as normal fenced markdown until closed.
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
    lines
        .filter(|l| {
            let t = l.trim();
            !t.starts_with("%%")
        })
        .collect::<Vec<_>>()
        .join("\n")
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

/// Estimates pixel width for monospace/UI text including CJK wide characters.
pub(super) fn measure_text_px(s: &str, font_size: f32) -> f32
{
    let scale = font_size / 13.0;
    s.chars().map(|c| if c.is_ascii() { 7.6 * scale } else { 13.2 * scale }).sum::<f32>()
}

pub(super) fn svg_header(width: f32, height: f32, theme: SvgTheme) -> String
{
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.0}" height="{h:.0}" viewBox="0 0 {w:.0} {h:.0}">
<defs>
  <marker id="arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
    <path d="M 0 1.5 L 10 5 L 0 8.5 z" fill="{edge}"/>
  </marker>
  <marker id="arrow-open" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
    <path d="M 1 1.5 L 9 5 L 1 8.5" fill="none" stroke="{edge}" stroke-width="1.6"/>
  </marker>
</defs>
<rect width="100%" height="100%" rx="8" fill="{bg}"/>
<g font-family="sans-serif" font-size="13" fill="{text}">
"#,
        w = width.max(120.0),
        h = height.max(80.0),
        edge = theme.edge,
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
        let md = "Before\n```mermaid\nflowchart LR\n  A[Start] --> B{Check}\n  B -->|Yes| C((Done))\n```\nAfter";
        let segs = split_markdown_mermaid_segments(md);
        assert_eq!(segs.len(), 3);
        let MarkdownSegment::Mermaid(code) = &segs[1] else { panic!("expected mermaid") };
        let svg = render_mermaid_to_svg(code, true).expect("flowchart svg");
        let xml = String::from_utf8(svg.svg_bytes).unwrap();
        assert!(xml.contains("<svg") && xml.contains("Start") && xml.contains("Check") && xml.contains("Done"));

        let seq = "sequenceDiagram\n  Alice->>Bob: Hello\n  Bob-->>Alice: Hi!";
        let seq_svg = render_mermaid_to_svg(seq, false).expect("sequence svg");
        let seq_xml = String::from_utf8(seq_svg.svg_bytes).unwrap();
        assert!(seq_xml.contains("Alice") && seq_xml.contains("Bob") && seq_xml.contains("Hello"));

        let pie = "pie title Pets\n  \"Dogs\" : 60\n  \"Cats\" : 40";
        let pie_svg = render_mermaid_to_svg(pie, false).expect("pie svg");
        assert!(String::from_utf8(pie_svg.svg_bytes).unwrap().contains("Dogs"));
    }
}
