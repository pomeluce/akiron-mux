//! 100% pure-Rust built-in document parsing & PDF rasterization (`#3`, `#13`, `#43`):
//! - PDF (`.pdf`): pure-Rust `hayro` CPU page rasterizer + `ToUnicode` text layer extraction
//! - Word/Rich (`.docx`, `.odt`, `.rtf`): rich structured page/paragraph/table/image IR
//! - Spreadsheets (`.xlsx`, `.xls`, `.ods`): rich styled workbook IR (`xl/styles.xml` + `calamine`)
//! - Presentations (`.pptx`): 16:9 / 4:3 positioned slide canvas IR with theme colors & images
//! - HTML (`.html`, `.htm`, `.xhtml`): structured Markdown/sheet preview
//!
//! Zero external Office/PDF/browser subprocesses are spawned. Single-pass parsing derives both
//! the rich structured IR and the plain Markdown fallback from one decode (`A1`).

mod docx_rich;
mod docx_styles;
mod pdf_html;
mod pdf_render;
mod pptx_rich;
mod rich_text;
#[cfg(test)]
mod tests;
mod xlsx_rich;
mod xlsx_styles;
mod zip_office;

use akmux_protocol::{
    WorkspaceDocumentPage, WorkspacePresentationDoc, WorkspaceSlideElement, WorkspaceSpreadsheetDoc, WorkspaceStructuredDoc, WorkspaceWordBlock, WorkspaceWordDoc,
};
use pdf_render::render_pdf_bytes_builtin;

const MAX_EXTRACTED_CHARS: usize = 200_000;

pub(crate) struct ParsedDocument
{
    pub markdown: String,
    pub line_count: u32,
    pub rendered_pages: Vec<WorkspaceDocumentPage>,
    pub total_pages: Option<u32>,
    pub renderer_engine: Option<String>,
    pub structured_doc: Option<WorkspaceStructuredDoc>,
}

pub(crate) fn document_format_for_ext(ext: &str) -> Option<&'static str>
{
    match ext {
        "docx" => Some("docx"),
        "doc" => Some("doc"),
        "xlsx" => Some("xlsx"),
        "xls" => Some("xls"),
        "pptx" => Some("pptx"),
        "ppt" => Some("ppt"),
        "odt" => Some("odt"),
        "ods" => Some("ods"),
        "odp" => Some("odp"),
        "rtf" => Some("rtf"),
        "pdf" => Some("pdf"),
        "html" | "htm" | "xhtml" => Some("html"),
        _ => None,
    }
}

/// Single-pass pure-Rust document parser (`A1`): decodes the document once into its structured IR
/// (or PDF page rasters) and derives the Markdown source/fallback view from that parsed result.
pub(crate) fn parse_document(format: &str, bytes: &[u8]) -> Option<ParsedDocument>
{
    match format {
        "pdf" => {
            let pdf_visual = render_pdf_bytes_builtin(bytes);
            let md = pdf_html::extract_pdf(bytes);
            let (rendered_pages, total_pages, renderer_engine) = match pdf_visual {
                Some(v) => (v.pages, Some(v.total_pages), Some("Built-in PDF".into())),
                None => (Vec::new(), None, None),
            };
            Some(finalize_parsed(md, rendered_pages, total_pages, renderer_engine, None))
        }
        "html" => Some(finalize_parsed(pdf_html::extract_html(bytes), Vec::new(), None, None, None)),
        "docx" => {
            let doc = docx_rich::parse_docx_structured(bytes)?;
            let md = word_doc_to_plain_markdown(&doc, "DOCX");
            Some(finalize_parsed(md, Vec::new(), None, None, Some(WorkspaceStructuredDoc::Word(doc))))
        }
        "odt" => {
            let doc = rich_text::parse_odt_structured(bytes)?;
            let md = word_doc_to_plain_markdown(&doc, "ODT");
            Some(finalize_parsed(md, Vec::new(), None, None, Some(WorkspaceStructuredDoc::Word(doc))))
        }
        "rtf" => {
            let doc = rich_text::parse_rtf_structured(bytes)?;
            let md = word_doc_to_plain_markdown(&doc, "RTF");
            Some(finalize_parsed(md, Vec::new(), None, None, Some(WorkspaceStructuredDoc::Word(doc))))
        }
        "xlsx" | "xls" | "ods" => {
            let doc = xlsx_rich::parse_spreadsheet_structured(format, bytes)?;
            let md = spreadsheet_to_plain_markdown(&doc);
            Some(finalize_parsed(md, Vec::new(), None, None, Some(WorkspaceStructuredDoc::Spreadsheet(doc))))
        }
        "pptx" => {
            let doc = pptx_rich::parse_pptx_structured(bytes)?;
            let md = presentation_to_plain_markdown(&doc);
            Some(finalize_parsed(md, Vec::new(), None, None, Some(WorkspaceStructuredDoc::Presentation(doc))))
        }
        "doc" | "ppt" | "odp" => {
            let md = format!(
                "*(Legacy binary `{}` document — convert to `.docx`/`.pptx`/`.pdf` for full built-in rendering, or click Open to view externally.)*",
                format.to_ascii_uppercase()
            );
            Some(finalize_parsed(md, Vec::new(), None, None, None))
        }
        _ => None,
    }
}

fn finalize_parsed(
    md: String,
    rendered_pages: Vec<WorkspaceDocumentPage>,
    total_pages: Option<u32>,
    renderer_engine: Option<String>,
    structured_doc: Option<WorkspaceStructuredDoc>,
) -> ParsedDocument
{
    let markdown = truncate_chars(&md, MAX_EXTRACTED_CHARS);
    let line_count = markdown.lines().count().max(usize::from(!markdown.is_empty())) as u32;
    ParsedDocument {
        markdown,
        line_count,
        rendered_pages,
        total_pages,
        renderer_engine,
        structured_doc,
    }
}

fn word_doc_to_plain_markdown(doc: &WorkspaceWordDoc, label: &str) -> String
{
    let mut blocks = Vec::new();
    for pg in &doc.pages {
        for blk in &pg.blocks {
            match blk {
                WorkspaceWordBlock::Paragraph {
                    heading_level, list_marker, runs, ..
                } => {
                    let mut line = String::new();
                    for run in runs {
                        let t = run.text.as_str();
                        if t.is_empty() {
                            continue;
                        }
                        if heading_level.is_some() || t.trim().is_empty() {
                            line.push_str(t);
                        } else if run.code && !t.contains('`') {
                            line.push('`');
                            line.push_str(t.trim());
                            line.push('`');
                        } else if run.bold && run.italic {
                            line.push_str(&format!("***{}***", t.trim()));
                        } else if run.bold {
                            line.push_str(&format!("**{}**", t.trim()));
                        } else if run.italic {
                            line.push_str(&format!("*{}*", t.trim()));
                        } else {
                            line.push_str(t);
                        }
                    }
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Some(lvl) = heading_level {
                        blocks.push(format!("{} {trimmed}", "#".repeat((*lvl as usize).clamp(1, 4))));
                    } else if let Some(marker) = list_marker {
                        blocks.push(format!("{marker} {trimmed}"));
                    } else {
                        blocks.push(trimmed.to_owned());
                    }
                }
                WorkspaceWordBlock::Table { rows, .. } => {
                    let raw_rows: Vec<Vec<String>> = rows
                        .iter()
                        .map(|r| {
                            r.cells
                                .iter()
                                .map(|c| {
                                    c.paragraphs
                                        .iter()
                                        .map(|p| p.iter().map(|run| run.text.as_str()).collect::<String>())
                                        .collect::<Vec<_>>()
                                        .join(" ")
                                })
                                .collect()
                        })
                        .collect();
                    let md = zip_office::format_markdown_table(&raw_rows, 20, 200);
                    if !md.is_empty() {
                        blocks.push(md.trim_end().to_owned());
                    }
                }
                WorkspaceWordBlock::HorizontalRule => blocks.push("---".into()),
                WorkspaceWordBlock::Image { .. } => {}
            }
        }
    }
    let body = collapse_blank_lines(&blocks.join("\n\n"));
    if body.is_empty() {
        format!("*(Empty {label} document)*")
    } else {
        body
    }
}

fn spreadsheet_to_plain_markdown(doc: &WorkspaceSpreadsheetDoc) -> String
{
    let mut out = String::new();
    for sh in &doc.sheets {
        out.push_str(&format!("## {}\n\n", sh.name));
        let rows: Vec<Vec<String>> = sh
            .rows
            .iter()
            .map(|r| {
                let mut v = vec![String::new(); sh.col_count.max(1) as usize];
                for c in &r.cells {
                    if (c.col as usize) < v.len() {
                        v[c.col as usize] = c.value.clone();
                    }
                }
                v
            })
            .collect();
        out.push_str(&zip_office::format_markdown_table(&rows, 32, 200));
        out.push('\n');
    }
    out.trim().to_owned()
}

fn presentation_to_plain_markdown(doc: &WorkspacePresentationDoc) -> String
{
    let mut sections = Vec::new();
    for slide in &doc.slides {
        let mut s = format!("## Slide {}\n\n", slide.slide_number);
        for el in &slide.elements {
            match el {
                WorkspaceSlideElement::TextBox { is_title, paragraphs, .. } => {
                    for (idx, p) in paragraphs.iter().enumerate() {
                        let line: String = p.runs.iter().map(|r| r.text.as_str()).collect();
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        if *is_title && idx == 0 {
                            s.push_str(&format!("### {trimmed}\n\n"));
                        } else if p.bullet {
                            s.push_str(&format!("{}- {trimmed}\n", "  ".repeat(p.level.min(4) as usize)));
                        } else {
                            s.push_str(&format!("{trimmed}\n\n"));
                        }
                    }
                }
                WorkspaceSlideElement::Table { rows, .. } => {
                    let raw_rows: Vec<Vec<String>> = rows
                        .iter()
                        .map(|r| {
                            r.cells
                                .iter()
                                .map(|c| {
                                    c.paragraphs
                                        .iter()
                                        .map(|p| p.iter().map(|run| run.text.as_str()).collect::<String>())
                                        .collect::<Vec<_>>()
                                        .join(" ")
                                })
                                .collect()
                        })
                        .collect();
                    s.push_str(&zip_office::format_markdown_table(&raw_rows, 16, 100));
                    s.push('\n');
                }
                WorkspaceSlideElement::Image { .. } => {}
            }
        }
        if let Some(notes) = &slide.notes {
            s.push_str(&format!("> Notes: {notes}\n"));
        }
        sections.push(s.trim().to_owned());
    }
    collapse_blank_lines(&sections.join("\n\n---\n\n"))
}

fn truncate_chars(s: &str, max_chars: usize) -> String
{
    if s.chars().count() <= max_chars {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max_chars).collect();
    out.push_str("\n\n---\n*(Preview truncated)*");
    out
}

pub(super) fn decode_xml_entities(input: &str) -> String
{
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp + 1..];
        if let Some(semi) = rest.find(';') {
            let ent = &rest[..semi];
            match ent {
                "amp" => out.push('&'),
                "lt" => out.push('<'),
                "gt" => out.push('>'),
                "quot" => out.push('"'),
                "apos" => out.push('\''),
                "nbsp" => out.push(' '),
                s if s.starts_with("#x") || s.starts_with("#X") => {
                    if let Some(ch) = u32::from_str_radix(&s[2..], 16).ok().and_then(char::from_u32) {
                        out.push(ch);
                    }
                }
                s if s.starts_with('#') => {
                    if let Some(ch) = s[1..].parse::<u32>().ok().and_then(char::from_u32) {
                        out.push(ch);
                    }
                }
                _ => {
                    out.push('&');
                    out.push_str(ent);
                    out.push(';');
                }
            }
            rest = &rest[semi + 1..];
        } else {
            out.push('&');
            break;
        }
    }
    out.push_str(rest);
    out
}

pub(super) fn collapse_blank_lines(raw: &str) -> String
{
    let mut lines = Vec::new();
    let mut blank_run = 0usize;
    for line in raw.lines() {
        let trimmed = line.trim_end();
        if trimmed.trim().is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !lines.is_empty() {
                lines.push(String::new());
            }
        } else {
            blank_run = 0;
            lines.push(trimmed.to_owned());
        }
    }
    lines.join("\n").trim().to_owned()
}
